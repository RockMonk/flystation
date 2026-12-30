//! Button loop: two-phase remap, activators, pulses, toggles, turbo
//! and additional activator bindings for the active layer.

use crate::activators::{Activator, ActivatorConfig, ActivatorKind};
use crate::combos::ComboPlayer;
use crate::profile::{Action, Layer, Profile};
use flydigi_proto::state::parse_button;
use flydigi_proto::state::ALL_BUTTONS;
use flydigi_proto::{Buttons, DeviceState};
use std::collections::HashMap;
use std::sync::Arc;

use super::action::{
    execute_action, ActionExecCtx, ActionExecState, BindingState, RadialOpen, RadialSource,
};
use super::events::{HeldMap, InternTable, KeyEvent, MouseEvent, Owner};

/// Mutable engine state borrowed by the button loop for one frame.
pub(crate) struct ButtonLoopCtx<'a> {
    pub(crate) profile: &'a Profile,
    pub(crate) prev_buttons: &'a mut Buttons,
    pub(crate) activators: &'a mut [Option<Activator>],
    pub(crate) pulse_until: &'a mut [u64; 25],
    pub(crate) prev_effective: &'a mut [bool; 25],
    pub(crate) toggle_latched: &'a mut [bool; 25],
    pub(crate) turbo_on: &'a mut [bool; 25],
    pub(crate) turbo_last_flip: &'a mut [u64; 25],
    pub(crate) turbo_blocked: &'a mut [bool; 25],
    pub(crate) key_owners: &'a mut HeldMap,
    pub(crate) mouse_owners: &'a mut HeldMap,
    pub(crate) intern: &'a mut InternTable,
    pub(crate) combo_players: &'a mut Vec<Option<ComboPlayer>>,
    pub(crate) radial: &'a mut Option<RadialOpen>,
    pub(crate) gyro_master_on: &'a mut Option<bool>,
    pub(crate) binding_states: &'a mut HashMap<(usize, usize), BindingState>,
    pub(crate) has_button_shift: bool,
    pub(crate) has_zone_shift: bool,
    pub(crate) shift_cache_path: &'a [Arc<str>],
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn process_button_loop(
    ctx: &mut ButtonLoopCtx,
    layer: &Layer,
    input: &DeviceState,
    now_ms: u64,
    out_buttons: &mut Buttons,
    key_events: &mut Vec<KeyEvent>,
    mouse_events: &mut Vec<MouseEvent>,
    radial_fire: &mut bool,
    active_name: &str,
    shifted_at_start_idx: Option<usize>,
    active_layer_idx: usize,
    layer_changed: bool,
) {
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
    if ctx.has_button_shift || ctx.has_zone_shift {
        for (li, l) in ctx.profile.layers.iter().enumerate() {
            let is_candidate = li == 0
                || Some(li) == shifted_at_start_idx
                || l.name == active_name
                || ctx.shift_cache_path.iter().any(|s| s.as_ref() == l.name);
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
        let was_pressed = ctx.prev_buttons.contains(*flag);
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
                let slot = &mut ctx.activators[i];
                if slot.as_ref().map(|a| a.config() != *cfg).unwrap_or(true) {
                    *slot = Some(Activator::new(*cfg));
                }
                let fired = slot
                    .as_mut()
                    .map(|activator| activator.update(pressed, now_ms))
                    .unwrap_or(false);
                if fired {
                    ctx.pulse_until[i] = now_ms.saturating_add(50);
                }
                eff_pressed = fired || (ctx.pulse_until[i] != 0 && now_ms < ctx.pulse_until[i]);
                eff_was = ctx.prev_effective[i];
                ctx.prev_effective[i] = eff_pressed;
            }
        }
        let mut exec_state = ActionExecState {
            toggle_latched: ctx.toggle_latched[i],
            turbo_on: ctx.turbo_on[i],
            turbo_last_flip: ctx.turbo_last_flip[i],
            turbo_blocked: ctx.turbo_blocked[i],
        };
        {
            let mut ctx = ActionExecCtx {
                profile: ctx.profile,
                out_buttons,
                key_owners: ctx.key_owners,
                mouse_owners: ctx.mouse_owners,
                key_events,
                mouse_events,
                intern: ctx.intern,
                combo_players: ctx.combo_players,
                radial: ctx.radial,
                gyro_master_on: ctx.gyro_master_on,
                radial_fire,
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
        ctx.toggle_latched[i] = exec_state.toggle_latched;
        ctx.turbo_on[i] = exec_state.turbo_on;
        ctx.turbo_last_flip[i] = exec_state.turbo_last_flip;
        ctx.turbo_blocked[i] = exec_state.turbo_blocked;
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
            let st = ctx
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
                profile: ctx.profile,
                out_buttons,
                key_owners: ctx.key_owners,
                mouse_owners: ctx.mouse_owners,
                key_events,
                mouse_events,
                intern: ctx.intern,
                combo_players: ctx.combo_players,
                radial: ctx.radial,
                gyro_master_on: ctx.gyro_master_on,
                radial_fire,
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
