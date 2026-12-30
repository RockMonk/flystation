//! Action execution: per-source state, radial menus and the
//! `execute_action` dispatcher for button/activator actions.

use crate::activators::Activator;
use crate::analog::{parse_zone_action, StickFilter, ZoneAction};
use crate::combos::ComboPlayer;
use crate::gyro::GyroProcessor;
use crate::layers::{LayerStack, ShortcutDetector, SlotHotkeyDetector};
use crate::profile::{Action, Profile};
use crate::radial::sector_from_stick;
use crate::stick_mouse::{MouseToStickProcessor, StickToMouseProcessor};
use flydigi_proto::state::parse_button;
use flydigi_proto::Buttons;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::events::{
    intern_code, press_held, release_held, HeldMap, InternTable, KeyEvent, MouseEvent, Owner,
};
use super::N;

/// Open radial menu: name, source button index in ALL_BUTTONS,
/// selected sector (None — the stick is in the deadzone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RadialSource {
    Button(usize),
    Zone(usize, usize),
    Binding(usize, usize),
}

#[derive(Debug, Clone)]
pub(crate) struct RadialOpen {
    pub(crate) menu: String,
    pub(crate) source: RadialSource,
    pub(crate) selected: Option<usize>,
}

/// Pulse of the selected sector's action: the target (`key:`/`button:`/`mouse:`)
/// is held until `until`, then released.
#[derive(Debug, Clone)]
pub(crate) struct RadialPulse {
    pub(crate) target: String,
    pub(crate) until: u64,
}

/// Execution state of one action source (the button's main action
/// or an activator binding): each source has its own Turbo/Toggle
/// so multiple actions of one button do not share latches.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ActionExecState {
    pub(crate) toggle_latched: bool,
    pub(crate) turbo_on: bool,
    pub(crate) turbo_last_flip: u64,
    pub(crate) turbo_blocked: bool,
}

/// State of one additional activator binding.
#[derive(Debug, Default)]
pub(crate) struct BindingState {
    pub(crate) detector: Option<Activator>,
    pub(crate) pulse_until: u64,
    pub(crate) prev_effective: bool,
    pub(crate) exec: ActionExecState,
}

/// Action execution context: all mutable engine fields in one bundle
/// so the executor can be a free function (the button loop holds
/// a borrow of the layer from the profile).
pub(crate) struct ActionExecCtx<'a> {
    pub(crate) profile: &'a Profile,
    pub(crate) out_buttons: &'a mut Buttons,
    pub(crate) key_owners: &'a mut HeldMap,
    pub(crate) mouse_owners: &'a mut HeldMap,
    pub(crate) key_events: &'a mut Vec<KeyEvent>,
    pub(crate) mouse_events: &'a mut Vec<MouseEvent>,
    pub(crate) intern: &'a mut InternTable,
    pub(crate) combo_players: &'a mut Vec<Option<ComboPlayer>>,
    pub(crate) radial: &'a mut Option<RadialOpen>,
    pub(crate) gyro_master_on: &'a mut Option<bool>,
    pub(crate) radial_fire: &'a mut bool,
}

#[derive(Debug)]
pub struct Engine {
    pub(crate) profile: Profile,
    pub(crate) prev_buttons: Buttons,
    pub(crate) prev_layer: Arc<str>,
    pub(crate) toggle_latched: [bool; N],
    pub(crate) turbo_on: [bool; N],
    pub(crate) turbo_last_flip: [u64; N],
    pub(crate) activators: [Option<Activator>; N],
    /// State of additional activator bindings:
    /// (layer index, binding index within the layer) -> detector/pulse/execution.
    pub(crate) binding_states: HashMap<(usize, usize), BindingState>,
    pub(crate) pulse_until: [u64; N],
    pub(crate) prev_effective: [bool; N],
    pub(crate) key_owners: HeldMap,
    pub(crate) mouse_owners: HeldMap,
    pub(crate) intern: InternTable,
    pub(crate) layer_stack: LayerStack,
    pub(crate) shortcut_detector: ShortcutDetector,
    pub(crate) slot_detector: SlotHotkeyDetector,
    pub(crate) combo_players: Vec<Option<ComboPlayer>>,
    /// Analog overrides from combo macros: (combo owner,
    /// value). Stick — (x, y), trigger — u8. Applied on top of
    /// the processed input, reset when the combo owner stops.
    pub(crate) combo_stick: [Option<(usize, i16, i16)>; 2],
    pub(crate) combo_trigger: [Option<(usize, u8)>; 2],
    /// Turbo state of zone mappings: (zone_idx, map_idx) -> (on, last flip time).
    /// Timed repetition only via a Turbo assignment; the zone has no direct timer.
    pub(crate) zone_turbo: HashMap<(usize, usize), (bool, u64)>,
    /// Latches of zone Toggle mappings: (zone_idx, map_idx) -> on.
    /// Survive zone exits; release_held/set_profile reset them.
    pub(crate) zone_toggle: HashMap<(usize, usize), bool>,
    /// Pad buttons held by combo steps (`PressButton` without a paired
    /// `ReleaseButton`): (combo, flag). Applied every frame until
    /// the combo releases the button or finishes (audit 2026-12-10:
    /// the button used to live for one event frame and vanish on Pause).
    pub(crate) combo_held_buttons: Vec<(usize, Buttons)>,
    /// Rumble bindings on top of mappings: pattern players by canonical
    /// source button name (isolated from Action::Combo).
    pub(crate) rumble_players: BTreeMap<String, ComboPlayer>,
    /// Precomputation: whether the profile has rumble bindings — the hot path
    /// skips processing without allocations (like has_button_shift, P2-2).
    pub(crate) has_rumble_bindings: bool,
    /// Previous activity of zone mappings: (zone_idx, map_idx) -> active.
    /// Key/mouse zones work on entry/exit edges, not on the level:
    /// after `release_held` an active zone will not re-press the code by itself.
    pub(crate) zone_prev_active: HashMap<(usize, usize), bool>,
    /// Zone Turbo mappings suppressed by `release_held` until zone exit.
    pub(crate) zone_suppressed: std::collections::HashSet<(usize, usize)>,
    /// Turbo sources suppressed by `release_held` until physical release.
    pub(crate) turbo_blocked: [bool; N],
    /// The open radial menu and the selected sector's pulse (Phase 4b).
    pub(crate) radial: Option<RadialOpen>,
    pub(crate) radial_pulse: Option<RadialPulse>,
    pub(crate) gyro_processor: GyroProcessor,
    /// Gyro toggle state (Toggle mode): on/off.
    pub(crate) gyro_toggle_on: bool,
    /// Gyro master switch from a mapping (GyroToggle/GyroOn/GyroOff).
    /// None — no explicit override yet: gyro-aim follows
    /// the profile's gyro.enabled, and passthrough/virtual gyro into the
    /// output pad work as before. Some(true) — force both aim
    /// and output gyro on; Some(false) — turn everything off.
    pub(crate) gyro_master_on: Option<bool>,
    /// Whether the gyro activation button was held on the previous frame (edge for Toggle).
    pub(crate) prev_gyro_activation_held: bool,
    pub(crate) prev_now_ms: Option<u64>,
    pub(crate) stick_mouse_processor: StickToMouseProcessor,
    /// Per-stick jitter↔smooth filters (user request 2026-12-19): applied
    /// to the raw signal before deadzone/curve; reset on profile switch.
    pub(crate) stick_filters: [StickFilter; 2],
    pub(crate) mouse_stick_processor: MouseToStickProcessor,
    pub(crate) pending_mouse_delta: (i32, i32),
    /// Shift chain cache (audit 2026-12-13, P2-2): profiles without Shift
    /// do not build the chain at all; with button Shift the recomputation
    /// happens only when the button set changes; zone Shift depends on analog
    /// input and is recomputed every frame (such profiles are rare).
    pub(crate) has_button_shift: bool,
    pub(crate) has_zone_shift: bool,
    pub(crate) shift_cache_key: Buttons,
    pub(crate) shift_cache_valid: bool,
    pub(crate) shift_cache_path: Vec<Arc<str>>,
    pub(crate) shift_cache_current: usize,
    /// Zone hysteresis (P2-1): previous-frame zone activity by
    /// global zone index (LS/RS/LT/RT order).
    pub(crate) zone_hyst: Vec<bool>,
    /// Active layer name for EngineOutput: an Arc clone — no allocation.
    pub(crate) active_layer_name: Arc<str>,
}

/// Profile flags for the hot path: whether there is Shift among button
/// actions and among zone mappings. Recomputed only on a profile change.
pub(crate) fn profile_shift_flags(profile: &Profile) -> (bool, bool) {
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
pub(crate) fn profile_zone_count(profile: &Profile) -> usize {
    profile.analog.left_stick.zones.len()
        + profile.analog.right_stick.zones.len()
        + profile.analog.left_trigger.zones.len()
        + profile.analog.right_trigger.zones.len()
}

/// Whether the profile has any rumble bindings — button (`Layer.rumble`) or
/// zone (`rumble:<pattern>` mappings, owner request 2026-12-21). Precomputed
/// on profile change: the hot path skips the rumble stage entirely when false.
pub(crate) fn profile_has_rumble(profile: &Profile) -> bool {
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
pub(crate) fn filter_to_i16(v: f32) -> i16 {
    (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

/// Execute one source action (the button's main one or an activator
/// binding) at the effective press eff_pressed (accounting for the
/// activator pulse at the caller). `owner`/`radial_source` distinguish
/// sources of the same codes and radial menus of different sources.
#[allow(clippy::too_many_arguments)]
pub(crate) fn execute_action(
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
                press_held(
                    ctx.key_owners,
                    intern_code(ctx.intern, code),
                    owner,
                    ctx.key_events,
                );
            } else if !eff_pressed && eff_was {
                release_held(
                    ctx.key_owners,
                    intern_code(ctx.intern, code),
                    owner,
                    ctx.key_events,
                );
            }
        }
        Action::MouseButton { button } => {
            if eff_pressed && !eff_was {
                press_held(
                    ctx.mouse_owners,
                    intern_code(ctx.intern, button),
                    owner,
                    ctx.mouse_events,
                );
            } else if !eff_pressed && eff_was {
                release_held(
                    ctx.mouse_owners,
                    intern_code(ctx.intern, button),
                    owner,
                    ctx.mouse_events,
                );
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
                        release_held(
                            ctx.key_owners,
                            intern_code(ctx.intern, code),
                            owner,
                            ctx.key_events,
                        );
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
                        press_held(
                            ctx.key_owners,
                            intern_code(ctx.intern, code),
                            owner,
                            ctx.key_events,
                        );
                    }
                } else if code.starts_with("KEY_") {
                    release_held(
                        ctx.key_owners,
                        intern_code(ctx.intern, code),
                        owner,
                        ctx.key_events,
                    );
                }
            } else if !state.turbo_blocked {
                if code.starts_with("KEY_") {
                    release_held(
                        ctx.key_owners,
                        intern_code(ctx.intern, code),
                        owner,
                        ctx.key_events,
                    );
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
                        press_held(
                            ctx.key_owners,
                            intern_code(ctx.intern, code),
                            owner,
                            ctx.key_events,
                        );
                    } else {
                        release_held(
                            ctx.key_owners,
                            intern_code(ctx.intern, code),
                            owner,
                            ctx.key_events,
                        );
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
                        press_held(
                            ctx.key_owners,
                            intern_code(ctx.intern, code),
                            owner,
                            ctx.key_events,
                        );
                    } else if !eff_pressed && eff_was {
                        release_held(
                            ctx.key_owners,
                            intern_code(ctx.intern, code),
                            owner,
                            ctx.key_events,
                        );
                    }
                } else if let Some(code) = t.strip_prefix("button:") {
                    if eff_pressed {
                        if let Some(flag) = parse_button(code) {
                            ctx.out_buttons.insert(flag);
                        }
                    }
                } else if let Some(btn) = t.strip_prefix("mouse:") {
                    if eff_pressed && !eff_was {
                        press_held(
                            ctx.mouse_owners,
                            intern_code(ctx.intern, btn),
                            owner,
                            ctx.mouse_events,
                        );
                    } else if !eff_pressed && eff_was {
                        release_held(
                            ctx.mouse_owners,
                            intern_code(ctx.intern, btn),
                            owner,
                            ctx.mouse_events,
                        );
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
