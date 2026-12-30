//! Rumble bindings: button/zone-triggered vibration patterns.

use crate::combos::{ComboEvent, ComboPlayer};
use crate::rumble::RumbleMode;
use flydigi_proto::state::{canonical_button_name, parse_button, Buttons};

use super::action::Engine;
use super::events::RumbleEvent;

impl Engine {
    pub(crate) fn process_rumble_bindings(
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
