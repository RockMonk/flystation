//! Output event types and the owner-tracked held key/mouse machinery.

use crate::radial::RadialSnapshot;
use flydigi_proto::state::parse_button;
use flydigi_proto::{Buttons, DeviceState};
use smallvec::SmallVec;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    pub code: Arc<str>,
    pub pressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseEvent {
    pub button: Arc<str>,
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

#[derive(Debug, Clone, PartialEq, Default)]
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
pub(crate) enum Owner {
    Layer(usize),
    Zone(usize),
    Combo(usize),
    Radial,
    Binding(usize, usize),
}

/// Interned event codes: each distinct code is allocated once and then
/// shared by every press/release event (Arc clone, no allocation).
pub(crate) type InternTable = HashMap<Box<str>, Arc<str>>;

pub(crate) type HeldMap = HashMap<Arc<str>, SmallVec<[Owner; 2]>>;

/// Sink for the frame's ordered events: owners write press/release
/// directly into the output list at generation time (audit 2026-12-10, P1:
/// separate pressed/released lists lost the mutual order —
/// `[press, release]` with a live owner killed the code until re-entry).
pub(crate) trait HeldEvent {
    fn push_press(&mut self, code: Arc<str>);
    fn push_release(&mut self, code: Arc<str>);
}

impl HeldEvent for Vec<KeyEvent> {
    fn push_press(&mut self, code: Arc<str>) {
        self.push(KeyEvent {
            code,
            pressed: true,
        });
    }
    fn push_release(&mut self, code: Arc<str>) {
        self.push(KeyEvent {
            code,
            pressed: false,
        });
    }
}

impl HeldEvent for Vec<MouseEvent> {
    fn push_press(&mut self, code: Arc<str>) {
        self.push(MouseEvent {
            button: code,
            pressed: true,
        });
    }
    fn push_release(&mut self, code: Arc<str>) {
        self.push(MouseEvent {
            button: code,
            pressed: false,
        });
    }
}

/// Press a code on behalf of an owner; a press event only if nobody
/// held the code before. Lookup without allocations in steady state.
pub(crate) fn press_held(
    owners: &mut HeldMap,
    code: Arc<str>,
    owner: Owner,
    events: &mut impl HeldEvent,
) {
    if let Some(set) = owners.get_mut(&*code) {
        if !set.contains(&owner) {
            set.push(owner);
            if set.len() == 1 {
                events.push_press(code);
            }
        }
    } else {
        let mut set = SmallVec::new();
        set.push(owner);
        owners.insert(code.clone(), set);
        events.push_press(code);
    }
}

/// Release a code on behalf of an owner; a release event only when
/// no owners remain.
pub(crate) fn release_held(
    owners: &mut HeldMap,
    code: Arc<str>,
    owner: Owner,
    events: &mut impl HeldEvent,
) {
    if let Some(set) = owners.get_mut(&*code) {
        if let Some(pos) = set.iter().position(|o| *o == owner) {
            set.swap_remove(pos);
            if set.is_empty() {
                owners.remove(&*code);
                events.push_release(code);
            }
        }
    }
}

/// Release all codes of a specific owner (end of a combo, radial pulse).
pub(crate) fn release_owner(owners: &mut HeldMap, owner: Owner, events: &mut impl HeldEvent) {
    owners.retain(|code, set| {
        if let Some(pos) = set.iter().position(|o| *o == owner) {
            set.swap_remove(pos);
            if set.is_empty() {
                events.push_release(code.clone());
                return false;
            }
        }
        true
    });
}

/// Release all layer codes of any source (layer change).
pub(crate) fn release_layer_owners(owners: &mut HeldMap, events: &mut impl HeldEvent) {
    owners.retain(|code, set| {
        set.retain(|o| !matches!(o, Owner::Layer(_)));
        if set.is_empty() {
            events.push_release(code.clone());
            return false;
        }
        true
    });
}

/// Release everything (profile change): the caller sends these releases to the PAL.
pub(crate) fn drain_held(owners: &mut HeldMap, events: &mut impl HeldEvent) {
    for (code, set) in owners.drain() {
        if !set.is_empty() {
            events.push_release(code);
        }
    }
}

/// Apply a zone hold target (Hold or a single Chord target): keys and
/// mouse on the zone edges, pad buttons per frame into out_buttons while
/// the zone is active.
#[allow(clippy::too_many_arguments)] // all zone frame parameters in one helper
pub(crate) fn apply_zone_hold_target(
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
    intern: &mut InternTable,
) {
    match kind {
        "key" => {
            if entered {
                press_held(key_owners, intern_code(intern, code), owner, key_events);
            } else if exited {
                release_held(key_owners, intern_code(intern, code), owner, key_events);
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
                press_held(mouse_owners, intern_code(intern, code), owner, mouse_events);
            } else if exited {
                release_held(mouse_owners, intern_code(intern, code), owner, mouse_events);
            }
        }
        _ => {}
    }
}

/// Look up (or allocate once) the interned `Arc<str>` for a code.
pub(crate) fn intern_code(intern: &mut InternTable, code: &str) -> Arc<str> {
    if let Some(arc) = intern.get(code) {
        arc.clone()
    } else {
        let arc: Arc<str> = Arc::from(code);
        intern.insert(Box::from(code), arc.clone());
        arc
    }
}
