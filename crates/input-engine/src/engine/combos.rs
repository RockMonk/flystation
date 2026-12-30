//! Combo macros: players are updated every frame and their events are
//! applied on top of the regular remap.

use crate::combos::ComboEvent;
use flydigi_proto::state::parse_button;
use flydigi_proto::Buttons;

use flydigi_proto::DeviceState;

use super::action::Engine;
use super::events::{
    intern_code, press_held, release_held, release_owner, KeyEvent, MouseEvent, Owner, RumbleEvent,
};

impl Engine {
    /// Update all combo players for this frame and apply their events
    /// (pad buttons, keys, mouse, analog overrides, rumble) on top of
    /// the regular remap.
    pub(crate) fn process_combos(
        &mut self,
        now_ms: u64,
        out_buttons: &mut Buttons,
        key_events: &mut Vec<KeyEvent>,
        mouse_events: &mut Vec<MouseEvent>,
        rumble_events: &mut Vec<RumbleEvent>,
    ) {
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
                        let code = intern_code(&mut self.intern, &code);
                        press_held(&mut self.key_owners, code, Owner::Combo(idx), key_events);
                    }
                    ComboEvent::ReleaseKey { code } => {
                        let code = intern_code(&mut self.intern, &code);
                        release_held(&mut self.key_owners, code, Owner::Combo(idx), key_events);
                    }
                    ComboEvent::PressMouse { button } => {
                        let button = intern_code(&mut self.intern, &button);
                        press_held(
                            &mut self.mouse_owners,
                            button,
                            Owner::Combo(idx),
                            mouse_events,
                        );
                    }
                    ComboEvent::ReleaseMouse { button } => {
                        let button = intern_code(&mut self.intern, &button);
                        release_held(
                            &mut self.mouse_owners,
                            button,
                            Owner::Combo(idx),
                            mouse_events,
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
                release_owner(&mut self.key_owners, Owner::Combo(idx), key_events);
                release_owner(&mut self.mouse_owners, Owner::Combo(idx), mouse_events);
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
    }

    /// Combo macro analog overrides on top of the input.
    pub(crate) fn apply_combo_analog_overrides(&mut self, pad: &mut DeviceState) {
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
    }
}
