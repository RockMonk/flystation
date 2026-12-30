//! Radial menus: sector pulse and firing the selected sector.

use crate::combos::ComboPlayer;
use crate::radial::RADIAL_PULSE_MS;
use flydigi_proto::state::parse_button;
use flydigi_proto::Buttons;

use super::action::{Engine, RadialPulse};
use super::events::{intern_code, press_held, release_owner, KeyEvent, MouseEvent, Owner};

impl Engine {
    /// Apply the frame's radial sector pulse: the target is held until
    /// the deadline, then released by the Radial owner.
    pub(crate) fn apply_radial_pulse(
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
                        let code = intern_code(&mut self.intern, code);
                        press_held(&mut self.key_owners, code, Owner::Radial, key_events)
                    }
                    Some(("mouse", button)) => {
                        let button = intern_code(&mut self.intern, button);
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
    pub(crate) fn fire_radial(&mut self, now_ms: u64) {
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
}
