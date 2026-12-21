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

use crate::activators::{Activator, ActivatorConfig, ActivatorKind};
use crate::analog::{parse_zone_action, parse_zone_target, StickFilter, ZoneAction};
use crate::combos::{ComboEvent, ComboPlayer};
use crate::gyro::{virtual_gyro, GyroActivationMode, GyroProcessor, GyroStickMerge};
use crate::layers::{LayerStack, ShortcutDetector, SlotHotkeyDetector};
use crate::profile::{Action, Profile};
use crate::radial::{sector_from_stick, RadialSnapshot, RADIAL_PULSE_MS};
use crate::rumble::RumbleMode;
use crate::stick_mouse::{MouseToStickProcessor, StickSide, StickToMouseProcessor};
use flydigi_proto::{Buttons, DeviceState, Hat};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

// The canonical button list and name parsing live in the protocol crate:
// they are part of the normalized device state, not the mapping logic.
// The re-export preserves the old path `input_engine::engine::*`.
pub use flydigi_proto::state::{canonical_button_name, parse_button, ALL_BUTTONS};

const N: usize = ALL_BUTTONS.len();

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    pub code: String,
    pub pressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseEvent {
    pub button: String,
    pub pressed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RumbleEvent {
    pub left: u8,
    pub right: u8,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub duration_ms: u64,
}

impl RumbleEvent {
    /// Zero pulse: immediately kills the mixer's combo slot (stop
    /// of a binding on release/toggle). The daemon sets until=now.
    pub const STOP: Self = Self {
        left: 0,
        right: 0,
        left_trigger: 0,
        right_trigger: 0,
        duration_ms: 0,
    };
}

/// Release events that the caller (daemon) must send before
/// hot-swapping the profile: everything that was held by the old profile.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ReleaseBatch {
    pub key_events: Vec<KeyEvent>,
    pub mouse_events: Vec<MouseEvent>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EngineOutput {
    pub pad: DeviceState,
    pub key_events: Vec<KeyEvent>,
    pub mouse_events: Vec<MouseEvent>,
    pub rumble_events: Vec<RumbleEvent>,
    /// Mouse movement per frame from gyro (p4-5) and stick→mouse (p4-6).
    pub mouse_move: (i32, i32),
    /// Active layer name: an Arc clone with no per-frame allocation (audit
    /// 2026-12-13, P2-2); updated only on a layer/profile change.
    pub active_layer: Arc<str>,
    pub slot_request: Option<usize>,
    pub shortcut_action: Option<String>,
    /// The open radial menu for the overlay; None — the menu is closed.
    pub radial_menu: Option<RadialSnapshot>,
    /// Current state of the gyro master switch (for the UI live state).
    pub gyro_on: bool,
}

/// Owner of a held key/mouse button. A code is released when all owners
/// have released it (e.g. KEY_W can be held by both a stick zone
/// and a button remap — releasing one must not kill the other).
/// `Layer(idx)` is the source index in `ALL_BUTTONS`: two layer sources
/// for one code (`M1->KEY_W`, `M2->KEY_W`) are different owners, releasing
/// one does not release the code while the second holds it (audit 2026-12-10, P1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Layer(usize),
    Zone(usize),
    Combo(usize),
    Radial,
    Binding(usize, usize),
}

type HeldMap = HashMap<String, Vec<Owner>>;

/// Sink for the frame's ordered events: owners write press/release
/// directly into the output list at generation time (audit 2026-12-10, P1:
/// separate pressed/released lists lost the mutual order —
/// `[press, release]` with a live owner killed the code until re-entry).
trait HeldEvent {
    fn push_press(&mut self, code: &str);
    fn push_release(&mut self, code: &str);
}

impl HeldEvent for Vec<KeyEvent> {
    fn push_press(&mut self, code: &str) {
        self.push(KeyEvent {
            code: code.to_string(),
            pressed: true,
        });
    }
    fn push_release(&mut self, code: &str) {
        self.push(KeyEvent {
            code: code.to_string(),
            pressed: false,
        });
    }
}

impl HeldEvent for Vec<MouseEvent> {
    fn push_press(&mut self, code: &str) {
        self.push(MouseEvent {
            button: code.to_string(),
            pressed: true,
        });
    }
    fn push_release(&mut self, code: &str) {
        self.push(MouseEvent {
            button: code.to_string(),
            pressed: false,
        });
    }
}

/// Press a code on behalf of an owner; a press event only if nobody
/// held the code before. Lookup without allocations in steady state.
fn press_held(owners: &mut HeldMap, code: &str, owner: Owner, events: &mut impl HeldEvent) {
    if let Some(set) = owners.get_mut(code) {
        if !set.contains(&owner) {
            set.push(owner);
            if set.len() == 1 {
                events.push_press(code);
            }
        }
    } else {
        owners.insert(code.to_string(), vec![owner]);
        events.push_press(code);
    }
}

/// Release a code on behalf of an owner; a release event only when
/// no owners remain.
fn release_held(owners: &mut HeldMap, code: &str, owner: Owner, events: &mut impl HeldEvent) {
    if let Some(set) = owners.get_mut(code) {
        if let Some(pos) = set.iter().position(|o| *o == owner) {
            set.swap_remove(pos);
            if set.is_empty() {
                owners.remove(code);
                events.push_release(code);
            }
        }
    }
}

/// Release all codes of a specific owner (end of a combo, radial pulse).
fn release_owner(owners: &mut HeldMap, owner: Owner, events: &mut impl HeldEvent) {
    owners.retain(|code, set| {
        if let Some(pos) = set.iter().position(|o| *o == owner) {
            set.swap_remove(pos);
            if set.is_empty() {
                events.push_release(code);
                return false;
            }
        }
        true
    });
}

/// Release all layer codes of any source (layer change).
fn release_layer_owners(owners: &mut HeldMap, events: &mut impl HeldEvent) {
    owners.retain(|code, set| {
        set.retain(|o| !matches!(o, Owner::Layer(_)));
        if set.is_empty() {
            events.push_release(code);
            return false;
        }
        true
    });
}

/// Release everything (profile change): the caller sends these releases to the PAL.
fn drain_held(owners: &mut HeldMap, events: &mut impl HeldEvent) {
    for (code, set) in owners.drain() {
        if !set.is_empty() {
            events.push_release(&code);
        }
    }
}

/// Apply a zone hold target (Hold or a single Chord target): keys and
/// mouse on the zone edges, pad buttons per frame into out_buttons while
/// the zone is active.
#[allow(clippy::too_many_arguments)] // all zone frame parameters in one helper
fn apply_zone_hold_target(
    kind: &str,
    code: &str,
    active: bool,
    entered: bool,
    exited: bool,
    owner: Owner,
    out_buttons: &mut Buttons,
    key_owners: &mut HeldMap,
    mouse_owners: &mut HeldMap,
    key_events: &mut Vec<KeyEvent>,
    mouse_events: &mut Vec<MouseEvent>,
) {
    match kind {
        "key" => {
            if entered {
                press_held(key_owners, code, owner, key_events);
            } else if exited {
                release_held(key_owners, code, owner, key_events);
            }
        }
        "button" => {
            if active {
                if let Some(flag) = parse_button(code) {
                    out_buttons.insert(flag);
                }
            }
        }
        "mouse" => {
            if entered {
                press_held(mouse_owners, code, owner, mouse_events);
            } else if exited {
                release_held(mouse_owners, code, owner, mouse_events);
            }
        }
        _ => {}
    }
}

/// Open radial menu: name, source button index in ALL_BUTTONS,
/// selected sector (None — the stick is in the deadzone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RadialSource {
    Button(usize),
    Zone(usize, usize),
    Binding(usize, usize),
}

#[derive(Debug, Clone)]
struct RadialOpen {
    menu: String,
    source: RadialSource,
    selected: Option<usize>,
}

/// Pulse of the selected sector's action: the target (`key:`/`button:`/`mouse:`)
/// is held until `until`, then released.
#[derive(Debug, Clone)]
struct RadialPulse {
    target: String,
    until: u64,
}

/// Execution state of one action source (the button's main action
/// or an activator binding): each source has its own Turbo/Toggle
/// so multiple actions of one button do not share latches.
#[derive(Debug, Clone, Copy, Default)]
struct ActionExecState {
    toggle_latched: bool,
    turbo_on: bool,
    turbo_last_flip: u64,
    turbo_blocked: bool,
}

/// State of one additional activator binding.
#[derive(Debug, Default)]
struct BindingState {
    detector: Option<Activator>,
    pulse_until: u64,
    prev_effective: bool,
    exec: ActionExecState,
}

/// Action execution context: all mutable engine fields in one bundle
/// so the executor can be a free function (the button loop holds
/// a borrow of the layer from the profile).
struct ActionExecCtx<'a> {
    profile: &'a Profile,
    out_buttons: &'a mut Buttons,
    key_owners: &'a mut HeldMap,
    mouse_owners: &'a mut HeldMap,
    key_events: &'a mut Vec<KeyEvent>,
    mouse_events: &'a mut Vec<MouseEvent>,
    combo_players: &'a mut Vec<Option<ComboPlayer>>,
    radial: &'a mut Option<RadialOpen>,
    gyro_master_on: &'a mut Option<bool>,
    radial_fire: &'a mut bool,
}

#[derive(Debug)]
pub struct Engine {
    profile: Profile,
    prev_buttons: Buttons,
    prev_layer: String,
    toggle_latched: [bool; N],
    turbo_on: [bool; N],
    turbo_last_flip: [u64; N],
    activators: [Option<Activator>; N],
    /// State of additional activator bindings:
    /// (layer index, binding index within the layer) -> detector/pulse/execution.
    binding_states: HashMap<(usize, usize), BindingState>,
    pulse_until: [u64; N],
    prev_effective: [bool; N],
    key_owners: HeldMap,
    mouse_owners: HeldMap,
    layer_stack: LayerStack,
    shortcut_detector: ShortcutDetector,
    slot_detector: SlotHotkeyDetector,
    combo_players: Vec<Option<ComboPlayer>>,
    /// Analog overrides from combo macros: (combo owner,
    /// value). Stick — (x, y), trigger — u8. Applied on top of
    /// the processed input, reset when the combo owner stops.
    combo_stick: [Option<(usize, i16, i16)>; 2],
    combo_trigger: [Option<(usize, u8)>; 2],
    /// Turbo state of zone mappings: (zone_idx, map_idx) -> (on, last flip time).
    /// Timed repetition only via a Turbo assignment; the zone has no direct timer.
    zone_turbo: HashMap<(usize, usize), (bool, u64)>,
    /// Latches of zone Toggle mappings: (zone_idx, map_idx) -> on.
    /// Survive zone exits; release_held/set_profile reset them.
    zone_toggle: HashMap<(usize, usize), bool>,
    /// Pad buttons held by combo steps (`PressButton` without a paired
    /// `ReleaseButton`): (combo, flag). Applied every frame until
    /// the combo releases the button or finishes (audit 2026-12-10:
    /// the button used to live for one event frame and vanish on Pause).
    combo_held_buttons: Vec<(usize, Buttons)>,
    /// Rumble bindings on top of mappings: pattern players by canonical
    /// source button name (isolated from Action::Combo).
    rumble_players: BTreeMap<String, ComboPlayer>,
    /// Precomputation: whether the profile has rumble bindings — the hot path
    /// skips processing without allocations (like has_button_shift, P2-2).
    has_rumble_bindings: bool,
    /// Previous activity of zone mappings: (zone_idx, map_idx) -> active.
    /// Key/mouse zones work on entry/exit edges, not on the level:
    /// after `release_held` an active zone will not re-press the code by itself.
    zone_prev_active: HashMap<(usize, usize), bool>,
    /// Zone Turbo mappings suppressed by `release_held` until zone exit.
    zone_suppressed: std::collections::HashSet<(usize, usize)>,
    /// Turbo sources suppressed by `release_held` until physical release.
    turbo_blocked: [bool; N],
    /// The open radial menu and the selected sector's pulse (Phase 4b).
    radial: Option<RadialOpen>,
    radial_pulse: Option<RadialPulse>,
    gyro_processor: GyroProcessor,
    /// Gyro toggle state (Toggle mode): on/off.
    gyro_toggle_on: bool,
    /// Gyro master switch from a mapping (GyroToggle/GyroOn/GyroOff).
    /// None — no explicit override yet: gyro-aim follows
    /// the profile's gyro.enabled, and passthrough/virtual gyro into the
    /// output pad work as before. Some(true) — force both aim
    /// and output gyro on; Some(false) — turn everything off.
    gyro_master_on: Option<bool>,
    /// Whether the gyro activation button was held on the previous frame (edge for Toggle).
    prev_gyro_activation_held: bool,
    prev_now_ms: Option<u64>,
    stick_mouse_processor: StickToMouseProcessor,
    /// Per-stick jitter↔smooth filters (user request 2026-12-19): applied
    /// to the raw signal before deadzone/curve; reset on profile switch.
    stick_filters: [StickFilter; 2],
    mouse_stick_processor: MouseToStickProcessor,
    pending_mouse_delta: (i32, i32),
    /// Shift chain cache (audit 2026-12-13, P2-2): profiles without Shift
    /// do not build the chain at all; with button Shift the recomputation
    /// happens only when the button set changes; zone Shift depends on analog
    /// input and is recomputed every frame (such profiles are rare).
    has_button_shift: bool,
    has_zone_shift: bool,
    shift_cache_key: Buttons,
    shift_cache_valid: bool,
    shift_cache_path: Vec<String>,
    shift_cache_current: usize,
    /// Zone hysteresis (P2-1): previous-frame zone activity by
    /// global zone index (LS/RS/LT/RT order).
    zone_hyst: Vec<bool>,
    /// Active layer name for EngineOutput: an Arc clone — no allocation.
    active_layer_name: Arc<str>,
}

/// Profile flags for the hot path: whether there is Shift among button
/// actions and among zone mappings. Recomputed only on a profile change.
fn profile_shift_flags(profile: &Profile) -> (bool, bool) {
    let button = profile
        .layers
        .iter()
        .any(|l| l.map.values().any(|a| matches!(a, Action::Shift { .. })));
    let zone = [
        &profile.analog.left_stick.zones,
        &profile.analog.right_stick.zones,
        &profile.analog.left_trigger.zones,
        &profile.analog.right_trigger.zones,
    ]
    .iter()
    .any(|zones| {
        zones.iter().any(|z| {
            z.mappings
                .iter()
                .any(|m| matches!(parse_zone_action(m), Some(ZoneAction::Shift(_))))
        })
    });
    (button, zone)
}

/// Total number of zones in the profile (size of the hysteresis array).
fn profile_zone_count(profile: &Profile) -> usize {
    profile.analog.left_stick.zones.len()
        + profile.analog.right_stick.zones.len()
        + profile.analog.left_trigger.zones.len()
        + profile.analog.right_trigger.zones.len()
}

/// Whether the profile has any rumble bindings — button (`Layer.rumble`) or
/// zone (`rumble:<pattern>` mappings, owner request 2026-12-21). Precomputed
/// on profile change: the hot path skips the rumble stage entirely when false.
fn profile_has_rumble(profile: &Profile) -> bool {
    if profile.layers.iter().any(|l| !l.rumble.is_empty()) {
        return true;
    }
    [
        &profile.analog.left_stick.zones,
        &profile.analog.right_stick.zones,
        &profile.analog.left_trigger.zones,
        &profile.analog.right_trigger.zones,
    ]
    .iter()
    .any(|zones| {
        zones.iter().any(|z| {
            z.mappings
                .iter()
                .any(|m| matches!(parse_zone_action(m), Some(ZoneAction::Rumble(_))))
        })
    })
}

/// Normalized stick-filter output back to the i16 stick scale. The 32768
/// divisor/multiplier is a power of two, so with filtering off the
/// i16 -> f32 -> i16 roundtrip is exact.
fn filter_to_i16(v: f32) -> i16 {
    (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

/// Execute one source action (the button's main one or an activator
/// binding) at the effective press eff_pressed (accounting for the
/// activator pulse at the caller). `owner`/`radial_source` distinguish
/// sources of the same codes and radial menus of different sources.
#[allow(clippy::too_many_arguments)]
fn execute_action(
    ctx: &mut ActionExecCtx,
    action: &Action,
    state: &mut ActionExecState,
    owner: Owner,
    radial_source: RadialSource,
    eff_pressed: bool,
    eff_was: bool,
    now_ms: u64,
    stick_rx: i16,
    stick_ry: i16,
) {
    match action {
        Action::Button { code } => {
            if code.eq_ignore_ascii_case("none")
                || code.eq_ignore_ascii_case("mute")
                || code.is_empty()
            {
            } else if let Some(target) = parse_button(code) {
                if eff_pressed {
                    ctx.out_buttons.insert(target);
                }
            }
        }
        Action::Key { code } => {
            if eff_pressed && !eff_was {
                press_held(ctx.key_owners, code, owner, ctx.key_events);
            } else if !eff_pressed && eff_was {
                release_held(ctx.key_owners, code, owner, ctx.key_events);
            }
        }
        Action::MouseButton { button } => {
            if eff_pressed && !eff_was {
                press_held(ctx.mouse_owners, button, owner, ctx.mouse_events);
            } else if !eff_pressed && eff_was {
                release_held(ctx.mouse_owners, button, owner, ctx.mouse_events);
            }
        }
        Action::Turbo { code, rate_hz } => {
            let rate = (*rate_hz).clamp(1, 50) as u64;
            let half = (1000 / rate / 2).max(1);
            // Audit 2026-12-10: turbo works from the EFFECTIVE
            // press (accounting for the activator), not the raw one —
            // Double+Turbo used to start on the first click.
            // Blocking after release_held lasts until release.
            if state.turbo_blocked {
                if !eff_pressed {
                    state.turbo_blocked = false;
                    state.turbo_on = false;
                    state.turbo_last_flip = 0;
                    if code.starts_with("KEY_") {
                        release_held(ctx.key_owners, code, owner, ctx.key_events);
                    }
                }
            } else if eff_pressed && !eff_was {
                state.turbo_on = true;
                state.turbo_last_flip = now_ms;
            }
            if !state.turbo_blocked && eff_pressed {
                if now_ms.saturating_sub(state.turbo_last_flip) >= half {
                    state.turbo_on = !state.turbo_on;
                    state.turbo_last_flip = now_ms;
                }
                if state.turbo_on {
                    if let Some(target) = parse_button(code) {
                        ctx.out_buttons.insert(target);
                    } else if code.starts_with("KEY_") {
                        press_held(ctx.key_owners, code, owner, ctx.key_events);
                    }
                } else if code.starts_with("KEY_") {
                    release_held(ctx.key_owners, code, owner, ctx.key_events);
                }
            } else if !state.turbo_blocked {
                if code.starts_with("KEY_") {
                    release_held(ctx.key_owners, code, owner, ctx.key_events);
                }
                state.turbo_on = false;
                state.turbo_last_flip = 0;
            }
        }
        Action::Toggle { code } => {
            // Like Turbo, Toggle works from the effective press:
            // Double+Toggle does not switch on the first click.
            if eff_pressed && !eff_was {
                state.toggle_latched = !state.toggle_latched;
                if code.starts_with("KEY_") {
                    if state.toggle_latched {
                        press_held(ctx.key_owners, code, owner, ctx.key_events);
                    } else {
                        release_held(ctx.key_owners, code, owner, ctx.key_events);
                    }
                }
            }
            if state.toggle_latched {
                if let Some(target) = parse_button(code) {
                    ctx.out_buttons.insert(target);
                }
            }
        }
        Action::Shift { .. } => {}
        Action::GyroToggle => {
            if eff_pressed && !eff_was {
                *ctx.gyro_master_on =
                    Some(!(*ctx.gyro_master_on).unwrap_or(ctx.profile.gyro.enabled));
            }
        }
        Action::GyroOn => {
            if eff_pressed && !eff_was {
                *ctx.gyro_master_on = Some(true);
            }
        }
        Action::GyroOff => {
            if eff_pressed && !eff_was {
                *ctx.gyro_master_on = Some(false);
            }
        }
        Action::Chord { targets } => {
            // Chord: simultaneous press of all targets while
            // the source is held. Keys/mouse on the edges via
            // owners, pad buttons per frame into out_buttons.
            for t in targets {
                if let Some(code) = t.strip_prefix("key:") {
                    if eff_pressed && !eff_was {
                        press_held(ctx.key_owners, code, owner, ctx.key_events);
                    } else if !eff_pressed && eff_was {
                        release_held(ctx.key_owners, code, owner, ctx.key_events);
                    }
                } else if let Some(code) = t.strip_prefix("button:") {
                    if eff_pressed {
                        if let Some(flag) = parse_button(code) {
                            ctx.out_buttons.insert(flag);
                        }
                    }
                } else if let Some(btn) = t.strip_prefix("mouse:") {
                    if eff_pressed && !eff_was {
                        press_held(ctx.mouse_owners, btn, owner, ctx.mouse_events);
                    } else if !eff_pressed && eff_was {
                        release_held(ctx.mouse_owners, btn, owner, ctx.mouse_events);
                    }
                }
            }
        }
        Action::Radial { menu } => {
            // Radial menu (4b): open while the source button
            // is held; sector — right stick deflection;
            // on release the sector's action fires as a pulse.
            if eff_pressed && !eff_was && ctx.profile.radial_menus.iter().any(|m| &m.name == menu) {
                *ctx.radial = Some(RadialOpen {
                    menu: menu.clone(),
                    source: radial_source,
                    selected: None,
                });
            }
            if eff_pressed {
                if let Some(open) = (*ctx.radial).as_mut() {
                    let count = ctx
                        .profile
                        .radial_menus
                        .iter()
                        .find(|m| m.name == *menu)
                        .map(|m| m.sectors.len())
                        .unwrap_or(0);
                    open.selected = sector_from_stick(
                        stick_rx as f32 / 32768.0,
                        stick_ry as f32 / 32768.0,
                        count,
                    );
                }
            } else if eff_was
                && (*ctx.radial).as_ref().map(|open| open.source) == Some(radial_source)
            {
                *ctx.radial_fire = true;
            }
        }
        Action::Combo { name } => {
            if eff_pressed && !eff_was {
                if let Some(idx) = ctx.profile.combos.iter().position(|c| &c.name == name) {
                    let slot = &mut ctx.combo_players[idx];
                    if slot.is_none() {
                        *slot = Some(ComboPlayer::new(ctx.profile.combos[idx].clone()));
                    }
                    if let Some(player) = slot.as_mut() {
                        if !player.is_running() {
                            player.start(now_ms);
                        }
                    }
                }
            }
        }
    }
}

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
            .unwrap_or_else(|_| ShortcutDetector::new(Vec::new()).unwrap());
        let slot_detector = SlotHotkeyDetector::new(profile.slot_hotkeys.clone())
            .unwrap_or_else(|_| SlotHotkeyDetector::new(Vec::new()).unwrap());
        let combo_players = vec![None; profile.combos.len()];
        let (has_button_shift, has_zone_shift) = profile_shift_flags(&profile);
        let zone_hyst = vec![false; profile_zone_count(&profile)];
        let active_layer_name: Arc<str> = Arc::from(base.as_str());
        Self {
            layer_stack: LayerStack::new(base.clone()),
            prev_layer: base,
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
        self.prev_layer = base.clone();
        self.layer_stack = LayerStack::new(base);
        let (has_button_shift, has_zone_shift) = profile_shift_flags(&self.profile);
        self.has_button_shift = has_button_shift;
        self.has_zone_shift = has_zone_shift;
        self.shift_cache_valid = false;
        self.shift_cache_path.clear();
        self.shift_cache_current = 0;
        self.zone_hyst = vec![false; profile_zone_count(&self.profile)];
        self.active_layer_name = Arc::from(self.layer_stack.base());
        self.shortcut_detector = ShortcutDetector::new(self.profile.shortcuts.clone())
            .unwrap_or_else(|_| ShortcutDetector::new(Vec::new()).unwrap());
        self.slot_detector = SlotHotkeyDetector::new(self.profile.slot_hotkeys.clone())
            .unwrap_or_else(|_| SlotHotkeyDetector::new(Vec::new()).unwrap());
        self.shortcut_detector.seed(self.prev_buttons);
        self.slot_detector.seed(self.prev_buttons);
        batch
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Zone activity with hysteresis (audit 2026-12-13, P2-1): entry uses
    /// the regular boundaries, holding an active zone uses boundaries widened
    /// by ZONE_HYSTERESIS. Reads the previous frame's state; only the main
    /// zone loop writes it (the Shift computation at frame start does not).
    fn zone_active_now(
        &self,
        zone_idx: usize,
        src: usize,
        zone: &crate::analog::AnalogZone,
        mags: &[f32; 4],
        stick_xy: &[(f32, f32); 4],
    ) -> bool {
        let was = self.zone_hyst.get(zone_idx).copied().unwrap_or(false);
        if src < 2 {
            if was {
                zone.contains_directional_hyst(
                    mags[src],
                    stick_xy[src].0,
                    stick_xy[src].1,
                    crate::analog::ZONE_HYSTERESIS,
                )
            } else {
                zone.contains_directional(mags[src], stick_xy[src].0, stick_xy[src].1)
            }
        } else if was {
            zone.contains_hyst(mags[src], crate::analog::ZONE_HYSTERESIS)
        } else {
            zone.contains(mags[src])
        }
    }

    /// Apply the frame's radial sector pulse: the target is held until
    /// the deadline, then released by the Radial owner.
    fn apply_radial_pulse(
        &mut self,
        now_ms: u64,
        out_buttons: &mut Buttons,
        key_events: &mut Vec<KeyEvent>,
        mouse_events: &mut Vec<MouseEvent>,
    ) {
        if let Some(pulse) = self.radial_pulse.take() {
            if now_ms < pulse.until {
                match crate::profile::parse_target(&pulse.target) {
                    Some(("key", code)) => {
                        press_held(&mut self.key_owners, code, Owner::Radial, key_events)
                    }
                    Some(("mouse", button)) => {
                        press_held(&mut self.mouse_owners, button, Owner::Radial, mouse_events)
                    }
                    Some(("button", name)) => {
                        if let Some(flag) = parse_button(name) {
                            out_buttons.insert(flag);
                        }
                    }
                    _ => {}
                }
                self.radial_pulse = Some(pulse);
            } else {
                release_owner(&mut self.key_owners, Owner::Radial, key_events);
                release_owner(&mut self.mouse_owners, Owner::Radial, mouse_events);
            }
        }
    }

    /// Close the radial menu and fire the selected sector's action:
    /// a macro starts the player, other targets fire as a pulse of
    /// RADIAL_PULSE_MS (see radial_pulse handling in process_with_dt).
    fn fire_radial(&mut self, now_ms: u64) {
        let Some(open) = self.radial.take() else {
            return;
        };
        let Some(sector_idx) = open.selected else {
            return;
        };
        let Some(sector) = self
            .profile
            .radial_menus
            .iter()
            .find(|m| m.name == open.menu)
            .and_then(|m| m.sectors.get(sector_idx))
        else {
            return;
        };
        if let Some(name) = sector.target.strip_prefix("combo:") {
            if let Some(idx) = self.profile.combos.iter().position(|c| c.name == name) {
                let slot = &mut self.combo_players[idx];
                if slot.is_none() {
                    *slot = Some(ComboPlayer::new(self.profile.combos[idx].clone()));
                }
                if let Some(player) = slot.as_mut() {
                    if !player.is_running() {
                        player.start(now_ms);
                    }
                }
            }
            return;
        }
        self.radial_pulse = Some(RadialPulse {
            target: sector.target.clone(),
            until: now_ms.saturating_add(RADIAL_PULSE_MS),
        });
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
        let (flx, fly) = self.stick_filters[0].apply(
            input.lx as f32 / 32768.0,
            input.ly as f32 / 32768.0,
            self.profile.analog.left_stick.filtering,
            dt_ms,
        );
        let (frx, fry) = self.stick_filters[1].apply(
            input.rx as f32 / 32768.0,
            input.ry as f32 / 32768.0,
            self.profile.analog.right_stick.filtering,
            dt_ms,
        );
        let flx_i = filter_to_i16(flx);
        let fly_i = filter_to_i16(fly);
        let frx_i = filter_to_i16(frx);
        let fry_i = filter_to_i16(fry);
        let (lx, ly) = self.profile.analog.left_stick.process(flx_i, fly_i);
        let (rx, ry) = self.profile.analog.right_stick.process(frx_i, fry_i);
        pad.lx = lx;
        pad.ly = ly;
        pad.rx = rx;
        pad.ry = ry;
        pad.lt = self.profile.analog.left_trigger.process(input.lt);
        pad.rt = self.profile.analog.right_trigger.process(input.rt);

        let mut key_events = Vec::new();
        let mut mouse_events = Vec::new();
        let mut rumble_events = Vec::new();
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
        let zone_lists = [
            &self.profile.analog.left_stick.zones,
            &self.profile.analog.right_stick.zones,
            &self.profile.analog.left_trigger.zones,
            &self.profile.analog.right_trigger.zones,
        ];
        // Active zone Shift: the last match in the order
        // LS -> RS -> LT -> RT wins (zones are global, not per layer).
        // Activity uses the previous frame's hysteresis (like the main
        // zone loop below), otherwise a Shift zone would jitter at the boundary.
        let mut zone_shift_target: Option<&str> = None;
        {
            let mut zi = 0usize;
            for (src, zones) in zone_lists.iter().enumerate() {
                for zone in zones.iter() {
                    let active = self.zone_active_now(zi, src, zone, &mags, &stick_xy);
                    zi += 1;
                    if !active {
                        continue;
                    }
                    for mapping in &zone.mappings {
                        if let Some(ZoneAction::Shift(layer)) = parse_zone_action(mapping) {
                            if self.profile.layers.iter().any(|l| l.name == layer) {
                                zone_shift_target = Some(layer);
                            }
                        }
                    }
                }
            }
        }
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
        let need_walk = self.has_button_shift || zone_shift_target.is_some();
        if need_walk {
            let cache_hit = self.has_button_shift
                && !self.has_zone_shift
                && self.shift_cache_valid
                && self.shift_cache_key == input.buttons;
            if !cache_hit {
                self.shift_cache_path.clear();
                self.shift_cache_current = 0;
                if !self.profile.layers.is_empty() {
                    self.shift_cache_path
                        .push(self.profile.layers[0].name.clone());
                    loop {
                        let next: Option<&str> = {
                            let current = &self.shift_cache_path[self.shift_cache_current];
                            self.profile
                                .layers
                                .iter()
                                .find(|l| l.name == *current)
                                .and_then(|layer| {
                                    layer.map.iter().find_map(|(name, action)| {
                                        if let Action::Shift { layer: target } = action {
                                            let flag = parse_button(name)?;
                                            if input.buttons.contains(flag) {
                                                return Some(target.as_str());
                                            }
                                        }
                                        None
                                    })
                                })
                        };
                        match next {
                            Some(target) if !self.shift_cache_path.iter().any(|s| s == target) => {
                                self.shift_cache_path.push(target.to_string());
                                self.shift_cache_current = self.shift_cache_path.len() - 1;
                            }
                            _ => break,
                        }
                    }
                }
                // Zone Shift on top of the button chain: the target layer is active
                // while the input is in the zone (target = base means return to base).
                if let Some(target) = zone_shift_target {
                    if let Some(pos) = self.shift_cache_path.iter().position(|s| s == target) {
                        self.shift_cache_current = pos;
                    } else if !self.shift_cache_path.is_empty() {
                        self.shift_cache_path.push(target.to_string());
                        self.shift_cache_current = self.shift_cache_path.len() - 1;
                    }
                }
                self.shift_cache_key = input.buttons;
                self.shift_cache_valid = true;
            }
            // Activation from the cache: allocate only on an actual layer change.
            if let Some(current) = self.shift_cache_path.get(self.shift_cache_current) {
                if current != &self.shift_cache_path[0] {
                    if self.layer_stack.shifted() != Some(current.as_str()) {
                        self.layer_stack.activate_shift(current);
                    }
                } else {
                    self.layer_stack.clear();
                }
            }
        } else if self.layer_stack.shifted().is_some() {
            self.layer_stack.clear();
        }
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
        let active_name = self.layer_stack.current();
        let layer_changed = active_name != self.prev_layer;
        if layer_changed {
            release_layer_owners(&mut self.key_owners, &mut key_events);
            release_layer_owners(&mut self.mouse_owners, &mut mouse_events);
            release_owner(&mut self.key_owners, Owner::Radial, &mut key_events);
            release_owner(&mut self.mouse_owners, Owner::Radial, &mut mouse_events);
            self.radial = None;
            self.radial_pulse = None;
            self.toggle_latched = [false; N];
            self.turbo_on = [false; N];
            self.turbo_last_flip = [0; N];
            self.pulse_until = [0; N];
            self.prev_effective = [false; N];
            self.binding_states.clear();
            self.prev_layer = active_name.to_string();
            self.active_layer_name = Arc::from(active_name);
        }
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
            // Two-phase remap: first remove all mapped sources,
            // otherwise swap A<->B breaks — the first entry's target would be
            // removed while processing the second (test swap_a_b).
            for (name, flag) in ALL_BUTTONS {
                if layer.map.contains_key(name) {
                    out_buttons.remove(flag);
                }
            }
            // Audit 2026-12-10: Shift buttons of candidate layers (base,
            // shifted at frame start, active after Shift processing,
            // this frame's Shift chain) must not leak into the virtual
            // pad while in a shifted layer where they are not mapped
            // (they used to stay in out_buttons). Without Shift in the profile
            // there is nothing to suppress — the block is skipped (P2-2, no allocations).
            if self.has_button_shift || self.has_zone_shift {
                for (li, l) in self.profile.layers.iter().enumerate() {
                    let is_candidate = li == 0
                        || Some(li) == shifted_at_start_idx
                        || l.name == active_name
                        || self.shift_cache_path.iter().any(|s| s == &l.name);
                    if !is_candidate {
                        continue;
                    }
                    for (name, action) in &l.map {
                        if matches!(action, Action::Shift { .. }) {
                            if let Some(flag) = parse_button(name) {
                                out_buttons.remove(flag);
                            }
                        }
                    }
                }
            }
            for (i, (name, flag)) in ALL_BUTTONS.iter().enumerate() {
                let pressed = input.buttons.contains(*flag);
                let was_pressed = self.prev_buttons.contains(*flag);
                let Some(action) = layer.map.get(*name) else {
                    continue;
                };
                // Activator (Phase 4): non-Start activators produce a pulse
                // that becomes a virtual press for 50 ms.
                // Audit 2026-12-10: on a layer change in this frame a held
                // button is re-applied in the new layer (eff_was=false):
                // the old layer's owners were already released above, and without
                // this Key/Mouse/Chord would not press until re-pressed.
                let mut eff_pressed = pressed;
                let mut eff_was = if layer_changed { false } else { was_pressed };
                if let Some(cfg) = layer.activators.get(*name) {
                    if cfg.kind != ActivatorKind::Start {
                        let slot = &mut self.activators[i];
                        if slot.as_ref().map(|a| a.config() != *cfg).unwrap_or(true) {
                            *slot = Some(Activator::new(*cfg));
                        }
                        let fired = slot
                            .as_mut()
                            .map(|activator| activator.update(pressed, now_ms))
                            .unwrap_or(false);
                        if fired {
                            self.pulse_until[i] = now_ms.saturating_add(50);
                        }
                        eff_pressed =
                            fired || (self.pulse_until[i] != 0 && now_ms < self.pulse_until[i]);
                        eff_was = self.prev_effective[i];
                        self.prev_effective[i] = eff_pressed;
                    }
                }
                let mut exec_state = ActionExecState {
                    toggle_latched: self.toggle_latched[i],
                    turbo_on: self.turbo_on[i],
                    turbo_last_flip: self.turbo_last_flip[i],
                    turbo_blocked: self.turbo_blocked[i],
                };
                {
                    let mut ctx = ActionExecCtx {
                        profile: &self.profile,
                        out_buttons: &mut out_buttons,
                        key_owners: &mut self.key_owners,
                        mouse_owners: &mut self.mouse_owners,
                        key_events: &mut key_events,
                        mouse_events: &mut mouse_events,
                        combo_players: &mut self.combo_players,
                        radial: &mut self.radial,
                        gyro_master_on: &mut self.gyro_master_on,
                        radial_fire: &mut radial_fire,
                    };
                    execute_action(
                        &mut ctx,
                        action,
                        &mut exec_state,
                        Owner::Layer(i),
                        RadialSource::Button(i),
                        eff_pressed,
                        eff_was,
                        now_ms,
                        input.rx,
                        input.ry,
                    );
                }
                self.toggle_latched[i] = exec_state.toggle_latched;
                self.turbo_on[i] = exec_state.turbo_on;
                self.turbo_last_flip[i] = exec_state.turbo_last_flip;
                self.turbo_blocked[i] = exec_state.turbo_blocked;
                // Additional activator bindings of this button: each with
                // its own detector, 50 ms pulse, and action.
                for (bi, binding) in layer.activator_bindings.iter().enumerate() {
                    if parse_button(&binding.button) != Some(*flag) {
                        continue;
                    }
                    let cfg = ActivatorConfig {
                        kind: binding.kind,
                        window_ms: binding.window_ms,
                        long_ms: binding.long_ms,
                    };
                    let st = self
                        .binding_states
                        .entry((active_layer_idx, bi))
                        .or_default();
                    if st
                        .detector
                        .as_ref()
                        .map(|a| a.config() != cfg)
                        .unwrap_or(true)
                    {
                        st.detector = Some(Activator::new(cfg));
                    }
                    let fired = st
                        .detector
                        .as_mut()
                        .map(|a| a.update(pressed, now_ms))
                        .unwrap_or(false);
                    if fired {
                        st.pulse_until = now_ms.saturating_add(50);
                    }
                    let b_pressed = fired || (st.pulse_until != 0 && now_ms < st.pulse_until);
                    let b_was = if layer_changed {
                        false
                    } else {
                        st.prev_effective
                    };
                    st.prev_effective = b_pressed;
                    let mut ctx = ActionExecCtx {
                        profile: &self.profile,
                        out_buttons: &mut out_buttons,
                        key_owners: &mut self.key_owners,
                        mouse_owners: &mut self.mouse_owners,
                        key_events: &mut key_events,
                        mouse_events: &mut mouse_events,
                        combo_players: &mut self.combo_players,
                        radial: &mut self.radial,
                        gyro_master_on: &mut self.gyro_master_on,
                        radial_fire: &mut radial_fire,
                    };
                    execute_action(
                        &mut ctx,
                        &binding.action,
                        &mut st.exec,
                        Owner::Binding(active_layer_idx, bi),
                        RadialSource::Binding(active_layer_idx, bi),
                        b_pressed,
                        b_was,
                        now_ms,
                        input.rx,
                        input.ry,
                    );
                }
            }
        }

        // Radial (4b): releasing the source button fires the selected
        // sector's action as a RADIAL_PULSE_MS pulse. The pulse holds
        // the target (key/mouse via the Radial owner, pad button
        // per frame into out_buttons) and releases it at the deadline.
        if radial_fire {
            self.fire_radial(now_ms);
        }
        self.apply_radial_pulse(now_ms, &mut out_buttons, &mut key_events, &mut mouse_events);

        // Combos (p4-3): players are updated every frame, their events
        // are applied on top of the regular remap. A finished combo
        // releases its keys/mouse buttons even if it had no release
        // steps — sticking is unacceptable.
        for idx in 0..self.combo_players.len() {
            let Some(player) = self.combo_players[idx].as_mut() else {
                continue;
            };
            let events = player.update(now_ms);
            let running = player.is_running();
            for ev in events {
                match ev {
                    ComboEvent::PressButton { code } => {
                        // Audit 2026-12-10: a pad button is held by the
                        // combo_held_buttons state, not by a single event frame —
                        // otherwise `PressButton, Pause, ReleaseButton` lost
                        // the button for the whole pause. Applied below every frame.
                        if let Some(flag) = parse_button(&code) {
                            if !self.combo_held_buttons.contains(&(idx, flag)) {
                                self.combo_held_buttons.push((idx, flag));
                            }
                        }
                    }
                    ComboEvent::ReleaseButton { code } => {
                        if let Some(flag) = parse_button(&code) {
                            self.combo_held_buttons
                                .retain(|(owner, held)| !(*owner == idx && *held == flag));
                        }
                    }
                    ComboEvent::PressKey { code } => {
                        press_held(
                            &mut self.key_owners,
                            &code,
                            Owner::Combo(idx),
                            &mut key_events,
                        );
                    }
                    ComboEvent::ReleaseKey { code } => {
                        release_held(
                            &mut self.key_owners,
                            &code,
                            Owner::Combo(idx),
                            &mut key_events,
                        );
                    }
                    ComboEvent::PressMouse { button } => {
                        press_held(
                            &mut self.mouse_owners,
                            &button,
                            Owner::Combo(idx),
                            &mut mouse_events,
                        );
                    }
                    ComboEvent::ReleaseMouse { button } => {
                        release_held(
                            &mut self.mouse_owners,
                            &button,
                            Owner::Combo(idx),
                            &mut mouse_events,
                        );
                    }
                    ComboEvent::Stick { side, x, y } => {
                        self.combo_stick[side.index()] = Some((idx, x, y));
                    }
                    ComboEvent::Trigger { side, value } => {
                        self.combo_trigger[side.index()] = Some((idx, value));
                    }
                    ComboEvent::Rumble {
                        left,
                        right,
                        left_trigger,
                        right_trigger,
                        duration_ms,
                    } => {
                        rumble_events.push(RumbleEvent {
                            left,
                            right,
                            left_trigger,
                            right_trigger,
                            duration_ms,
                        });
                    }
                }
            }
            if !running {
                // Held pad buttons are removed AFTER the application below:
                // a combo that finished this frame on PressButton must
                // show the button this frame and remove it next frame.
                release_owner(&mut self.key_owners, Owner::Combo(idx), &mut key_events);
                release_owner(&mut self.mouse_owners, Owner::Combo(idx), &mut mouse_events);
                // Remove this combo's analog overrides.
                for s in 0..2 {
                    if self.combo_stick[s]
                        .map(|(o, _, _)| o == idx)
                        .unwrap_or(false)
                    {
                        self.combo_stick[s] = None;
                    }
                    if self.combo_trigger[s]
                        .map(|(o, _)| o == idx)
                        .unwrap_or(false)
                    {
                        self.combo_trigger[s] = None;
                    }
                }
                self.combo_players[idx] = None;
            }
        }
        // Combo-held pad buttons go into the output pad every frame.
        for (_, flag) in &self.combo_held_buttons {
            out_buttons.insert(*flag);
        }
        // Now remove the held buttons of finished combos.
        {
            let running: Vec<usize> = self
                .combo_players
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.as_ref().map(|p| p.is_running()).unwrap_or(false))
                .map(|(idx, _)| idx)
                .collect();
            self.combo_held_buttons
                .retain(|(owner, _)| running.contains(owner));
        }

        // Rumble bindings on top of mappings (patterns): after combos,
        // outside the active layer borrow. The rumble_events stream is shared
        // with combos toward the daemon's mixer.
        self.process_rumble_bindings(
            input.buttons,
            now_ms,
            active_layer_idx,
            layer_changed,
            &mut rumble_events,
        );

        // Stick/trigger zones (p4-4): magnitude from the raw input, before
        // deadzone and curve (computed at frame start above — zone Shift
        // is needed by the active layer). Zone entry = pressing the mappings,
        // exit = releasing. The owner is the global zone index.
        let mut zone_radial_fire = false;
        // Re-borrow the zone lists: the early borrow above is only needed
        // by the Shift computation; otherwise it would live through the frame's fire_radial.
        let zone_lists = [
            &self.profile.analog.left_stick.zones,
            &self.profile.analog.right_stick.zones,
            &self.profile.analog.left_trigger.zones,
            &self.profile.analog.right_trigger.zones,
        ];
        let mut zone_idx = 0usize;
        for (src, zones) in zone_lists.iter().enumerate() {
            for zone in zones.iter() {
                // Sticks account for the deflection direction, triggers —
                // magnitude only. Hysteresis (P2-1): entry at the regular boundaries,
                // exit beyond the widened ones — boundary jitter does not click the zone.
                let active = self.zone_active_now(zone_idx, src, zone, &mags, &stick_xy);
                if let Some(h) = self.zone_hyst.get_mut(zone_idx) {
                    *h = active;
                }
                let owner = Owner::Zone(zone_idx);
                for (map_idx, mapping) in zone.mappings.iter().enumerate() {
                    let prev_active = self
                        .zone_prev_active
                        .insert((zone_idx, map_idx), active)
                        .unwrap_or(false);
                    let entered = active && !prev_active;
                    let exited = !active && prev_active;
                    match parse_zone_action(mapping) {
                        Some(ZoneAction::Hold(t)) => apply_zone_hold_target(
                            t.kind,
                            t.code,
                            active,
                            entered,
                            exited,
                            owner,
                            &mut out_buttons,
                            &mut self.key_owners,
                            &mut self.mouse_owners,
                            &mut key_events,
                            &mut mouse_events,
                        ),
                        // Timed repetition via a Turbo assignment:
                        // `turbo:<rate_hz>:<key|button|mouse>:<code>`.
                        Some(ZoneAction::Turbo { rate_hz, target }) => {
                            // After release_held the turbo mapping stays silent
                            // until the stick leaves the zone and enters again.
                            if self.zone_suppressed.contains(&(zone_idx, map_idx)) {
                                self.zone_turbo
                                    .insert((zone_idx, map_idx), (false, u64::MAX));
                            } else {
                                let rate = rate_hz.clamp(1, 50) as u64;
                                let half = (1000 / rate / 2).max(1);
                                let (mut on, mut last) = self
                                    .zone_turbo
                                    .get(&(zone_idx, map_idx))
                                    .copied()
                                    .unwrap_or((false, u64::MAX));
                                if active {
                                    if last == u64::MAX {
                                        on = true;
                                        last = now_ms;
                                    } else if now_ms.saturating_sub(last) >= half {
                                        on = !on;
                                        last = now_ms;
                                    }
                                } else {
                                    on = false;
                                    last = u64::MAX;
                                }
                                self.zone_turbo.insert((zone_idx, map_idx), (on, last));
                                let on = on && active;
                                match target.kind {
                                    "key" => {
                                        if on {
                                            press_held(
                                                &mut self.key_owners,
                                                target.code,
                                                owner,
                                                &mut key_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.key_owners,
                                                target.code,
                                                owner,
                                                &mut key_events,
                                            );
                                        }
                                    }
                                    "button" => {
                                        if on {
                                            if let Some(flag) = parse_button(target.code) {
                                                out_buttons.insert(flag);
                                            }
                                        }
                                    }
                                    "mouse" => {
                                        if on {
                                            press_held(
                                                &mut self.mouse_owners,
                                                target.code,
                                                owner,
                                                &mut mouse_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.mouse_owners,
                                                target.code,
                                                owner,
                                                &mut mouse_events,
                                            );
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        // Zone Toggle: zone entry flips the latch;
                        // an enabled target stays pressed outside the zone too.
                        Some(ZoneAction::Toggle { target }) => {
                            if entered {
                                let on = {
                                    let latch = self
                                        .zone_toggle
                                        .entry((zone_idx, map_idx))
                                        .or_insert(false);
                                    *latch = !*latch;
                                    *latch
                                };
                                match target.kind {
                                    "key" => {
                                        if on {
                                            press_held(
                                                &mut self.key_owners,
                                                target.code,
                                                owner,
                                                &mut key_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.key_owners,
                                                target.code,
                                                owner,
                                                &mut key_events,
                                            );
                                        }
                                    }
                                    "mouse" => {
                                        if on {
                                            press_held(
                                                &mut self.mouse_owners,
                                                target.code,
                                                owner,
                                                &mut mouse_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.mouse_owners,
                                                target.code,
                                                owner,
                                                &mut mouse_events,
                                            );
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            if target.kind == "button"
                                && self
                                    .zone_toggle
                                    .get(&(zone_idx, map_idx))
                                    .copied()
                                    .unwrap_or(false)
                            {
                                if let Some(flag) = parse_button(target.code) {
                                    out_buttons.insert(flag);
                                }
                            }
                        }
                        // Zone chord: all targets are held while the zone is active.
                        Some(ZoneAction::Chord(payload)) => {
                            for part in payload.split('+') {
                                if let Some(t) = parse_zone_target(part) {
                                    apply_zone_hold_target(
                                        t.kind,
                                        t.code,
                                        active,
                                        entered,
                                        exited,
                                        owner,
                                        &mut out_buttons,
                                        &mut self.key_owners,
                                        &mut self.mouse_owners,
                                        &mut key_events,
                                        &mut mouse_events,
                                    );
                                }
                            }
                        }
                        // Zone macro: starts on zone entry (like a button).
                        Some(ZoneAction::Combo(name)) => {
                            if entered {
                                if let Some(idx) =
                                    self.profile.combos.iter().position(|c| c.name == name)
                                {
                                    let combo = self.profile.combos[idx].clone();
                                    let slot = &mut self.combo_players[idx];
                                    if slot.is_none() {
                                        *slot = Some(ComboPlayer::new(combo));
                                    }
                                    if let Some(player) = slot.as_mut() {
                                        if !player.is_running() {
                                            player.start(now_ms);
                                        }
                                    }
                                }
                            }
                        }
                        // Zone rumble (owner request 2026-12-21): the pattern
                        // plays on zone entry and stops on zone exit (a finite
                        // pattern may end earlier). The shared player drain runs
                        // EARLIER in the frame than the zone loop, so the first
                        // step events are drained here immediately; later frames
                        // are drained by process_rumble_bindings. The "zone:" key
                        // namespace keeps zone players alive across layer changes
                        // (zones are profile-level, not layer-level).
                        Some(ZoneAction::Rumble(name)) => {
                            let key = format!("zone:{zone_idx}:{map_idx}");
                            if entered {
                                if let Some(pattern) =
                                    self.profile.rumble_patterns.iter().find(|p| p.name == name)
                                {
                                    let mut player = ComboPlayer::new(pattern.to_combo());
                                    player.start(now_ms);
                                    for ev in player.update(now_ms) {
                                        if let ComboEvent::Rumble {
                                            left,
                                            right,
                                            left_trigger,
                                            right_trigger,
                                            duration_ms,
                                        } = ev
                                        {
                                            rumble_events.push(RumbleEvent {
                                                left,
                                                right,
                                                left_trigger,
                                                right_trigger,
                                                duration_ms,
                                            });
                                        }
                                    }
                                    self.rumble_players.insert(key, player);
                                }
                            } else if exited {
                                if let Some(player) = self.rumble_players.get_mut(&key) {
                                    if player.is_running() {
                                        player.stop();
                                        rumble_events.push(RumbleEvent::STOP);
                                    }
                                }
                            }
                        }
                        // Zone Shift was accounted for at frame start (active layer).
                        Some(ZoneAction::Shift(_)) => {}
                        // Zone Radial: open in the zone, sector — right stick,
                        // the sector's action fires as a pulse on zone exit.
                        Some(ZoneAction::Radial(menu)) => {
                            let source = RadialSource::Zone(zone_idx, map_idx);
                            if entered
                                && self
                                    .profile
                                    .radial_menus
                                    .iter()
                                    .any(|m| m.name.as_str() == menu)
                            {
                                self.radial = Some(RadialOpen {
                                    menu: menu.to_string(),
                                    source,
                                    selected: None,
                                });
                            }
                            if active {
                                if let Some(open) = self.radial.as_mut() {
                                    if open.source == source {
                                        let count = self
                                            .profile
                                            .radial_menus
                                            .iter()
                                            .find(|m| m.name.as_str() == menu)
                                            .map(|m| m.sectors.len())
                                            .unwrap_or(0);
                                        open.selected = sector_from_stick(
                                            input.rx as f32 / 32768.0,
                                            input.ry as f32 / 32768.0,
                                            count,
                                        );
                                    }
                                }
                            } else if exited
                                && self.radial.as_ref().map(|o| o.source) == Some(source)
                            {
                                zone_radial_fire = true;
                            }
                        }
                        Some(ZoneAction::GyroToggle) if entered => {
                            self.gyro_master_on =
                                Some(!self.gyro_master_on.unwrap_or(self.profile.gyro.enabled));
                        }
                        Some(ZoneAction::GyroOn) if entered => {
                            self.gyro_master_on = Some(true);
                        }
                        Some(ZoneAction::GyroOff) if entered => {
                            self.gyro_master_on = Some(false);
                        }
                        // Gyro actions do nothing outside the entry edge.
                        Some(_) => {}
                        None => {}
                    }
                    if !active {
                        self.zone_suppressed.remove(&(zone_idx, map_idx));
                    }
                }
                zone_idx += 1;
            }
        }
        // Zone Radial fires on zone exit (the zone loop is earlier in the
        // frame than button pulse handling) — apply the pulse here.
        if zone_radial_fire {
            self.fire_radial(now_ms);
            self.apply_radial_pulse(now_ms, &mut out_buttons, &mut key_events, &mut mouse_events);
        }

        // Gyro (p4-5): activation modes — always / while held /
        // toggle on press (Toggle on the activation button's edge).
        // Without a button — always. Settings are taken by reference, no clone.
        self.prev_now_ms = Some(now_ms);
        let gyro_settings = &self.profile.gyro;
        let gyro_active = match &gyro_settings.activation_button {
            None => true,
            Some(name) => {
                let held = parse_button(name)
                    .map(|flag| input.buttons.contains(flag))
                    .unwrap_or(false);
                match gyro_settings.activation_mode {
                    GyroActivationMode::Always => true,
                    GyroActivationMode::Toggle => {
                        if held && !self.prev_gyro_activation_held {
                            self.gyro_toggle_on = !self.gyro_toggle_on;
                        }
                        self.prev_gyro_activation_held = held;
                        self.gyro_toggle_on
                    }
                    GyroActivationMode::Hold => {
                        self.prev_gyro_activation_held = held;
                        held != gyro_settings.activation_invert
                    }
                }
            }
        };
        let gyro_active = gyro_active && self.gyro_master_on != Some(false);
        // The master switch from a mapping (GyroToggle/GyroOn/GyroOff)
        // overrides the profile's gyro.enabled: GyroOn with enabled=false
        // must turn on gyro-aim too, not just passthrough pad.gyro.
        // The resolved enabled is passed to the processor as a parameter — no
        // settings clone per frame (audit 2026-12-13, P2-2).
        let gyro_enabled = self.gyro_master_on.unwrap_or(gyro_settings.enabled);
        let gyro_out = self.gyro_processor.process(
            gyro_settings,
            pad.gyro,
            dt_ms,
            now_ms,
            gyro_active && gyro_enabled,
        );
        let mut mouse_move = (gyro_out.mouse_dx, gyro_out.mouse_dy);
        if let Some((sx, sy)) = gyro_out.stick {
            // Gyro→stick (and flick) target side (user request 2026-12-20):
            // historically always the right stick, replaced outright. The
            // side is now selectable; merge=add sums onto the physical
            // stick with a circular clamp so the direction is preserved.
            let slot = match gyro_settings.stick_side {
                StickSide::Left => (&mut pad.lx, &mut pad.ly),
                StickSide::Right => (&mut pad.rx, &mut pad.ry),
            };
            if gyro_settings.stick_merge == GyroStickMerge::Add {
                let nx = *slot.0 as i32 + sx as i32;
                let ny = *slot.1 as i32 + sy as i32;
                let mag = ((nx as f32 * nx as f32) + (ny as f32 * ny as f32)).sqrt();
                let scale = if mag > 32767.0 { 32767.0 / mag } else { 1.0 };
                *slot.0 = (nx as f32 * scale).round() as i16;
                *slot.1 = (ny as f32 * scale).round() as i16;
            } else {
                *slot.0 = sx;
                *slot.1 = sy;
            }
        }
        // Stick→mouse (p4-6): cursor speed from the processed sticks,
        // summed with the gyro movement.
        let stick_mouse_settings = self.profile.stick_to_mouse;
        let (sdx, sdy) = self.stick_mouse_processor.process(
            &stick_mouse_settings,
            pad.lx,
            pad.ly,
            pad.rx,
            pad.ry,
            dt_ms,
        );
        mouse_move.0 = mouse_move.0.saturating_add(sdx);
        mouse_move.1 = mouse_move.1.saturating_add(sdy);
        // Mouse→stick (p4-6): accumulated physical mouse deltas
        // move the virtual target stick on top of the other sources.
        let (mdx, mdy) = std::mem::take(&mut self.pending_mouse_delta);
        let mouse_stick_settings = self.profile.mouse_to_stick;
        if mouse_stick_settings.enabled {
            let (mx, my) =
                self.mouse_stick_processor
                    .process(&mouse_stick_settings, mdx, mdy, dt_ms);
            match mouse_stick_settings.target {
                StickSide::Left => {
                    pad.lx = mx;
                    pad.ly = my;
                }
                StickSide::Right => {
                    pad.rx = mx;
                    pad.ry = my;
                }
            }
        }
        if gyro_settings.virtual_gyro.enabled {
            pad.gyro = virtual_gyro(&gyro_settings.virtual_gyro, pad.lx, pad.ly, pad.rx, pad.ry);
        }
        if gyro_settings.invert_z {
            pad.gyro[2] = -pad.gyro[2];
        }
        if self.gyro_master_on == Some(false) {
            pad.gyro = [0.0; 3];
        }

        // Combo macro analog overrides on top of the input.
        if let Some((_, x, y)) = self.combo_stick[0] {
            pad.lx = x;
            pad.ly = y;
        }
        if let Some((_, x, y)) = self.combo_stick[1] {
            pad.rx = x;
            pad.ry = y;
        }
        if let Some((_, v)) = self.combo_trigger[0] {
            pad.lt = v;
        }
        if let Some((_, v)) = self.combo_trigger[1] {
            pad.rt = v;
        }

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
        EngineOutput {
            pad,
            key_events,
            mouse_events,
            rumble_events,
            mouse_move,
            active_layer: self.active_layer_name.clone(),
            slot_request,
            shortcut_action,
            radial_menu,
            gyro_on: self.gyro_master_on.unwrap_or(self.profile.gyro.enabled),
        }
    }

    /// Rumble bindings on top of mappings (`Layer.rumble`): an isolated
    /// subsystem that does not touch `Action::Combo`. The pattern is lowered
    /// to a combo and played by `ComboPlayer`; Rumble events go into `rumble_events`
    /// (the same stream to the daemon's mixer as combos). WhileHeld — start on
    /// press, stop on release; Toggle — start/stop on press. Stop emits
    /// a zero pulse so the mixer's combo slot dies immediately.
    /// Called after the active layer borrow block.
    fn process_rumble_bindings(
        &mut self,
        buttons: Buttons,
        now_ms: u64,
        active_layer_idx: usize,
        layer_changed: bool,
        rumble_events: &mut Vec<RumbleEvent>,
    ) {
        if !self.has_rumble_bindings {
            return;
        }
        // Layer change: extinguish the old layer's BUTTON bindings (the source
        // may not be bound in the new one); the edge will be recomputed with
        // was=false. Zone players ("zone:" keys) survive: zones are
        // profile-level and stay active across layer switches.
        if layer_changed {
            let had_button_players = self.rumble_players.keys().any(|k| !k.starts_with("zone:"));
            self.rumble_players.retain(|k, _| k.starts_with("zone:"));
            if had_button_players {
                rumble_events.push(RumbleEvent::STOP);
            }
        }
        let prev = self.prev_buttons;
        let mut stopped = false;
        {
            let layer = &self.profile.layers[active_layer_idx];
            let patterns = &self.profile.rumble_patterns;
            for (name, binding) in &layer.rumble {
                let Some(flag) = parse_button(name) else {
                    continue;
                };
                let pressed = buttons.contains(flag);
                let was = !layer_changed && prev.contains(flag);
                let press_edge = pressed && !was;
                let release_edge = was && !pressed;
                if !press_edge && !release_edge {
                    continue;
                }
                let Some(pattern) = patterns.iter().find(|p| p.name == binding.pattern) else {
                    continue;
                };
                let canon = canonical_button_name(flag).unwrap_or(name.as_str());
                match binding.mode {
                    RumbleMode::WhileHeld => {
                        if press_edge {
                            let mut player = ComboPlayer::new(pattern.to_combo());
                            player.start(now_ms);
                            self.rumble_players.insert(canon.to_string(), player);
                        } else if release_edge {
                            if let Some(player) = self.rumble_players.get_mut(canon) {
                                if player.is_running() {
                                    player.stop();
                                    stopped = true;
                                }
                            }
                        }
                    }
                    RumbleMode::Toggle => {
                        if press_edge {
                            let running = self
                                .rumble_players
                                .get(canon)
                                .map(|p| p.is_running())
                                .unwrap_or(false);
                            if running {
                                if let Some(player) = self.rumble_players.get_mut(canon) {
                                    player.stop();
                                }
                                stopped = true;
                            } else {
                                let mut player = ComboPlayer::new(pattern.to_combo());
                                player.start(now_ms);
                                self.rumble_players.insert(canon.to_string(), player);
                            }
                        }
                    }
                }
            }
        }
        if stopped {
            // The zero pulse kills the combo slot; active players below
            // will overwrite it with their events in the same frame (the daemon
            // applies rumble_events in order, last one wins).
            rumble_events.push(RumbleEvent::STOP);
        }
        let mut finished: Vec<String> = Vec::new();
        for (key, player) in &mut self.rumble_players {
            if !player.is_running() {
                // Stopped players (button release/toggle, zone exit) are
                // removed here; a re-trigger inserts a fresh player.
                finished.push(key.clone());
                continue;
            }
            for ev in player.update(now_ms) {
                if let ComboEvent::Rumble {
                    left,
                    right,
                    left_trigger,
                    right_trigger,
                    duration_ms,
                } = ev
                {
                    rumble_events.push(RumbleEvent {
                        left,
                        right,
                        left_trigger,
                        right_trigger,
                        duration_ms,
                    });
                }
            }
            if !player.is_running() {
                finished.push(key.clone());
            }
        }
        for key in finished {
            self.rumble_players.remove(&key);
        }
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
mod tests {
    use super::*;
    use crate::profile::Layer;
    use std::collections::BTreeMap;

    fn profile_with(map: BTreeMap<String, Action>) -> Profile {
        Profile {
            name: "test".into(),
            device: "vader4pro".into(),
            output_device: "xinput".into(),
            layers: vec![Layer {
                name: "base".into(),
                map,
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

    fn state(buttons: Buttons) -> DeviceState {
        DeviceState {
            buttons,
            ..DeviceState::default()
        }
    }

    #[test]
    fn swap_a_b() {
        let mut map = BTreeMap::new();
        map.insert("A".into(), Action::Button { code: "B".into() });
        map.insert("B".into(), Action::Button { code: "A".into() });
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::A), 0);
        assert!(out.pad.buttons.contains(Buttons::B));
        assert!(!out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::B), 10);
        assert!(out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn outer_deadzone_full_scale_early() {
        // User request 2026-12-19: the outer deadzone reaches full travel
        // before the physical end of the stick/trigger.
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.deadzone = 0.1;
        p.analog.left_stick.outer_deadzone = 0.5;
        p.analog.right_trigger.deadzone = 0.1;
        p.analog.right_trigger.outer_deadzone = 0.5;
        let mut e = Engine::new(p);
        let input = DeviceState {
            lx: (0.5 * 32768.0) as i16,
            rt: 128, // ~0.502 >= outer 0.5
            ..DeviceState::default()
        };
        let out = e.process(&input, 0);
        assert_eq!(out.pad.lx, 32767);
        assert_eq!(out.pad.rt, 255);
        // Between inner and outer — proportional; inside inner — zero.
        let input = DeviceState {
            lx: (0.3 * 32768.0) as i16,
            rt: 20, // ~0.078 <= inner 0.1
            ..DeviceState::default()
        };
        let out = e.process(&input, 10);
        assert!(out.pad.lx > 0 && out.pad.lx < 32767, "{}", out.pad.lx);
        assert_eq!(out.pad.rt, 0);
    }

    #[test]
    fn stick_filtering_smooths_and_jitter_boosts() {
        // User request 2026-12-19: per-stick jitter↔smooth filtering.
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.deadzone = 0.0;
        p.analog.left_stick.filtering = 1.0; // smooth
        p.analog.right_stick.deadzone = 0.0;
        p.analog.right_stick.filtering = -1.0; // jitter (velocity emphasis)
        let mut e = Engine::new(p);
        let out = e.process(&DeviceState::default(), 0); // prime at zero
        assert_eq!(out.pad.lx, 0);
        assert_eq!(out.pad.rx, 0);
        let step = DeviceState {
            lx: 16384, // 0.5
            rx: 8192,  // 0.25
            ..DeviceState::default()
        };
        let out = e.process(&step, 10);
        // Smooth: a partial deflection on the first step frame (lag).
        assert!(out.pad.lx > 0 && out.pad.lx < 16384, "{}", out.pad.lx);
        // Jitter: the change is boosted beyond the raw value (k=1 -> ~2x).
        assert!(out.pad.rx > 8192, "{}", out.pad.rx);
        // With filtering off the signal passes through exactly.
        let mut p2 = profile_with(BTreeMap::new());
        p2.analog.left_stick.deadzone = 0.0;
        let mut e2 = Engine::new(p2);
        let out = e2.process(&step, 0);
        assert_eq!(out.pad.lx, 16384);
    }

    #[test]
    fn mute_m1() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Button {
                code: "none".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1), 0);
        assert!(!out.pad.buttons.contains(Buttons::M1));
    }

    #[test]
    fn key_press_release_edges() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_LEFTSHIFT".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::M1), 10);
        assert!(out.key_events.is_empty());
        let out = e.process(&state(Buttons::empty()), 20);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn turbo_toggles_at_rate() {
        let mut map = BTreeMap::new();
        map.insert(
            "M2".into(),
            Action::Turbo {
                code: "BTN_SOUTH".into(),
                rate_hz: 10,
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M2), 0);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::M2), 60);
        assert!(!out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::M2), 120);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 130);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn toggle_latches() {
        let mut map = BTreeMap::new();
        map.insert(
            "M2".into(),
            Action::Toggle {
                code: "BTN_SOUTH".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M2), 0);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 10);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::M2), 20);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn mouse_button_mapping() {
        let mut map = BTreeMap::new();
        map.insert(
            "M3".into(),
            Action::MouseButton {
                button: "BTN_LEFT".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M3), 0);
        assert_eq!(out.mouse_events.len(), 1);
        assert!(out.mouse_events[0].pressed);
    }

    #[test]
    fn chord_presses_all_targets_together() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Chord {
                targets: vec![
                    "key:KEY_LEFTCTRL".into(),
                    "key:KEY_C".into(),
                    "button:A".into(),
                    "mouse:BTN_LEFT".into(),
                ],
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1), 0);
        // Two keys and a mouse button are pressed simultaneously, the pad button is in the output.
        assert_eq!(out.key_events.len(), 2);
        assert!(out.key_events.iter().all(|k| k.pressed));
        assert_eq!(out.mouse_events.len(), 1);
        assert!(out.mouse_events[0].pressed);
        assert!(out.pad.buttons.contains(Buttons::A));
        // Holding — no repeated events.
        let out = e.process(&state(Buttons::M1), 10);
        assert!(out.key_events.is_empty());
        assert!(out.mouse_events.is_empty());
        assert!(out.pad.buttons.contains(Buttons::A));
        // Release — all targets released.
        let out = e.process(&state(Buttons::empty()), 20);
        assert_eq!(out.key_events.len(), 2);
        assert!(out.key_events.iter().all(|k| !k.pressed));
        assert_eq!(out.mouse_events.len(), 1);
        assert!(!out.mouse_events[0].pressed);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn chord_released_on_profile_change() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Chord {
                targets: vec!["key:KEY_A".into(), "key:KEY_B".into()],
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 2);
        // A profile change releases the held chord targets (no sticking).
        let batch = e.set_profile(profile_with(BTreeMap::new()));
        assert_eq!(batch.key_events.len(), 2);
        assert!(batch.key_events.iter().all(|k| !k.pressed));
    }

    #[test]
    fn combo_analog_steps_override_pad_then_release() {
        use crate::combos::{Combo, ComboStep, Side};
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Combo {
                name: "move".into(),
            },
        );
        let mut p = profile_with(map);
        p.combos.push(Combo {
            name: "move".into(),
            steps: vec![
                ComboStep::Stick {
                    side: Side::Left,
                    x: 20000,
                    y: -10000,
                },
                ComboStep::Trigger {
                    side: Side::Right,
                    value: 200,
                },
                ComboStep::Pause { ms: 100 },
            ],
            repeat: 1,
        });
        let mut e = Engine::new(p);
        // The macro started: analog is overridden on top of the input.
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.pad.lx, 20000);
        assert_eq!(out.pad.ly, -10000);
        assert_eq!(out.pad.rt, 200);
        // During the pause the position is held even if the input is zero.
        let out = e.process(&state(Buttons::empty()), 50);
        assert_eq!(out.pad.lx, 20000);
        assert_eq!(out.pad.rt, 200);
        // The macro finished — the override is removed, input passes through again.
        let out = e.process(&state(Buttons::empty()), 100);
        assert_eq!(out.pad.lx, 0);
        assert_eq!(out.pad.rt, 0);
    }

    fn profile_with_activator(
        map: BTreeMap<String, Action>,
        source: &str,
        cfg: crate::activators::ActivatorConfig,
    ) -> Profile {
        let mut p = profile_with(map);
        p.layers[0].activators.insert(source.into(), cfg);
        p
    }

    #[test]
    fn double_activator_emits_key_pulse() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        let p = profile_with_activator(
            map,
            "M1",
            crate::activators::ActivatorConfig {
                kind: crate::activators::ActivatorKind::Double,
                window_ms: 300,
                long_ms: 500,
            },
        );
        let mut e = Engine::new(p);
        assert!(e.process(&state(Buttons::M1), 0).key_events.is_empty());
        assert!(e
            .process(&state(Buttons::empty()), 10)
            .key_events
            .is_empty());
        let out = e.process(&state(Buttons::M1), 100);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        assert!(e.process(&state(Buttons::M1), 120).key_events.is_empty());
        let out = e.process(&state(Buttons::empty()), 160);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn single_activator_waits_for_window() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_A".into(),
            },
        );
        let p = profile_with_activator(
            map,
            "M1",
            crate::activators::ActivatorConfig {
                kind: crate::activators::ActivatorKind::Single,
                window_ms: 300,
                long_ms: 500,
            },
        );
        let mut e = Engine::new(p);
        assert!(e.process(&state(Buttons::M1), 0).key_events.is_empty());
        assert!(e
            .process(&state(Buttons::empty()), 50)
            .key_events
            .is_empty());
        assert!(e
            .process(&state(Buttons::empty()), 349)
            .key_events
            .is_empty());
        let out = e.process(&state(Buttons::empty()), 350);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::empty()), 410);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn long_activator_emits_button_pulse() {
        let mut map = BTreeMap::new();
        map.insert(
            "M2".into(),
            Action::Button {
                code: "BTN_SOUTH".into(),
            },
        );
        let p = profile_with_activator(
            map,
            "M2",
            crate::activators::ActivatorConfig {
                kind: crate::activators::ActivatorKind::Long,
                window_ms: 300,
                long_ms: 500,
            },
        );
        let mut e = Engine::new(p);
        assert!(!e
            .process(&state(Buttons::M2), 0)
            .pad
            .buttons
            .contains(Buttons::A));
        assert!(!e
            .process(&state(Buttons::M2), 499)
            .pad
            .buttons
            .contains(Buttons::A));
        assert!(e
            .process(&state(Buttons::M2), 500)
            .pad
            .buttons
            .contains(Buttons::A));
        assert!(!e
            .process(&state(Buttons::M2), 560)
            .pad
            .buttons
            .contains(Buttons::A));
    }

    fn two_layer_profile() -> Profile {
        let mut base_map = BTreeMap::new();
        base_map.insert(
            "M1".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        let mut aim_map = BTreeMap::new();
        aim_map.insert(
            "A".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        Profile {
            name: "test".into(),
            device: "vader4pro".into(),
            output_device: "xinput".into(),
            layers: vec![
                Layer {
                    name: "base".into(),
                    map: base_map,
                    activators: Default::default(),
                    activator_bindings: Vec::new(),
                    rumble: Default::default(),
                },
                Layer {
                    name: "aim".into(),
                    map: aim_map,
                    activators: Default::default(),
                    activator_bindings: Vec::new(),
                    rumble: Default::default(),
                },
            ],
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

    #[test]
    fn shift_layer_activates_while_held() {
        let p = two_layer_profile();
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::M1 | Buttons::A), 0);
        assert_eq!(&*out.active_layer, "aim");
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        let out = e.process(&state(Buttons::A), 10);
        assert_eq!(&*out.active_layer, "base");
        // Returning to base must release the key held in the aim layer:
        // in base button A is not mapped, the edge release would never reach it.
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn layer_change_releases_held_key_of_unmapped_source() {
        // Audit bug P1: M1->KEY_R in base; C->Shift aim (without M1).
        // Hold M1, then C — KEY_R must be released on entering aim.
        let mut base_map = BTreeMap::new();
        base_map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        base_map.insert(
            "C".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        let p = Profile {
            layers: vec![
                Layer {
                    name: "base".into(),
                    map: base_map,
                    activators: Default::default(),
                    activator_bindings: Vec::new(),
                    rumble: Default::default(),
                },
                Layer {
                    name: "aim".into(),
                    map: Default::default(),
                    activators: Default::default(),
                    activator_bindings: Vec::new(),
                    rumble: Default::default(),
                },
            ],
            ..profile_with(BTreeMap::new())
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::M1 | Buttons::C), 10);
        assert_eq!(&*out.active_layer, "aim");
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        assert!(!out.key_events[0].pressed);
        // Releasing M1 in the aim layer creates no phantom events.
        let out = e.process(&state(Buttons::C), 20);
        assert!(out.key_events.is_empty());
        // Returning to base with M1 released — also no events.
        let out = e.process(&state(Buttons::empty()), 30);
        assert!(out.key_events.is_empty());
    }

    #[test]
    fn profile_swap_drains_held_keys_and_mouse() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        map.insert(
            "M3".into(),
            Action::MouseButton {
                button: "BTN_LEFT".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        e.process(&state(Buttons::M1 | Buttons::M3), 0);
        let batch = e.set_profile(profile_with(BTreeMap::new()));
        assert_eq!(batch.key_events.len(), 1);
        assert_eq!(batch.key_events[0].code, "KEY_R");
        assert!(!batch.key_events[0].pressed);
        assert_eq!(batch.mouse_events.len(), 1);
        assert_eq!(batch.mouse_events[0].button, "BTN_LEFT");
        assert!(!batch.mouse_events[0].pressed);
        // After the swap there is no state: frames are empty.
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(out.key_events.is_empty());
        assert!(out.mouse_events.is_empty());
    }

    #[test]
    fn release_held_drains_without_profile_reset() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        e.process(&state(Buttons::M1), 0);
        let batch = e.release_held();
        assert_eq!(batch.key_events.len(), 1);
        assert_eq!(batch.key_events[0].code, "KEY_R");
        assert!(!batch.key_events[0].pressed);
        assert!(batch.mouse_events.is_empty());
        // The profile is not reset: physically releasing M1 produces no phantom
        // events, and a new press presses KEY_R again.
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(out.key_events.is_empty());
        let out = e.process(&state(Buttons::M1), 32);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        assert!(out.key_events[0].pressed);
    }

    #[test]
    fn shared_key_held_by_zone_and_layer_releases_once() {
        // KEY_W is held by both the left stick zone and the M1 remap: releasing
        // one owner does not kill the code while the second holds it.
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_W".into(),
            },
        );
        let mut p = profile_with(map);
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "walk".into(),
            min: 0.2,
            max: 0.7,
            mappings: vec!["key:KEY_W".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::M1);
        s.lx = 20000;
        let out = e.process(&s, 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Released M1 — the zone still holds KEY_W.
        let mut s = state(Buttons::empty());
        s.lx = 20000;
        let out = e.process(&s, 16);
        assert!(out.key_events.is_empty());
        // Left the zone — now KEY_W is released.
        let out = e.process(&state(Buttons::empty()), 32);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_W");
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn combo_finish_releases_unreleased_key() {
        let mut map = BTreeMap::new();
        map.insert("M1".into(), Action::Combo { name: "c".into() });
        let combo = crate::combos::Combo {
            name: "c".into(),
            steps: vec![crate::combos::ComboStep::PressKey {
                code: "KEY_R".into(),
            }],
            repeat: 1,
        };
        let mut p = profile_with(map);
        p.combos.push(combo);
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        // A combo of a single PressKey finishes in the same frame and must
        // release the key (press+release), not leave it stuck.
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 2);
        assert!(out.key_events[0].pressed);
        assert_eq!(out.key_events[1].code, "KEY_R");
        assert!(!out.key_events[1].pressed);
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(out.key_events.is_empty());
    }

    /// Profile with a rumble pattern and a binding on RB (on top of an empty map).
    fn rumble_profile(mode: crate::rumble::RumbleMode, looped: bool) -> Profile {
        let mut p = profile_with(BTreeMap::new());
        p.rumble_patterns.push(crate::rumble::RumblePattern {
            name: "p".into(),
            steps: vec![
                crate::rumble::RumbleStep::Rumble {
                    left: 200,
                    right: 200,
                    left_trigger: 0,
                    right_trigger: 0,
                    duration_ms: 60,
                },
                crate::rumble::RumbleStep::Pause { ms: 40 },
            ],
            looped,
            description: None,
        });
        p.layers[0].rumble.insert(
            "RB".into(),
            crate::rumble::RumbleBinding {
                pattern: "p".into(),
                mode,
            },
        );
        p
    }

    fn rumble_pulses(out: &EngineOutput) -> usize {
        out.rumble_events.iter().filter(|e| e.left == 200).count()
    }

    #[test]
    fn rumble_while_held_starts_on_press_stops_on_release() {
        let mut e = Engine::new(rumble_profile(crate::rumble::RumbleMode::WhileHeld, true));
        // Press — a rumble pulse.
        let out = e.process(&state(Buttons::RB), 0);
        assert_eq!(rumble_pulses(&out), 1);
        // Holding — the player is active, no new pulses this frame.
        let out = e.process(&state(Buttons::RB), 16);
        assert_eq!(rumble_pulses(&out), 0);
        // Release — immediate stop (zero pulse).
        let out = e.process(&state(Buttons::empty()), 100);
        assert!(
            out.rumble_events.contains(&RumbleEvent::STOP),
            "стоп по отпусканию: {:?}",
            out.rumble_events
        );
        // After the stop there is no rumble.
        let out = e.process(&state(Buttons::empty()), 116);
        assert!(out.rumble_events.is_empty());
    }

    #[test]
    fn rumble_toggle_starts_on_press_stops_on_second_press() {
        let mut e = Engine::new(rumble_profile(crate::rumble::RumbleMode::Toggle, true));
        let out = e.process(&state(Buttons::RB), 0);
        assert_eq!(rumble_pulses(&out), 1);
        // Release does NOT stop the toggle.
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(!out.rumble_events.contains(&RumbleEvent::STOP));
        // A second press — stop.
        let out = e.process(&state(Buttons::RB), 200);
        assert!(out.rumble_events.contains(&RumbleEvent::STOP));
    }

    #[test]
    fn rumble_looped_repeats_while_held() {
        let mut e = Engine::new(rumble_profile(crate::rumble::RumbleMode::WhileHeld, true));
        let mut pulses = 0;
        // Pattern period 100 ms (60 rumble + 40 pause); hold RB for ~256 ms.
        for t in (0..=256).step_by(16) {
            pulses += rumble_pulses(&e.process(&state(Buttons::RB), t));
        }
        assert!(pulses >= 3, "цикл должен повторяться: {pulses} импульсов");
    }

    #[test]
    fn rumble_non_looped_plays_once() {
        let mut p = rumble_profile(crate::rumble::RumbleMode::WhileHeld, false);
        // A single pulse without a pause: the player finishes after the duration.
        p.rumble_patterns[0].steps = vec![crate::rumble::RumbleStep::Rumble {
            left: 200,
            right: 200,
            left_trigger: 0,
            right_trigger: 0,
            duration_ms: 60,
        }];
        let mut e = Engine::new(p);
        let mut pulses = 0;
        for t in (0..=200).step_by(16) {
            pulses += rumble_pulses(&e.process(&state(Buttons::RB), t));
        }
        assert_eq!(pulses, 1, "не-looped паттерн играет один раз");
    }

    #[test]
    fn rumble_overlay_independent_of_action() {
        // RB → LMB (regular mapping) + rumble on top: both effects.
        let mut p = rumble_profile(crate::rumble::RumbleMode::WhileHeld, true);
        p.layers[0].map.insert(
            "RB".into(),
            Action::MouseButton {
                button: "BTN_LEFT".into(),
            },
        );
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::RB), 0);
        assert!(
            out.mouse_events
                .iter()
                .any(|m| m.button == "BTN_LEFT" && m.pressed),
            "ЛКМ нажат"
        );
        assert_eq!(rumble_pulses(&out), 1, "вибрация поверх маппинга");
    }

    #[test]
    fn rumble_set_profile_clears_players() {
        let mut e = Engine::new(rumble_profile(crate::rumble::RumbleMode::Toggle, true));
        let out = e.process(&state(Buttons::RB), 0);
        assert_eq!(rumble_pulses(&out), 1);
        // Swapping to an empty profile — bindings are extinguished, no rumble.
        let _ = e.set_profile(profile_with(BTreeMap::new()));
        let out = e.process(&state(Buttons::empty()), 100);
        assert!(out.rumble_events.is_empty());
    }

    #[test]
    fn shortcut_requests_slot() {
        let mut p = profile_with(BTreeMap::new());
        p.shortcuts.push(crate::layers::Shortcut {
            buttons: vec!["LB".into(), "RB".into()],
            action: "slot:2".into(),
        });
        let mut e = Engine::new(p);
        assert_eq!(e.process(&state(Buttons::LB), 0).slot_request, None);
        let out = e.process(&state(Buttons::LB | Buttons::RB), 10);
        assert_eq!(out.slot_request, Some(2));
        assert_eq!(
            e.process(&state(Buttons::LB | Buttons::RB), 20)
                .slot_request,
            None
        );
    }

    #[test]
    fn slot_hotkey_requests_slot() {
        let mut p = profile_with(BTreeMap::new());
        p.slot_hotkeys.push(crate::layers::SlotHotkey {
            slot: 3,
            buttons: vec!["START".into(), "BACK".into()],
        });
        let mut e = Engine::new(p);
        assert_eq!(e.process(&state(Buttons::START), 0).slot_request, None);
        let out = e.process(&state(Buttons::START | Buttons::BACK), 10);
        assert_eq!(out.slot_request, Some(3));
    }

    fn profile_with_combo(map: BTreeMap<String, Action>, combo: crate::combos::Combo) -> Profile {
        let mut p = profile_with(map);
        p.combos.push(combo);
        p
    }

    #[test]
    fn combo_plays_key_sequence_with_pause() {
        let mut map = BTreeMap::new();
        map.insert("M1".into(), Action::Combo { name: "ult".into() });
        let combo = crate::combos::Combo {
            name: "ult".into(),
            steps: vec![
                crate::combos::ComboStep::PressKey {
                    code: "KEY_R".into(),
                },
                crate::combos::ComboStep::Pause { ms: 100 },
                crate::combos::ComboStep::ReleaseKey {
                    code: "KEY_R".into(),
                },
            ],
            repeat: 1,
        };
        let p = profile_with_combo(map, combo);
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        assert!(e
            .process(&state(Buttons::empty()), 50)
            .key_events
            .is_empty());
        let out = e.process(&state(Buttons::empty()), 100);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn combo_rumble_event_reaches_output() {
        let mut map = BTreeMap::new();
        map.insert("M2".into(), Action::Combo { name: "hit".into() });
        let combo = crate::combos::Combo {
            name: "hit".into(),
            steps: vec![
                crate::combos::ComboStep::Rumble {
                    left: 200,
                    right: 100,
                    left_trigger: 0,
                    right_trigger: 0,
                    duration_ms: 50,
                },
                crate::combos::ComboStep::PressButton { code: "A".into() },
            ],
            repeat: 1,
        };
        let mut e = Engine::new(profile_with_combo(map, combo));
        let out = e.process(&state(Buttons::M2), 0);
        assert_eq!(out.rumble_events.len(), 1);
        assert_eq!(out.rumble_events[0].left, 200);
        assert!(!out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 50);
        assert!(out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn stick_zone_presses_and_releases_key() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "walk".into(),
            min: 0.2,
            max: 0.7,
            mappings: vec!["key:KEY_W".into(), "button:A".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lx = 20000;
        let out = e.process(&s, 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        assert!(out.pad.buttons.contains(Buttons::A));
        assert!(e.process(&s, 16).key_events.is_empty());
        s.lx = 30000;
        let out = e.process(&s, 32);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    /// Audit 2026-12-13 (P2-1): jitter at the zone boundary within the
    /// hysteresis produces no press/release; going beyond the widened boundary
    /// releases, re-entry uses the regular boundaries.
    #[test]
    fn zone_hysteresis_holds_at_boundary_jitter() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "walk".into(),
            min: 0.5,
            max: 0.8,
            mappings: vec!["key:KEY_W".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        // Entry: ~0.6.
        s.lx = 19661;
        let out = e.process(&s, 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Jitter below min but within the hysteresis (~0.49 >= 0.48):
        // the zone is held, no events.
        s.lx = 16056;
        assert!(e.process(&s, 16).key_events.is_empty());
        s.lx = 19661;
        assert!(e.process(&s, 32).key_events.is_empty());
        // Exit beyond the widened boundary (~0.47 < 0.48) — release.
        s.lx = 15401;
        let out = e.process(&s, 48);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
        // ~0.49 is still outside the zone: entry uses the regular boundaries (>= 0.5).
        s.lx = 16056;
        assert!(e.process(&s, 64).key_events.is_empty());
        // Re-entry.
        s.lx = 19661;
        let out = e.process(&s, 80);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Upper boundary: ~0.81 (< 0.8 + 0.02) holds the active zone.
        s.lx = 26542;
        assert!(e.process(&s, 96).key_events.is_empty());
        // ~0.83 — exit beyond the widened upper boundary.
        s.lx = 27197;
        let out = e.process(&s, 112);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    /// Audit 2026-12-13 (P2-3): a trigger zone's direction is rejected
    /// by validation rather than silently ignored by the engine.
    #[test]
    fn trigger_zone_direction_rejected_by_validation() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "aim".into(),
            min: 0.2,
            max: 0.8,
            mappings: vec!["key:KEY_W".into()],
            direction: crate::analog::ZoneDirection::Up,
        }];
        assert!(p.validate().is_err());
        p.analog.left_trigger.zones[0].direction = crate::analog::ZoneDirection::Any;
        assert!(p.validate().is_ok());
    }

    /// Audit 2026-12-13 (P3-1): release_held (mute) resets the button Toggle
    /// latches: after unmute a held button does not hold a code
    /// that was released, and a new press turns the latch on again.
    #[test]
    fn toggle_latch_cleared_by_release_held() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Toggle {
                code: "KEY_R".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Mute: KEY_R released, the latch forgotten.
        let batch = e.release_held();
        assert_eq!(batch.key_events.len(), 1);
        assert!(!batch.key_events[0].pressed);
        // M1 is still held — the code is NOT pressed (no new edge).
        assert!(e.process(&state(Buttons::M1), 16).key_events.is_empty());
        assert!(e
            .process(&state(Buttons::empty()), 32)
            .key_events
            .is_empty());
        // A new press — the latch turns on again.
        let out = e.process(&state(Buttons::M1), 48);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
    }

    /// Audit 2026-12-13 (P2-2): the Shift chain cache is stable across a hundred
    /// frames with unchanged buttons and is recomputed on release.
    #[test]
    fn shift_chain_cache_stable_across_frames() {
        let mut p = profile_with(BTreeMap::new());
        p.layers[0].map.insert(
            "M1".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        p.layers.push(Layer {
            name: "aim".into(),
            map: BTreeMap::from([(
                "M2".into(),
                Action::Shift {
                    layer: "deep".into(),
                },
            )]),
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        p.layers.push(Layer {
            name: "deep".into(),
            map: BTreeMap::from([(
                "A".into(),
                Action::Key {
                    code: "KEY_X".into(),
                },
            )]),
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let buttons = Buttons::M1 | Buttons::M2 | Buttons::A;
        let out = e.process(&state(buttons), 0);
        assert_eq!(&*out.active_layer, "deep");
        assert_eq!(out.key_events.len(), 1);
        for t in 1..100u64 {
            let out = e.process(&state(buttons), t * 16);
            assert_eq!(&*out.active_layer, "deep");
            assert!(out.key_events.is_empty());
        }
        // Releasing M2 — return to aim, releasing M1 — to base.
        let out = e.process(&state(Buttons::M1 | Buttons::A), 1600);
        assert_eq!(&*out.active_layer, "aim");
        let out = e.process(&state(Buttons::A), 1616);
        assert_eq!(&*out.active_layer, "base");
    }

    #[test]
    fn directional_stick_zone_only_fires_in_its_direction() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "scroll-up".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["key:KEY_W".into()],
            direction: crate::analog::ZoneDirection::Up,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        // A right deflection of the same magnitude — the "up" zone stays silent.
        let mut s = state(Buttons::empty());
        s.lx = 20000;
        assert!(e.process(&s, 0).key_events.is_empty());
        // An up deflection — fires.
        let mut s = state(Buttons::empty());
        s.ly = -20000;
        let out = e.process(&s, 16);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Return to center — release.
        let out = e.process(&state(Buttons::empty()), 32);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn wheel_zone_turbo_clicks_while_stick_held() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.right_stick.zones = vec![crate::analog::AnalogZone {
            name: "scroll".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["turbo:10:mouse:BTN_WHEEL_UP".into()],
            direction: crate::analog::ZoneDirection::Up,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.ry = -20000;
        let pressed_count = |e: &mut Engine, t: u64| {
            e.process(&s, t)
                .mouse_events
                .iter()
                .filter(|ev| ev.pressed)
                .count()
        };
        // Turbo 10 Hz: half-period 50 ms — a click on entry, a pause, a click.
        assert_eq!(pressed_count(&mut e, 0), 1);
        assert_eq!(pressed_count(&mut e, 50), 0);
        assert_eq!(pressed_count(&mut e, 100), 1);
        assert_eq!(pressed_count(&mut e, 150), 0);
        assert_eq!(pressed_count(&mut e, 200), 1);
        // Leaving the zone resets Turbo: a new entry fires immediately again.
        let center = state(Buttons::empty());
        let _ = e.process(&center, 210);
        assert_eq!(pressed_count(&mut e, 220), 1);
    }

    #[test]
    fn trigger_zone_presses_button() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "full".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["button:B".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lt = 200;
        let out = e.process(&s, 0);
        assert!(out.pad.buttons.contains(Buttons::B));
        // The zone button must be held every frame while the trigger is in the zone,
        // not only on the entry frame (regression of the live LT>90% test).
        let out = e.process(&s, 16);
        assert!(out.pad.buttons.contains(Buttons::B));
        s.lt = 0;
        let out = e.process(&s, 32);
        assert!(!out.pad.buttons.contains(Buttons::B));
    }

    /// Profile with a looped rumble pattern "p" bound to a left-trigger ZONE
    /// (owner request 2026-12-21: rumble on analog zones, e.g. Vader 2 triggers
    /// which give no digital RT/LT edge).
    fn zone_rumble_profile() -> Profile {
        let mut p = profile_with(BTreeMap::new());
        p.rumble_patterns.push(crate::rumble::RumblePattern {
            name: "p".into(),
            steps: vec![
                crate::rumble::RumbleStep::Rumble {
                    left: 200,
                    right: 200,
                    left_trigger: 0,
                    right_trigger: 0,
                    duration_ms: 60,
                },
                crate::rumble::RumbleStep::Pause { ms: 40 },
            ],
            looped: true,
            description: None,
        });
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "rz".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["rumble:p".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        p
    }

    #[test]
    fn zone_rumble_plays_on_entry_stops_on_exit() {
        let p = zone_rumble_profile();
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lt = 200;
        // Entry — the first pulse is drained in the same frame.
        let out = e.process(&s, 0);
        assert_eq!(rumble_pulses(&out), 1);
        // Holding — the looped pattern keeps pulsing (period 100 ms).
        let mut pulses = 0;
        for t in (16..=256).step_by(16) {
            pulses += rumble_pulses(&e.process(&s, t));
        }
        assert!(pulses >= 2, "цикл должен идти пока вход в зоне: {pulses}");
        // Exit — immediate stop (zero pulse), then silence.
        s.lt = 0;
        let out = e.process(&s, 272);
        assert!(
            out.rumble_events.contains(&RumbleEvent::STOP),
            "стоп по выходу из зоны: {:?}",
            out.rumble_events
        );
        let out = e.process(&s, 288);
        assert!(out.rumble_events.is_empty());
        // Re-entry starts a fresh player.
        s.lt = 200;
        let out = e.process(&s, 304);
        assert_eq!(rumble_pulses(&out), 1);
    }

    #[test]
    fn zone_rumble_survives_layer_change_button_rumble_does_not() {
        let mut p = zone_rumble_profile();
        // A second layer activated by M1 (Shift) + a BUTTON rumble binding on
        // RB in the base layer: the layer switch must extinguish the button
        // player but keep the zone player (zones are profile-level).
        p.layers.push(Layer {
            name: "alt".into(),
            map: BTreeMap::new(),
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        p.layers[0].map.insert(
            "M1".into(),
            Action::Shift {
                layer: "alt".into(),
            },
        );
        p.layers[0].rumble.insert(
            "RB".into(),
            crate::rumble::RumbleBinding {
                pattern: "p".into(),
                mode: crate::rumble::RumbleMode::WhileHeld,
            },
        );
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::RB);
        s.lt = 200;
        // Frame 0: BOTH players start (button RB + zone entry) → two pulses.
        assert_eq!(rumble_pulses(&e.process(&s, 0)), 2);
        // Switch the layer while holding the zone and RB.
        s.buttons = Buttons::M1 | Buttons::RB;
        let out = e.process(&s, 16);
        assert_eq!(out.active_layer.as_ref(), "alt");
        assert!(
            out.rumble_events.contains(&RumbleEvent::STOP),
            "кнопочный плеер должен погаснуть при смене слоя"
        );
        // The zone rumble keeps looping in the new layer.
        let mut pulses = 0;
        for t in (32..=256).step_by(16) {
            pulses += rumble_pulses(&e.process(&s, t));
        }
        assert!(
            pulses >= 2,
            "zone rumble должен пережить смену слоя: {pulses}"
        );
    }

    #[test]
    fn zone_toggle_key_latches_until_next_entry() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "tg".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["toggle:key:KEY_R".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lx = 20000;
        let out = e.process(&s, 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // Left the zone — the latch holds the key, no events.
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(out.key_events.is_empty());
        // A new zone entry — release.
        let out = e.process(&s, 32);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
        let out = e.process(&state(Buttons::empty()), 48);
        assert!(out.key_events.is_empty());
        // The third entry turns it on again.
        let out = e.process(&s, 64);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
    }

    #[test]
    fn zone_toggle_button_latches_pad_button() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.right_trigger.zones = vec![crate::analog::AnalogZone {
            name: "tg".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["toggle:button:A".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.rt = 200;
        assert!(e.process(&s, 0).pad.buttons.contains(Buttons::A));
        // Outside the zone the latch keeps holding the pad button.
        assert!(e
            .process(&state(Buttons::empty()), 16)
            .pad
            .buttons
            .contains(Buttons::A));
        // Re-entry turns it off.
        assert!(!e.process(&s, 32).pad.buttons.contains(Buttons::A));
        assert!(!e
            .process(&state(Buttons::empty()), 48)
            .pad
            .buttons
            .contains(Buttons::A));
    }

    #[test]
    fn zone_chord_holds_all_targets() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "ch".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["chord:key:KEY_LEFTCTRL+key:KEY_C+button:A+mouse:BTN_LEFT".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.ly = -20000;
        let out = e.process(&s, 0);
        assert_eq!(out.key_events.len(), 2);
        assert!(out.key_events.iter().all(|k| k.pressed));
        assert_eq!(out.mouse_events.len(), 1);
        assert!(out.mouse_events[0].pressed);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&s, 16);
        assert!(out.key_events.is_empty() && out.mouse_events.is_empty());
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 32);
        assert_eq!(out.key_events.len(), 2);
        assert!(out.key_events.iter().all(|k| !k.pressed));
        assert_eq!(out.mouse_events.len(), 1);
        assert!(!out.mouse_events[0].pressed);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn zone_combo_macro_starts_on_entry_and_restarts() {
        let mut p = profile_with(BTreeMap::new());
        p.combos.push(crate::combos::Combo {
            name: "reload".into(),
            steps: vec![
                crate::combos::ComboStep::PressKey {
                    code: "KEY_R".into(),
                },
                crate::combos::ComboStep::Pause { ms: 100 },
                crate::combos::ComboStep::ReleaseKey {
                    code: "KEY_R".into(),
                },
            ],
            repeat: 1,
        });
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "mc".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["combo:reload".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lx = 20000;
        // Entry frame: the macro has just started (players are updated before zones).
        assert!(e.process(&s, 0).key_events.is_empty());
        let out = e.process(&s, 16);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        assert!(e.process(&s, 50).key_events.is_empty());
        let out = e.process(&s, 116);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
        // Exit and re-entry restart the macro.
        let _ = e.process(&state(Buttons::empty()), 132);
        let _ = e.process(&s, 148);
        let out = e.process(&s, 164);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
    }

    #[test]
    fn zone_shift_layer_activates_while_in_zone() {
        let mut p = two_layer_profile();
        p.layers[0].map.clear();
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "sh".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["shift:aim".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::A);
        s.lt = 200;
        let out = e.process(&s, 0);
        assert_eq!(&*out.active_layer, "aim");
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        assert!(out.key_events[0].pressed);
        // The trigger is still in the zone — the aim layer is held.
        let out = e.process(&s, 16);
        assert_eq!(&*out.active_layer, "aim");
        assert!(out.key_events.is_empty());
        // Left the zone — base, the layer's key was released by the layer change.
        s.lt = 0;
        let out = e.process(&s, 32);
        assert_eq!(&*out.active_layer, "base");
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn zone_radial_fires_sector_on_exit() {
        let mut p = profile_with(BTreeMap::new());
        p.radial_menus.push(crate::profile::RadialMenu {
            name: "menu1".into(),
            sectors: vec![
                crate::profile::RadialSector {
                    label: "up".into(),
                    target: "key:KEY_1".into(),
                },
                crate::profile::RadialSector {
                    label: "right".into(),
                    target: "key:KEY_2".into(),
                },
                crate::profile::RadialSector {
                    label: "down".into(),
                    target: "key:KEY_3".into(),
                },
                crate::profile::RadialSector {
                    label: "left".into(),
                    target: "key:KEY_4".into(),
                },
            ],
        });
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "rd".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["radial:menu1".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.lt = 200;
        s.rx = 20000;
        let out = e.process(&s, 0);
        let snap = out.radial_menu.expect("меню открыто в зоне триггера");
        assert_eq!(snap.name, "menu1");
        assert_eq!(snap.selected, Some(1));
        assert!(out.key_events.is_empty());
        // Zone exit fires the right sector as a pulse in the same frame.
        s.lt = 0;
        let out = e.process(&s, 16);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_2");
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::empty()), 32);
        assert!(out.key_events.is_empty());
        // The pulse (80 ms) expired — the key is released.
        let out = e.process(&state(Buttons::empty()), 120);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn zone_gyro_actions_fire_on_entry() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_trigger.zones = vec![crate::analog::AnalogZone {
            name: "gon".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["gyro_on".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        p.analog.right_trigger.zones = vec![crate::analog::AnalogZone {
            name: "goff".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec!["gyro_off".into()],
            direction: crate::analog::ZoneDirection::Any,
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        assert!(!e.process(&state(Buttons::empty()), 0).gyro_on);
        let mut s = state(Buttons::empty());
        s.lt = 200;
        assert!(e.process(&s, 16).gyro_on);
        // Outside the zone the master switch does not change.
        assert!(e.process(&state(Buttons::empty()), 32).gyro_on);
        let mut s = state(Buttons::empty());
        s.rt = 200;
        assert!(!e.process(&s, 48).gyro_on);
    }

    #[test]
    fn multiple_activator_bindings_fire_different_actions() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_A".into(),
            },
        );
        let mut p = profile_with(map);
        p.layers[0].activator_bindings = vec![
            crate::profile::ActivatorBinding {
                button: "M1".into(),
                kind: crate::activators::ActivatorKind::Double,
                window_ms: 300,
                long_ms: 500,
                action: Action::Key {
                    code: "KEY_R".into(),
                },
            },
            crate::profile::ActivatorBinding {
                button: "M1".into(),
                kind: crate::activators::ActivatorKind::Long,
                window_ms: 300,
                long_ms: 500,
                action: Action::Key {
                    code: "KEY_T".into(),
                },
            },
        ];
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        let mut e = Engine::new(p);
        let pressed_keys = |out: &EngineOutput| {
            out.key_events
                .iter()
                .filter(|k| k.pressed)
                .map(|k| k.code.clone())
                .collect::<Vec<_>>()
        };
        // A regular press: only the main action.
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(pressed_keys(&out), vec!["KEY_A".to_string()]);
        let out = e.process(&state(Buttons::empty()), 10);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
        // A double press: main + the Double binding's pulse.
        let out = e.process(&state(Buttons::M1), 100);
        assert_eq!(
            pressed_keys(&out),
            vec!["KEY_A".to_string(), "KEY_R".to_string()]
        );
        let out = e.process(&state(Buttons::empty()), 110);
        // The main one is released, the KEY_R pulse is still alive (until 150).
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_A");
        assert!(!out.key_events[0].pressed);
        let out = e.process(&state(Buttons::empty()), 150);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_R");
        assert!(!out.key_events[0].pressed);
        // A long press: main, then the Long binding's pulse.
        let out = e.process(&state(Buttons::M1), 200);
        assert_eq!(pressed_keys(&out), vec!["KEY_A".to_string()]);
        assert!(e.process(&state(Buttons::M1), 699).key_events.is_empty());
        let out = e.process(&state(Buttons::M1), 700);
        assert_eq!(pressed_keys(&out), vec!["KEY_T".to_string()]);
        let out = e.process(&state(Buttons::M1), 760);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_T");
        assert!(!out.key_events[0].pressed);
        let out = e.process(&state(Buttons::empty()), 800);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_A");
    }

    #[test]
    fn activator_binding_toggle_latches_independently() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_A".into(),
            },
        );
        let mut p = profile_with(map);
        p.layers[0].activator_bindings = vec![crate::profile::ActivatorBinding {
            button: "M1".into(),
            kind: crate::activators::ActivatorKind::Double,
            window_ms: 300,
            long_ms: 500,
            action: Action::Toggle {
                code: "BTN_SOUTH".into(),
            },
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let _ = e.process(&state(Buttons::M1), 0);
        let _ = e.process(&state(Buttons::empty()), 10);
        // A double press turns on the button A latch.
        let out = e.process(&state(Buttons::M1), 100);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 110);
        assert!(out.pad.buttons.contains(Buttons::A));
        // The second double press turns it off.
        let _ = e.process(&state(Buttons::M1), 200);
        let _ = e.process(&state(Buttons::empty()), 210);
        let out = e.process(&state(Buttons::M1), 300);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn activator_binding_combo_starts_on_double() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Button {
                code: "none".into(),
            },
        );
        let mut p = profile_with(map);
        p.combos.push(crate::combos::Combo {
            name: "c".into(),
            steps: vec![
                crate::combos::ComboStep::PressKey {
                    code: "KEY_V".into(),
                },
                crate::combos::ComboStep::Pause { ms: 50 },
                crate::combos::ComboStep::ReleaseKey {
                    code: "KEY_V".into(),
                },
            ],
            repeat: 1,
        });
        p.layers[0].activator_bindings = vec![crate::profile::ActivatorBinding {
            button: "M1".into(),
            kind: crate::activators::ActivatorKind::Double,
            window_ms: 300,
            long_ms: 500,
            action: Action::Combo { name: "c".into() },
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        assert!(e.process(&state(Buttons::M1), 0).key_events.is_empty());
        assert!(e
            .process(&state(Buttons::empty()), 10)
            .key_events
            .is_empty());
        // A double press starts the macro in the same frame.
        let out = e.process(&state(Buttons::M1), 100);
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_V");
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::M1), 150);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn gyro_mouse_moves_only_with_activation_button() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro = crate::gyro::GyroSettings {
            enabled: true,
            smoothing: 0.0,
            deadzone_dps: 0.0,
            activation_button: Some("LT".into()),
            ..crate::gyro::GyroSettings::default()
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 100.0, 0.0];
        assert_eq!(e.process(&s, 0).mouse_move, (0, 0));
        let mut s = state(Buttons::LT_DIGITAL);
        s.gyro = [0.0, 100.0, 0.0];
        // 100 °/s * 0.016 s * 2 counts/° = 3.2 -> 3 counts.
        assert_eq!(e.process(&s, 16).mouse_move, (3, 0));
    }

    #[test]
    fn gyro_stick_target_overrides_right_stick() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro = crate::gyro::GyroSettings {
            enabled: true,
            target: crate::gyro::GyroTarget::Stick,
            smoothing: 0.0,
            deadzone_dps: 0.0,
            stick_full_scale_dps: 600.0,
            ..crate::gyro::GyroSettings::default()
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 150.0, 0.0];
        let out = e.process(&s, 0);
        // 150/600 * sensitivity 2.0 = 0.5 -> half deflection.
        assert_eq!((out.pad.rx, out.pad.ry), (16384, 0));
    }

    #[test]
    fn gyro_stick_target_left_side_writes_left_stick_only() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro = crate::gyro::GyroSettings {
            enabled: true,
            target: crate::gyro::GyroTarget::Stick,
            smoothing: 0.0,
            deadzone_dps: 0.0,
            stick_full_scale_dps: 600.0,
            stick_side: crate::stick_mouse::StickSide::Left,
            ..crate::gyro::GyroSettings::default()
        };
        // No physical stick processing: keep the right stick bit-exact.
        p.analog.right_stick.deadzone = 0.0;
        p.analog.left_stick.deadzone = 0.0;
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 150.0, 0.0];
        s.rx = 10000; // physical right stick must pass through untouched
        let out = e.process(&s, 0);
        assert_eq!((out.pad.lx, out.pad.ly), (16384, 0));
        assert_eq!(out.pad.rx, 10000);
    }

    #[test]
    fn gyro_stick_merge_add_sums_with_circular_clamp() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro = crate::gyro::GyroSettings {
            enabled: true,
            target: crate::gyro::GyroTarget::Stick,
            smoothing: 0.0,
            deadzone_dps: 0.0,
            stick_full_scale_dps: 600.0,
            stick_merge: crate::gyro::GyroStickMerge::Add,
            ..crate::gyro::GyroSettings::default()
        };
        p.analog.right_stick.deadzone = 0.0;
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 150.0, 0.0]; // +16384 on X
        s.rx = 10000;
        let out = e.process(&s, 0);
        assert_eq!((out.pad.rx, out.pad.ry), (26384, 0));
        // Sum beyond full scale clamps on the circle, direction preserved.
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 300.0, 0.0]; // +32767 on X
        s.rx = 32767;
        s.ry = 32767;
        let out = e.process(&s, 16);
        let mag = ((out.pad.rx as f32).powi(2) + (out.pad.ry as f32).powi(2)).sqrt();
        assert!(mag <= 32768.0, "magnitude {mag} exceeds the stick circle");
        // Physical (clamped to the circle by stick processing) + gyro:
        // both axes stay positive, X dominates after the circular clamp.
        assert!(out.pad.rx > 20000 && out.pad.ry > 8000);
    }

    #[test]
    fn virtual_gyro_written_to_pad_state() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro.virtual_gyro = crate::gyro::VirtualGyroSettings {
            enabled: true,
            scale_dps: 400.0,
            ..crate::gyro::VirtualGyroSettings::default()
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.rx = 32767;
        let out = e.process(&s, 0);
        assert!((out.pad.gyro[1] - 400.0).abs() < 1.0);
        assert_eq!(out.pad.gyro[0], 0.0);
    }

    #[test]
    fn gyro_invert_z_flips_roll_in_output() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro.invert_z = true;
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [10.0, 20.0, 30.0];
        assert_eq!(e.process(&s, 0).pad.gyro, [10.0, 20.0, -30.0]);
    }

    #[test]
    fn gyro_mapping_actions_toggle_master_switch() {
        let mut map = BTreeMap::new();
        map.insert("M1".into(), Action::GyroToggle);
        map.insert("M2".into(), Action::GyroOff);
        map.insert("M3".into(), Action::GyroOn);
        let mut p = profile_with(map);
        // Gyro-aim is disabled in the profile: without an explicit action the
        // passthrough into the output pad is preserved, the mouse does not move from gyro.
        p.gyro.smoothing = 0.0;
        p.gyro.deadzone_dps = 0.0;
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 100.0, 0.0];
        let out = e.process(&s, 0);
        assert_eq!(out.mouse_move, (0, 0));
        assert_eq!(out.pad.gyro, [0.0, 100.0, 0.0]);
        assert!(!out.gyro_on);
        // GyroToggle turns aim on on top of gyro.enabled = false.
        let mut s = state(Buttons::M1);
        s.gyro = [0.0, 100.0, 0.0];
        let out = e.process(&s, 16);
        assert_eq!(out.mouse_move, (3, 0));
        assert!(out.gyro_on);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 100.0, 0.0];
        e.process(&s, 32);
        // A second GyroToggle turns off both aim and the output gyro.
        let mut s = state(Buttons::M1);
        s.gyro = [0.0, 100.0, 0.0];
        let out = e.process(&s, 48);
        assert_eq!(out.mouse_move, (0, 0));
        assert_eq!(out.pad.gyro, [0.0; 3]);
        assert!(!out.gyro_on);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 100.0, 0.0];
        e.process(&s, 64);
        // GyroOn / GyroOff are idempotent and work on the edge.
        let mut s = state(Buttons::M3);
        s.gyro = [0.0, 100.0, 0.0];
        let out = e.process(&s, 80);
        assert_eq!(out.mouse_move, (3, 0));
        assert!(out.gyro_on);
        let mut s = state(Buttons::M2);
        s.gyro = [0.0, 100.0, 0.0];
        let out = e.process(&s, 96);
        assert_eq!(out.mouse_move, (0, 0));
        assert_eq!(out.pad.gyro, [0.0; 3]);
        assert!(!out.gyro_on);
    }

    #[test]
    fn stick_to_mouse_moves_cursor() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.right_stick.deadzone = 0.0;
        p.stick_to_mouse.right.enabled = true;
        p.stick_to_mouse.right.deadzone = 0.0;
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.rx = 32767;
        // Full deflection: 32767/32768 * 1000 counts/sec * 0.016 s = 15.999 -> 15.
        assert_eq!(e.process(&s, 0).mouse_move, (15, 0));
        assert_eq!(e.process(&s, 16).mouse_move, (16, 0));
        let s = state(Buttons::empty());
        assert_eq!(e.process(&s, 32).mouse_move, (0, 0));
    }

    #[test]
    fn mouse_to_stick_moves_target_stick_via_feed() {
        let mut p = profile_with(BTreeMap::new());
        p.mouse_to_stick = crate::stick_mouse::MouseToStickSettings {
            enabled: true,
            decay_ms: 0,
            ..crate::stick_mouse::MouseToStickSettings::default()
        };
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        e.feed_mouse_delta(100, 0);
        e.feed_mouse_delta(0, -50);
        let out = e.process(&state(Buttons::empty()), 0);
        // 100 * 0.005 = 0.5 -> 16384; -50 * 0.005 = -0.25 -> -8192.
        assert_eq!((out.pad.rx, out.pad.ry), (16384, -8192));
        // Without new deltas and with decay_ms=0 the position is preserved.
        let out = e.process(&state(Buttons::empty()), 16);
        assert_eq!((out.pad.rx, out.pad.ry), (16384, -8192));
    }

    #[test]
    fn analog_deadzone_in_engine() {
        let mut p = profile_with(BTreeMap::new());
        p.analog.left_stick.deadzone = 0.2;
        let mut e = Engine::new(p);
        let s = DeviceState {
            lx: 1000,
            ..DeviceState::default()
        };
        let out = e.process(&s, 0);
        assert_eq!(out.pad.lx, 0);
    }

    #[test]
    fn fractional_dt_scales_gyro_mouse() {
        let mut p = profile_with(BTreeMap::new());
        p.gyro = crate::gyro::GyroSettings {
            enabled: true,
            smoothing: 0.0,
            deadzone_dps: 0.0,
            ..crate::gyro::GyroSettings::default()
        };
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [0.0, 100.0, 0.0];
        // 100 °/s * 0.0005 s * 2 = 0.1 counts — the fractional dt is not lost.
        let out = e.process_with_dt(&s, 0, 0.5);
        assert_eq!(out.mouse_move, (0, 0));
        let mut total = 0;
        for k in 1..=10 {
            total += e.process_with_dt(&s, k, 0.5).mouse_move.0;
        }
        assert_eq!(total, 1);
    }

    #[test]
    fn validate_ok_and_bad() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_A".into(),
            },
        );
        assert!(profile_with(map.clone()).validate().is_ok());
        map.insert(
            "NOPE".into(),
            Action::Key {
                code: "KEY_A".into(),
            },
        );
        assert!(profile_with(map).validate().is_err());
    }

    fn radial_profile() -> Profile {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Radial {
                menu: "quick".into(),
            },
        );
        let mut p = profile_with(map);
        p.radial_menus = vec![crate::profile::RadialMenu {
            name: "quick".into(),
            sectors: vec![
                crate::profile::RadialSector {
                    label: "Вверх".into(),
                    target: "key:KEY_1".into(),
                },
                crate::profile::RadialSector {
                    label: "Вправо".into(),
                    target: "key:KEY_2".into(),
                },
                crate::profile::RadialSector {
                    label: "Вниз".into(),
                    target: "key:KEY_3".into(),
                },
                crate::profile::RadialSector {
                    label: "Влево".into(),
                    target: "key:KEY_4".into(),
                },
            ],
        }];
        assert!(p.validate().is_ok());
        p
    }

    #[test]
    fn radial_opens_while_source_held() {
        let mut e = Engine::new(radial_profile());
        let out = e.process(&state(Buttons::M1), 0);
        let menu = out.radial_menu.expect("меню должно открыться");
        assert_eq!(menu.name, "quick");
        assert_eq!(menu.labels.len(), 4);
        assert_eq!(menu.selected, None);
        assert!(out.key_events.is_empty());
    }

    #[test]
    fn radial_selects_sector_by_right_stick() {
        let mut e = Engine::new(radial_profile());
        let _ = e.process(&state(Buttons::M1), 0);
        let mut s = state(Buttons::M1);
        s.ry = -32767;
        let out = e.process(&s, 16);
        let menu = out.radial_menu.expect("меню должно быть открыто");
        assert_eq!(menu.selected, Some(0));
        let mut s = state(Buttons::M1);
        s.rx = 32767;
        let out = e.process(&s, 32);
        assert_eq!(out.radial_menu.as_ref().and_then(|m| m.selected), Some(1));
    }

    #[test]
    fn radial_fires_selected_sector_as_pulse_on_release() {
        let mut e = Engine::new(radial_profile());
        let _ = e.process(&state(Buttons::M1), 0);
        let mut s = state(Buttons::M1);
        s.ry = -32767;
        let _ = e.process(&s, 16);
        let out = e.process(&state(Buttons::empty()), 32);
        assert!(out.radial_menu.is_none());
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_1");
        assert!(out.key_events[0].pressed);
        let out = e.process(
            &state(Buttons::empty()),
            32 + crate::radial::RADIAL_PULSE_MS,
        );
        assert_eq!(out.key_events.len(), 1);
        assert_eq!(out.key_events[0].code, "KEY_1");
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn radial_release_without_selection_fires_nothing() {
        let mut e = Engine::new(radial_profile());
        let _ = e.process(&state(Buttons::M1), 0);
        let out = e.process(&state(Buttons::empty()), 16);
        assert!(out.radial_menu.is_none());
        assert!(out.key_events.is_empty());
    }

    // --- Audit 2026-12-10 regressions, stage 1 ---

    #[test]
    fn two_layer_sources_same_key_hold_independently() {
        // Audit P1: Owner::Layer without a source index — releasing M1
        // released KEY_W while M2 was held.
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_W".into(),
            },
        );
        map.insert(
            "M2".into(),
            Action::Key {
                code: "KEY_W".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1 | Buttons::M2), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        let out = e.process(&state(Buttons::M2), 16);
        assert!(out.key_events.is_empty(), "M1 отпущен, M2 держит KEY_W");
        let out = e.process(&state(Buttons::empty()), 32);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }

    #[test]
    fn two_layer_sources_same_mouse_button_hold_independently() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::MouseButton {
                button: "BTN_LEFT".into(),
            },
        );
        map.insert(
            "M2".into(),
            Action::MouseButton {
                button: "BTN_LEFT".into(),
            },
        );
        let mut e = Engine::new(profile_with(map));
        let out = e.process(&state(Buttons::M1 | Buttons::M2), 0);
        assert_eq!(out.mouse_events.len(), 1);
        let out = e.process(&state(Buttons::M1), 16);
        assert!(out.mouse_events.is_empty());
        let out = e.process(&state(Buttons::empty()), 32);
        assert_eq!(out.mouse_events.len(), 1);
        assert!(!out.mouse_events[0].pressed);
    }

    #[test]
    fn same_frame_release_before_zone_press_stays_ordered() {
        // Audit P1: a layer change releases KEY_R, a zone in the same frame presses
        // KEY_R — the press-then-release order killed the code until re-entry.
        let mut base = BTreeMap::new();
        base.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        base.insert(
            "C".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        let mut p = profile_with(base);
        p.layers.push(Layer {
            name: "aim".into(),
            map: Default::default(),
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "walk".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["key:KEY_R".into()],
            direction: Default::default(),
        }];
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::M1), 0);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        let mut s = state(Buttons::M1 | Buttons::C);
        s.lx = 20000;
        let out = e.process(&s, 16);
        let r_events: Vec<bool> = out
            .key_events
            .iter()
            .filter(|ev| ev.code == "KEY_R")
            .map(|ev| ev.pressed)
            .collect();
        assert_eq!(r_events, vec![false, true], "release до press зоны");
    }

    #[test]
    fn combo_button_held_through_pause() {
        // Audit P1: PressButton lived for one event frame and vanished on Pause.
        let mut map = BTreeMap::new();
        map.insert("M1".into(), Action::Combo { name: "hit".into() });
        let combo = crate::combos::Combo {
            name: "hit".into(),
            steps: vec![
                crate::combos::ComboStep::PressButton { code: "A".into() },
                crate::combos::ComboStep::Pause { ms: 100 },
                crate::combos::ComboStep::ReleaseButton { code: "A".into() },
            ],
            repeat: 1,
        };
        let mut e = Engine::new(profile_with_combo(map, combo));
        let out = e.process(&state(Buttons::M1), 0);
        assert!(out.pad.buttons.contains(Buttons::A));
        let out = e.process(&state(Buttons::empty()), 50);
        assert!(
            out.pad.buttons.contains(Buttons::A),
            "кнопка удерживается на паузе"
        );
        let out = e.process(&state(Buttons::empty()), 100);
        assert!(!out.pad.buttons.contains(Buttons::A));
    }

    #[test]
    fn double_activator_gates_turbo_and_toggle() {
        // Audit P1: Double+Turbo started on the first click (raw press).
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Turbo {
                code: "BTN_SOUTH".into(),
                rate_hz: 10,
            },
        );
        map.insert(
            "M2".into(),
            Action::Toggle {
                code: "KEY_R".into(),
            },
        );
        let mut p = profile_with(map);
        let dbl = crate::activators::ActivatorConfig {
            kind: crate::activators::ActivatorKind::Double,
            window_ms: 300,
            long_ms: 500,
        };
        p.layers[0].activators.insert("M1".into(), dbl);
        p.layers[0].activators.insert("M2".into(), dbl);
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        // Single clicks must not start anything.
        let out = e.process(&state(Buttons::M1), 0);
        assert!(!out.pad.buttons.contains(Buttons::A));
        let _ = e.process(&state(Buttons::empty()), 16);
        let out = e.process(&state(Buttons::M2), 32);
        assert!(out.key_events.is_empty());
        let _ = e.process(&state(Buttons::empty()), 48);
        // Second clicks within the window — the activator fires.
        let out = e.process(&state(Buttons::M1), 64);
        assert!(out.pad.buttons.contains(Buttons::A), "турбо после Double");
        let out = e.process(&state(Buttons::M2), 80);
        assert!(
            out.key_events
                .iter()
                .any(|ev| ev.code == "KEY_R" && ev.pressed),
            "toggle после Double"
        );
    }

    #[test]
    fn nested_shift_works_and_shift_source_not_in_pad() {
        // Audit P1: Shift only worked from the base layer; the Shift button
        // leaked into the virtual pad in the shifted layer.
        let mut base = BTreeMap::new();
        base.insert(
            "C".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        let mut aim = BTreeMap::new();
        aim.insert(
            "M2".into(),
            Action::Shift {
                layer: "deep".into(),
            },
        );
        let mut deep = BTreeMap::new();
        deep.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_R".into(),
            },
        );
        let mut p = profile_with(base);
        p.layers.push(Layer {
            name: "aim".into(),
            map: aim,
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        p.layers.push(Layer {
            name: "deep".into(),
            map: deep,
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        assert!(p.validate().is_ok());
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::C), 0);
        assert_eq!(&*out.active_layer, "aim");
        assert!(!out.pad.buttons.contains(Buttons::C), "Shift не в паде");
        let out = e.process(&state(Buttons::C | Buttons::M2), 16);
        assert_eq!(&*out.active_layer, "deep");
        assert!(!out.pad.buttons.contains(Buttons::C));
        assert!(!out.pad.buttons.contains(Buttons::M2));
        let out = e.process(&state(Buttons::C | Buttons::M2 | Buttons::M1), 32);
        assert_eq!(&*out.active_layer, "deep");
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_R" && ev.pressed));
    }

    #[test]
    fn held_button_reapplied_in_new_layer() {
        // Audit P1: A held in base, Shift into the layer A->KEY_X — KEY_X was
        // not pressed until re-pressed.
        let mut base = BTreeMap::new();
        base.insert(
            "A".into(),
            Action::Key {
                code: "KEY_W".into(),
            },
        );
        base.insert(
            "C".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        let mut aim = BTreeMap::new();
        aim.insert(
            "A".into(),
            Action::Key {
                code: "KEY_X".into(),
            },
        );
        let mut p = profile_with(base);
        p.layers.push(Layer {
            name: "aim".into(),
            map: aim,
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::A), 0);
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_W" && ev.pressed));
        let out = e.process(&state(Buttons::A | Buttons::C), 16);
        assert_eq!(&*out.active_layer, "aim");
        let pressed: Vec<&str> = out
            .key_events
            .iter()
            .filter(|ev| ev.pressed)
            .map(|ev| ev.code.as_str())
            .collect();
        assert_eq!(pressed, vec!["KEY_X"]);
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_W" && !ev.pressed));
    }

    #[test]
    fn set_profile_seeds_detectors_with_held_chord() {
        // Audit P1: a profile change with a held chord made the
        // shortcut/slot fire again every frame.
        let mut p = profile_with(BTreeMap::new());
        p.shortcuts = vec![crate::layers::Shortcut {
            buttons: vec!["LB".into(), "RB".into()],
            action: "slot:2".into(),
        }];
        let mut e = Engine::new(p.clone());
        let out = e.process(&state(Buttons::LB | Buttons::RB), 0);
        assert_eq!(out.slot_request, Some(2));
        e.set_profile(p);
        let out = e.process(&state(Buttons::LB | Buttons::RB), 16);
        assert_eq!(out.slot_request, None);
        assert_eq!(out.shortcut_action, None);
        let _ = e.process(&state(Buttons::empty()), 32);
        let out = e.process(&state(Buttons::LB | Buttons::RB), 48);
        assert_eq!(out.slot_request, Some(2));
    }

    #[test]
    fn release_held_silences_zones_and_turbo_until_repress() {
        // Audit P1: release_held released the owners, but zones/turbo
        // pressed their codes again on the next frame.
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Turbo {
                code: "KEY_R".into(),
                rate_hz: 10,
            },
        );
        let mut p = profile_with(map);
        p.analog.left_stick.zones = vec![crate::analog::AnalogZone {
            name: "walk".into(),
            min: 0.2,
            max: 1.0,
            mappings: vec!["key:KEY_W".into()],
            direction: Default::default(),
        }];
        let held = DeviceState {
            buttons: Buttons::M1,
            lx: 20000,
            ..DeviceState::default()
        };
        let mut e = Engine::new(p);
        let out = e.process(&held, 0);
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_R" && ev.pressed));
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_W" && ev.pressed));
        let batch = e.release_held();
        assert_eq!(batch.key_events.len(), 2);
        assert!(batch.key_events.iter().all(|ev| !ev.pressed));
        // The same input on the next frame — silence.
        let out = e.process(&held, 16);
        assert!(
            out.key_events.is_empty(),
            "зоны/турбо не пережмут после mute"
        );
        // Release everything and press again — works.
        let _ = e.process(&state(Buttons::empty()), 32);
        let out = e.process(&held, 48);
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_R" && ev.pressed));
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_W" && ev.pressed));
    }

    #[test]
    fn alias_source_from_toml_is_canonicalized_and_works() {
        // Audit P1: BTN_SOUTH passed validation but the engine did not see it.
        let text = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[layers.map.BTN_SOUTH]\ntype = \"key\"\ncode = \"KEY_R\"\n";
        let p = Profile::from_toml(text).expect("валидный алиасный профиль");
        assert!(p.layers[0].map.contains_key("A"));
        assert!(!p.layers[0].map.contains_key("BTN_SOUTH"));
        let mut e = Engine::new(p);
        let out = e.process(&state(Buttons::A), 0);
        assert!(out
            .key_events
            .iter()
            .any(|ev| ev.code == "KEY_R" && ev.pressed));
        // A and BTN_SOUTH at the same time — a normalization conflict.
        let conflict = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[layers.map.A]\ntype = \"key\"\ncode = \"KEY_R\"\n[layers.map.BTN_SOUTH]\ntype = \"key\"\ncode = \"KEY_E\"\n";
        assert!(Profile::from_toml(conflict).is_err());
    }

    #[test]
    fn nan_input_is_sanitized_at_engine_boundary() {
        // Audit P1: a frame with NaN gyro must not poison the processor/pad.
        let mut p = profile_with(BTreeMap::new());
        p.gyro.enabled = true;
        p.gyro.target = crate::gyro::GyroTarget::Mouse;
        let mut e = Engine::new(p);
        let mut s = state(Buttons::empty());
        s.gyro = [f32::NAN, f32::INFINITY, 0.0];
        s.accel = [f32::NAN, 0.0, f32::NEG_INFINITY];
        let out = e.process(&s, 0);
        assert!(out.pad.gyro.iter().all(|v| v.is_finite()));
        assert!(out.pad.accel.iter().all(|v| v.is_finite()));
        assert!(out.mouse_move.0.abs() < 10_000 && out.mouse_move.1.abs() < 10_000);
        // Subsequent valid frames work as before.
        let mut total_dx = 0;
        for frame in 0..4 {
            let mut s = state(Buttons::empty());
            s.gyro = [0.0, 100.0, 0.0];
            total_dx += e.process(&s, 16 + frame * 16).mouse_move.0;
        }
        assert!(total_dx > 0, "gyro работает после битого кадра: {total_dx}");
    }

    #[test]
    fn backward_time_jump_is_clamped_without_spurious_events() {
        // Audit P1: time in the engine is monotonic at the frame level.
        let mut map = BTreeMap::new();
        map.insert("M1".into(), Action::Combo { name: "hit".into() });
        let combo = crate::combos::Combo {
            name: "hit".into(),
            steps: vec![
                crate::combos::ComboStep::PressKey {
                    code: "KEY_R".into(),
                },
                crate::combos::ComboStep::Pause { ms: 100 },
                crate::combos::ComboStep::ReleaseKey {
                    code: "KEY_R".into(),
                },
            ],
            repeat: 1,
        };
        let mut e = Engine::new(profile_with_combo(map, combo));
        let out = e.process(&state(Buttons::M1), 1000);
        assert_eq!(out.key_events.len(), 1);
        assert!(out.key_events[0].pressed);
        // A backward jump: no events, no panic.
        let out = e.process(&state(Buttons::empty()), 500);
        assert!(out.key_events.is_empty());
        // Further along in time the pause expires normally.
        let out = e.process(&state(Buttons::empty()), 1100);
        assert_eq!(out.key_events.len(), 1);
        assert!(!out.key_events[0].pressed);
    }
}
