use super::*;
use crate::profile::{Action, Layer};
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
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_R");
    let out = e.process(&state(Buttons::A), 10);
    assert_eq!(&*out.active_layer, "base");
    // Returning to base must release the key held in the aim layer:
    // in base button A is not mapped, the edge release would never reach it.
    assert_eq!(out.key_events.len(), 1);
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_R");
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
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_R");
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
    assert_eq!(batch.key_events[0].code.as_ref(), "KEY_R");
    assert!(!batch.key_events[0].pressed);
    assert_eq!(batch.mouse_events.len(), 1);
    assert_eq!(batch.mouse_events[0].button.as_ref(), "BTN_LEFT");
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
    assert_eq!(batch.key_events[0].code.as_ref(), "KEY_R");
    assert!(!batch.key_events[0].pressed);
    assert!(batch.mouse_events.is_empty());
    // The profile is not reset: physically releasing M1 produces no phantom
    // events, and a new press presses KEY_R again.
    let out = e.process(&state(Buttons::empty()), 16);
    assert!(out.key_events.is_empty());
    let out = e.process(&state(Buttons::M1), 32);
    assert_eq!(out.key_events.len(), 1);
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_R");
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
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_W");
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
    assert_eq!(out.key_events[1].code.as_ref(), "KEY_R");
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
            .any(|m| m.button.as_ref() == "BTN_LEFT" && m.pressed),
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
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_R");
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
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_2");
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
            .map(|k| k.code.to_string())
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
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_A");
    assert!(!out.key_events[0].pressed);
    let out = e.process(&state(Buttons::empty()), 150);
    assert_eq!(out.key_events.len(), 1);
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_R");
    assert!(!out.key_events[0].pressed);
    // A long press: main, then the Long binding's pulse.
    let out = e.process(&state(Buttons::M1), 200);
    assert_eq!(pressed_keys(&out), vec!["KEY_A".to_string()]);
    assert!(e.process(&state(Buttons::M1), 699).key_events.is_empty());
    let out = e.process(&state(Buttons::M1), 700);
    assert_eq!(pressed_keys(&out), vec!["KEY_T".to_string()]);
    let out = e.process(&state(Buttons::M1), 760);
    assert_eq!(out.key_events.len(), 1);
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_T");
    assert!(!out.key_events[0].pressed);
    let out = e.process(&state(Buttons::empty()), 800);
    assert_eq!(out.key_events.len(), 1);
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_A");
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
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_V");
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
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_1");
    assert!(out.key_events[0].pressed);
    let out = e.process(
        &state(Buttons::empty()),
        32 + crate::radial::RADIAL_PULSE_MS,
    );
    assert_eq!(out.key_events.len(), 1);
    assert_eq!(out.key_events[0].code.as_ref(), "KEY_1");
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
        .filter(|ev| ev.code.as_ref() == "KEY_R")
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
            .any(|ev| ev.code.as_ref() == "KEY_R" && ev.pressed),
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
        .any(|ev| ev.code.as_ref() == "KEY_R" && ev.pressed));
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
        .any(|ev| ev.code.as_ref() == "KEY_W" && ev.pressed));
    let out = e.process(&state(Buttons::A | Buttons::C), 16);
    assert_eq!(&*out.active_layer, "aim");
    let pressed: Vec<&str> = out
        .key_events
        .iter()
        .filter(|ev| ev.pressed)
        .map(|ev| &*ev.code)
        .collect();
    assert_eq!(pressed, vec!["KEY_X"]);
    assert!(out
        .key_events
        .iter()
        .any(|ev| ev.code.as_ref() == "KEY_W" && !ev.pressed));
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
        .any(|ev| ev.code.as_ref() == "KEY_R" && ev.pressed));
    assert!(out
        .key_events
        .iter()
        .any(|ev| ev.code.as_ref() == "KEY_W" && ev.pressed));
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
        .any(|ev| ev.code.as_ref() == "KEY_R" && ev.pressed));
    assert!(out
        .key_events
        .iter()
        .any(|ev| ev.code.as_ref() == "KEY_W" && ev.pressed));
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
        .any(|ev| ev.code.as_ref() == "KEY_R" && ev.pressed));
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
