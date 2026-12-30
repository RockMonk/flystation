//! Remap engine: button->button/key/mouse, mute, swap, Turbo/Toggle,
//! activators, Shift layers, shortcuts, slots, combos, zones, gyro, stick/mouse.
//!
//! Pure logic, no OS or I/O. Time is passed explicitly (now_ms) — tests
//! are deterministic without VirtualClock. The hot path (up to 1000 Hz) makes
//! no allocations in steady state: layers and settings are taken by reference,
//! button state lives in arrays indexed by ALL_BUTTONS, strings are created
//! only at press/release moments; the layer name is an Arc clone, the Shift
//! chain is cached by the button set. The only exception is the snapshot of
//! the open radial menu (name/labels for the overlay).
//!
//! Pressed keys/mouse buttons are stored with owners (layer, zone, combo):
//! a code is released when ALL owners have released it. A layer change and a
//! profile change must send the pending releases — otherwise keys would stick
//! in the virtual keyboard (audit 2026-12-04, P1).

use crate::gyro::GyroProcessor;
use crate::layers::{LayerStack, ShortcutDetector, SlotHotkeyDetector};
use crate::profile::Profile;
use crate::radial::RadialSnapshot;
use crate::stick_mouse::{MouseToStickProcessor, StickToMouseProcessor};
use flydigi_proto::{Buttons, DeviceState, Hat};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

// The canonical button list and name parsing live in the protocol crate:
// they are part of the normalized device state, not the mapping logic.
// The re-export preserves the old path `input_engine::engine::*`.
pub use flydigi_proto::state::{canonical_button_name, parse_button, ALL_BUTTONS};

mod action;
mod analog;
mod buttons;
mod layers;
pub(crate) use buttons::{process_button_loop, ButtonLoopCtx};
mod combos;
mod events;
mod radial;
mod rumble;
mod zones;
pub use action::Engine;
pub(crate) use action::{
    filter_to_i16, profile_has_rumble, profile_shift_flags, profile_zone_count,
};
use events::drain_held;
pub use events::{EngineOutput, KeyEvent, MouseEvent, ReleaseBatch, RumbleEvent};

const N: usize = ALL_BUTTONS.len();

impl Engine {
    pub fn new(profile: Profile) -> Self {
        // Best-effort normalization of source aliases: a profile built
        // not via from_toml (UI draft, tests) must also work.
        // Alias conflicts are ignored here — full validation at the
        // boundary is done by IPC/CLI via Profile::validate.
        let mut profile = profile;
        let _ = profile.canonicalize_button_names();
        profile.stick_to_mouse.migrate_legacy();
        let base = profile
            .layers
            .first()
            .map(|l| l.name.clone())
            .unwrap_or_else(|| "base".into());
        let shortcut_detector = ShortcutDetector::new(profile.shortcuts.clone())
            .unwrap_or_else(|_| ShortcutDetector::empty());
        let slot_detector = SlotHotkeyDetector::new(profile.slot_hotkeys.clone())
            .unwrap_or_else(|_| SlotHotkeyDetector::empty());
        let combo_players = vec![None; profile.combos.len()];
        let (has_button_shift, has_zone_shift) = profile_shift_flags(&profile);
        let zone_hyst = vec![false; profile_zone_count(&profile)];
        let active_layer_name: Arc<str> = Arc::from(base.as_str());
        Self {
            layer_stack: LayerStack::new(base.clone()),
            prev_layer: Arc::from(base.as_str()),
            has_button_shift,
            has_zone_shift,
            shift_cache_key: Buttons::empty(),
            shift_cache_valid: false,
            shift_cache_path: Vec::new(),
            shift_cache_current: 0,
            zone_hyst,
            active_layer_name,
            shortcut_detector,
            slot_detector,
            combo_players,
            combo_stick: [None; 2],
            combo_trigger: [None; 2],
            zone_turbo: HashMap::new(),
            zone_toggle: HashMap::new(),
            combo_held_buttons: Vec::new(),
            rumble_players: BTreeMap::new(),
            has_rumble_bindings: profile_has_rumble(&profile),
            zone_prev_active: HashMap::new(),
            zone_suppressed: std::collections::HashSet::new(),
            turbo_blocked: [false; N],
            radial: None,
            radial_pulse: None,
            gyro_processor: GyroProcessor::new(),
            gyro_toggle_on: false,
            gyro_master_on: None,
            prev_gyro_activation_held: false,
            prev_now_ms: None,
            stick_mouse_processor: StickToMouseProcessor::new(),
            stick_filters: Default::default(),
            mouse_stick_processor: MouseToStickProcessor::new(),
            pending_mouse_delta: (0, 0),
            profile,
            prev_buttons: Buttons::empty(),
            toggle_latched: [false; N],
            turbo_on: [false; N],
            turbo_last_flip: [0; N],
            activators: std::array::from_fn(|_| None),
            binding_states: HashMap::new(),
            pulse_until: [0; N],
            prev_effective: [false; N],
            key_owners: HashMap::new(),
            mouse_owners: HashMap::new(),
            intern: HashMap::new(),
        }
    }

    /// Release all held keys/mouse buttons without changing the profile
    /// (muting output during macro recording). The caller MUST send the
    /// releases to the PAL, otherwise codes will stick. The engine keeps
    /// processing input; physically held buttons are not re-pressed after
    /// unmute until a new press (edge logic of prev_effective).
    pub fn release_held(&mut self) -> ReleaseBatch {
        self.radial = None;
        self.radial_pulse = None;
        // Full stop (audit 2026-12-10, P1): only code owners used to be
        // released, while zones/turbo/combos pressed their codes again on
        // the very next frame — mute during macro recording did not work.
        // Stop combos, reset their analog overrides and held pad buttons,
        // extinguish activator pulses.
        for slot in &mut self.combo_players {
            if let Some(player) = slot.as_mut() {
                player.stop();
            }
        }
        self.combo_held_buttons.clear();
        self.rumble_players.clear();
        self.combo_stick = [None; 2];
        self.combo_trigger = [None; 2];
        self.pulse_until = [0; N];
        // Block currently held turbo sources until physical release:
        // otherwise turbo would re-press the target on the next frame.
        for (i, (_, flag)) in ALL_BUTTONS.iter().enumerate() {
            if self.prev_buttons.contains(*flag) {
                self.turbo_blocked[i] = true;
            }
            self.turbo_on[i] = false;
            self.turbo_last_flip[i] = 0;
        }
        // Currently active zones: regular ones will not re-press (edge state
        // lives in zone_prev_active), turbo mappings are suppressed until zone exit.
        self.zone_suppressed = self
            .zone_prev_active
            .iter()
            .filter(|(_, active)| **active)
            .map(|(key, _)| *key)
            .collect();
        // Zone Toggle targets are released by drain_held below — forget the
        // latches, otherwise an enabled key/mouse button would lose its owner.
        self.zone_toggle.clear();
        // The main button Toggle latches too (audit 2026-12-13, P3-1):
        // otherwise after unmute the latch is "on" but the code is released,
        // and the next press extinguishes a nonexistent hold.
        self.toggle_latched = [false; N];
        // Activator bindings: extinguish pulses, block turbo until
        // release (like the button sources above); do not reset detectors.
        for ((layer_idx, bi), st) in &mut self.binding_states {
            st.pulse_until = 0;
            st.exec.turbo_on = false;
            st.exec.turbo_last_flip = 0;
            st.exec.toggle_latched = false;
            let held = self
                .profile
                .layers
                .get(*layer_idx)
                .and_then(|l| l.activator_bindings.get(*bi))
                .and_then(|b| parse_button(&b.button))
                .map(|flag| self.prev_buttons.contains(flag))
                .unwrap_or(false);
            if held {
                st.exec.turbo_blocked = true;
            }
        }
        let mut key_events = Vec::new();
        let mut mouse_events = Vec::new();
        drain_held(&mut self.key_owners, &mut key_events);
        drain_held(&mut self.mouse_owners, &mut mouse_events);
        ReleaseBatch {
            key_events,
            mouse_events,
        }
    }

    /// Hot profile swap. Returns release events for everything that was
    /// held by the old profile — the caller MUST send them to the
    /// virtual keyboard/mouse, otherwise codes will stick.
    pub fn set_profile(&mut self, profile: Profile) -> ReleaseBatch {
        let batch = self.release_held();
        let mut profile = profile;
        let _ = profile.canonicalize_button_names();
        profile.stick_to_mouse.migrate_legacy();
        self.profile = profile;
        // Do NOT reset prev_buttons: it is the last physical state.
        // Resetting to empty made the shortcut/slot detectors and the edge
        // logic see a held chord as a new press (audit 2026-12-10).
        // The detectors below are seeded with this state.
        self.toggle_latched = [false; N];
        self.turbo_on = [false; N];
        self.turbo_last_flip = [0; N];
        self.activators = std::array::from_fn(|_| None);
        self.pulse_until = [0; N];
        self.prev_effective = [false; N];
        self.combo_players = vec![None; self.profile.combos.len()];
        self.combo_stick = [None; 2];
        self.combo_trigger = [None; 2];
        self.combo_held_buttons.clear();
        self.rumble_players.clear();
        self.has_rumble_bindings = profile_has_rumble(&self.profile);
        self.zone_turbo.clear();
        self.zone_prev_active.clear();
        self.zone_suppressed.clear();
        self.zone_toggle.clear();
        self.binding_states.clear();
        self.turbo_blocked = [false; N];
        self.radial = None;
        self.radial_pulse = None;
        self.gyro_processor.reset();
        self.gyro_toggle_on = false;
        self.gyro_master_on = None;
        self.prev_gyro_activation_held = false;
        self.prev_now_ms = None;
        self.stick_mouse_processor.reset();
        self.stick_filters = Default::default();
        self.mouse_stick_processor.reset();
        self.pending_mouse_delta = (0, 0);
        let base = self
            .profile
            .layers
            .first()
            .map(|l| l.name.clone())
            .unwrap_or_else(|| "base".into());
        self.prev_layer = Arc::from(base.as_str());
        self.layer_stack = LayerStack::new(Arc::from(base.as_str()));
        let (has_button_shift, has_zone_shift) = profile_shift_flags(&self.profile);
        self.has_button_shift = has_button_shift;
        self.has_zone_shift = has_zone_shift;
        self.shift_cache_valid = false;
        self.shift_cache_path.clear();
        self.shift_cache_current = 0;
        self.zone_hyst = vec![false; profile_zone_count(&self.profile)];
        self.active_layer_name = self.layer_stack.base().to_owned().into();
        self.shortcut_detector = ShortcutDetector::new(self.profile.shortcuts.clone())
            .unwrap_or_else(|_| ShortcutDetector::empty());
        self.slot_detector = SlotHotkeyDetector::new(self.profile.slot_hotkeys.clone())
            .unwrap_or_else(|_| SlotHotkeyDetector::empty());
        self.shortcut_detector.seed(self.prev_buttons);
        self.slot_detector.seed(self.prev_buttons);
        batch
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Physical mouse deltas for mouse→stick (p4-6): the daemon accumulates
    /// them between pad frames and passes them here; process applies the sum
    /// once and clears the accumulation.
    pub fn feed_mouse_delta(&mut self, dx: i32, dy: i32) {
        self.pending_mouse_delta.0 = self.pending_mouse_delta.0.saturating_add(dx);
        self.pending_mouse_delta.1 = self.pending_mouse_delta.1.saturating_add(dy);
    }

    /// Frame with an integer dt from the now_ms difference (test compatibility).
    pub fn process(&mut self, input: &DeviceState, now_ms: u64) -> EngineOutput {
        let dt_ms = self
            .prev_now_ms
            .map(|prev| now_ms.saturating_sub(prev))
            .unwrap_or(16) as f32;
        self.process_with_dt(input, now_ms, dt_ms)
    }

    /// Frame with an explicit fractional dt (ms). The daemon passes dt via
    /// Instant between frames — no quantization to whole milliseconds at 1000 Hz.
    pub fn process_with_dt(
        &mut self,
        input: &DeviceState,
        now_ms: u64,
        dt_ms: f32,
    ) -> EngineOutput {
        let mut out = EngineOutput::default();
        self.process_with_dt_into(input, now_ms, dt_ms, &mut out);
        out
    }

    /// Frame into a caller-owned output buffer: the event Vecs are cleared
    /// and reused, so a daemon keeping one `EngineOutput` across frames
    /// allocates nothing in steady state (including event frames).
    pub fn process_with_dt_into(
        &mut self,
        input: &DeviceState,
        now_ms: u64,
        dt_ms: f32,
        out: &mut EngineOutput,
    ) {
        // Audit 2026-12-10: time in the engine is monotonic. A wall clock jump
        // backwards (or a manual now_ms smaller than the previous one) is clamped
        // to the last frame — deadlines do not freeze and do not "remember" the Double window.
        let now_ms = match self.prev_now_ms {
            Some(prev) => now_ms.max(prev),
            None => now_ms,
        };
        let dt_ms = if dt_ms.is_finite() {
            dt_ms.clamp(0.0, 100.0)
        } else {
            0.0
        };
        let mut pad = *input;
        let (flx_i, fly_i, frx_i, fry_i) = self.process_sticks(input, dt_ms, &mut pad);
        // Sanitize float input at the engine boundary (a safety layer on top
        // of the sanitization in the parsers): NaN/Inf gyro/accel do not reach
        // the processors or the output pad.
        for v in &mut pad.gyro {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        for v in &mut pad.accel {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        // Stick filtering (user request 2026-12-19, jitter↔smooth): applied
        // to the raw signal before deadzone/curve. With filtering = 0 the
        // i16 -> f32 -> i16 roundtrip is exact (32768 is a power of two), so
        // the legacy behavior is preserved bit-for-bit.

        out.key_events.clear();
        out.mouse_events.clear();
        out.rumble_events.clear();
        let key_events = &mut out.key_events;
        let mouse_events = &mut out.mouse_events;
        let rumble_events = &mut out.rumble_events;
        // Owners write key/mouse events directly into key_events/mouse_events
        // at generation time — the press/release order within the frame is preserved.

        // Shift (p4-2): Shift buttons of the base layer and of the already
        // active (shifted) layer hold the target layer. Audit 2026-12-10:
        // only the base layer used to be checked — a nested Shift from
        // the shifted layer was dead in a valid profile.
        // Zone magnitudes and zone lists are needed early: a zone's Shift mapping
        // affects the active layer of this very frame (like a Shift button).
        // Magnitude is from the filtered input (filtering = 0 → raw), before
        // deadzone and curve — zones follow the same signal the pad gets.
        let stick_mag = |x: i16, y: i16| -> f32 {
            ((x as f32 / 32768.0).powi(2) + (y as f32 / 32768.0).powi(2))
                .sqrt()
                .clamp(0.0, 1.0)
        };
        let mags = [
            stick_mag(flx_i, fly_i),
            stick_mag(frx_i, fry_i),
            input.lt as f32 / 255.0,
            input.rt as f32 / 255.0,
        ];
        let stick_xy = [
            (flx_i as f32 / 32768.0, fly_i as f32 / 32768.0),
            (frx_i as f32 / 32768.0, fry_i as f32 / 32768.0),
            (0.0, 0.0),
            (0.0, 0.0),
        ];
        let zone_shift_target = self.zone_shift_target(&mags, &stick_xy);
        // Index (not name) of the shifted layer at frame start: Copy, does not
        // hold a borrow of layer_stack through the activation below.
        let shifted_at_start_idx: Option<usize> = self
            .layer_stack
            .shifted()
            .and_then(|s| self.profile.layers.iter().position(|l| l.name == s));
        // The active layer is computed by walking the chain from the base layer:
        // a held Shift in the current layer leads to the target, from there —
        // further (nested layers). Releasing a source breaks the chain
        // at the previous layer without flicker; releasing all returns to
        // the base. Audit 2026-12-13 (P2-2): profiles without Shift do not
        // build the chain at all; button Shift is cached by the button set
        // (recomputed only on change); zone Shift depends on analog
        // input — recomputed every frame. `shift_cache_path` holds the chain
        // layers for suppressing Shift sources in the pad below.
        self.resolve_shifted_layer(input, zone_shift_target);
        let shortcut_action = self.shortcut_detector.update(input.buttons);
        let slot_request = self.slot_detector.update(input.buttons).or_else(|| {
            shortcut_action
                .as_deref()
                .and_then(|a| a.strip_prefix("slot:"))
                .and_then(|n| n.parse::<usize>().ok())
        });

        // Layer change: everything held by the old layer's remap must be
        // released — the source may not be mapped in the new layer, and
        // the edge release would never reach it (audit P1).
        let layer_changed = self.handle_layer_change(key_events, mouse_events);
        let active_name = self.layer_stack.current();
        let layer_opt = self
            .profile
            .layers
            .iter()
            .find(|l| l.name == active_name)
            .or_else(|| self.profile.layers.first());
        let active_layer_idx = self
            .profile
            .layers
            .iter()
            .position(|l| l.name == active_name)
            .unwrap_or(0);

        let mut out_buttons = input.buttons;
        // Deferred radial firing: the method requires &mut self,
        // while inside the loop the layer is borrowed from self.profile.
        let mut radial_fire = false;
        if let Some(layer) = layer_opt {
            let mut ctx = ButtonLoopCtx {
                profile: &self.profile,
                prev_buttons: &mut self.prev_buttons,
                activators: &mut self.activators,
                pulse_until: &mut self.pulse_until,
                prev_effective: &mut self.prev_effective,
                toggle_latched: &mut self.toggle_latched,
                turbo_on: &mut self.turbo_on,
                turbo_last_flip: &mut self.turbo_last_flip,
                turbo_blocked: &mut self.turbo_blocked,
                key_owners: &mut self.key_owners,
                mouse_owners: &mut self.mouse_owners,
                intern: &mut self.intern,
                combo_players: &mut self.combo_players,
                radial: &mut self.radial,
                gyro_master_on: &mut self.gyro_master_on,
                binding_states: &mut self.binding_states,
                has_button_shift: self.has_button_shift,
                has_zone_shift: self.has_zone_shift,
                shift_cache_path: &self.shift_cache_path,
            };
            process_button_loop(
                &mut ctx,
                layer,
                input,
                now_ms,
                &mut out_buttons,
                key_events,
                mouse_events,
                &mut radial_fire,
                active_name,
                shifted_at_start_idx,
                active_layer_idx,
                layer_changed,
            );
        }

        // Radial (4b): releasing the source button fires the selected
        // sector's action as a RADIAL_PULSE_MS pulse. The pulse holds
        // the target (key/mouse via the Radial owner, pad button
        // per frame into out_buttons) and releases it at the deadline.
        if radial_fire {
            self.fire_radial(now_ms);
        }
        self.apply_radial_pulse(now_ms, &mut out_buttons, key_events, mouse_events);

        self.process_combos(
            now_ms,
            &mut out_buttons,
            key_events,
            mouse_events,
            rumble_events,
        );

        // Rumble bindings on top of mappings (patterns): after combos,
        // outside the active layer borrow. The rumble_events stream is shared
        // with combos toward the daemon's mixer.
        self.process_rumble_bindings(
            input.buttons,
            now_ms,
            active_layer_idx,
            layer_changed,
            rumble_events,
        );

        // Stick/trigger zones (p4-4): magnitude from the raw input, before
        // deadzone and curve (computed at frame start above — zone Shift
        // is needed by the active layer). Zone entry = pressing the mappings,
        // exit = releasing. The owner is the global zone index.
        let zone_radial_fire = self.process_zones(
            input,
            now_ms,
            &mags,
            &stick_xy,
            &mut out_buttons,
            key_events,
            mouse_events,
            rumble_events,
        );
        // Zone Radial fires on zone exit (the zone loop is earlier in the
        // frame than button pulse handling) — apply the pulse here.
        if zone_radial_fire {
            self.fire_radial(now_ms);
            self.apply_radial_pulse(now_ms, &mut out_buttons, key_events, mouse_events);
        }

        let mouse_move = self.process_gyro(input, &mut pad, dt_ms, now_ms);

        self.apply_combo_analog_overrides(&mut pad);

        pad.buttons = out_buttons;
        // The output hat comes from the remapped DPAD flags: a mapped D-pad
        // no longer sends a hat to the game, while a button mapped to DPAD does.
        pad.hat = Hat::from_buttons(out_buttons);
        self.prev_buttons = input.buttons;
        // Snapshot of the open menu for the overlay: name, sector labels, and
        // the current selection (None — the stick is in the deadzone).
        let radial_menu = self.radial.as_ref().map(|open| RadialSnapshot {
            name: open.menu.clone(),
            labels: self
                .profile
                .radial_menus
                .iter()
                .find(|m| m.name == open.menu)
                .map(|m| m.sectors.iter().map(|s| s.label.clone()).collect())
                .unwrap_or_default(),
            selected: open.selected,
        });
        out.pad = pad;
        out.mouse_move = mouse_move;
        out.active_layer = self.active_layer_name.clone();
        out.slot_request = slot_request;
        out.shortcut_action = shortcut_action;
        out.radial_menu = radial_menu;
        out.gyro_on = self.gyro_master_on.unwrap_or(self.profile.gyro.enabled);
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "default".into(),
            device: "vader4pro".into(),
            output_device: "xinput".into(),
            layers: vec![crate::profile::Layer {
                name: "base".into(),
                map: Default::default(),
                activators: Default::default(),
                activator_bindings: Vec::new(),
                rumble: Default::default(),
            }],
            analog: Default::default(),
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            radial_menus: Default::default(),
            rumble_patterns: Default::default(),
            gyro: Default::default(),
            stick_to_mouse: Default::default(),
            mouse_to_stick: Default::default(),
            rumble_level: 100,
        }
    }
}

#[cfg(test)]
mod tests;
