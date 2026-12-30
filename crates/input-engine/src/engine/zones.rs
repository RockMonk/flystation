//! Stick/trigger zones: hold, chord, turbo, toggle, chord, radial and
//! rumble mappings evaluated on zone entry/exit edges.

use crate::analog::{parse_zone_action, parse_zone_target, ZoneAction};
use crate::combos::{ComboEvent, ComboPlayer};
use crate::radial::sector_from_stick;
use flydigi_proto::state::parse_button;
use flydigi_proto::Buttons;
use flydigi_proto::DeviceState;

use super::action::{Engine, RadialOpen, RadialSource};
use super::events::{
    apply_zone_hold_target, intern_code, press_held, release_held, KeyEvent, MouseEvent, Owner,
    RumbleEvent,
};

impl Engine {
    /// Evaluate all stick/trigger zones for this frame. Returns whether a
    /// radial menu opened from a zone exited and must fire its pulse.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn process_zones(
        &mut self,
        input: &DeviceState,
        now_ms: u64,
        mags: &[f32; 4],
        stick_xy: &[(f32, f32); 4],
        out_buttons: &mut Buttons,
        key_events: &mut Vec<KeyEvent>,
        mouse_events: &mut Vec<MouseEvent>,
        rumble_events: &mut Vec<RumbleEvent>,
    ) -> bool {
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
                let active = self.zone_active_now(zone_idx, src, zone, mags, stick_xy);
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
                            out_buttons,
                            &mut self.key_owners,
                            &mut self.mouse_owners,
                            key_events,
                            mouse_events,
                            &mut self.intern,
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
                                        let code = intern_code(&mut self.intern, target.code);
                                        if on {
                                            press_held(
                                                &mut self.key_owners,
                                                code,
                                                owner,
                                                key_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.key_owners,
                                                code,
                                                owner,
                                                key_events,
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
                                        let code = intern_code(&mut self.intern, target.code);
                                        if on {
                                            press_held(
                                                &mut self.mouse_owners,
                                                code,
                                                owner,
                                                mouse_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.mouse_owners,
                                                code,
                                                owner,
                                                mouse_events,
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
                                        let code = intern_code(&mut self.intern, target.code);
                                        if on {
                                            press_held(
                                                &mut self.key_owners,
                                                code,
                                                owner,
                                                key_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.key_owners,
                                                code,
                                                owner,
                                                key_events,
                                            );
                                        }
                                    }
                                    "mouse" => {
                                        let code = intern_code(&mut self.intern, target.code);
                                        if on {
                                            press_held(
                                                &mut self.mouse_owners,
                                                code,
                                                owner,
                                                mouse_events,
                                            );
                                        } else {
                                            release_held(
                                                &mut self.mouse_owners,
                                                code,
                                                owner,
                                                mouse_events,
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
                                        out_buttons,
                                        &mut self.key_owners,
                                        &mut self.mouse_owners,
                                        key_events,
                                        mouse_events,
                                        &mut self.intern,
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
        zone_radial_fire
    }

    /// Whether a zone is active this frame, using hysteresis when it was
    /// already active on the previous frame.
    pub(crate) fn zone_active_now(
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
    /// Active zone Shift target for this frame: the last matching
    /// Shift mapping in LS -> RS -> LT -> RT order wins. Activity uses
    /// the previous frame's hysteresis, like the main zone loop.
    /// Returns the layer index (Copy, no borrow of the profile).
    pub(crate) fn zone_shift_target(
        &self,
        mags: &[f32; 4],
        stick_xy: &[(f32, f32); 4],
    ) -> Option<usize> {
        let zone_lists = [
            &self.profile.analog.left_stick.zones,
            &self.profile.analog.right_stick.zones,
            &self.profile.analog.left_trigger.zones,
            &self.profile.analog.right_trigger.zones,
        ];
        let mut target: Option<usize> = None;
        let mut zi = 0usize;
        for (src, zones) in zone_lists.iter().enumerate() {
            for zone in zones.iter() {
                let active = self.zone_active_now(zi, src, zone, mags, stick_xy);
                zi += 1;
                if !active {
                    continue;
                }
                for mapping in &zone.mappings {
                    if let Some(ZoneAction::Shift(layer)) = parse_zone_action(mapping) {
                        if let Some(pos) = self.profile.layers.iter().position(|l| l.name == layer)
                        {
                            target = Some(pos);
                        }
                    }
                }
            }
        }
        target
    }
}
