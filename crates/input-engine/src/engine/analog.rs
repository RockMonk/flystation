//! Gyro and stick→mouse / mouse→stick processing for one frame.

use crate::gyro::{virtual_gyro, GyroActivationMode, GyroStickMerge};
use crate::stick_mouse::StickSide;
use flydigi_proto::state::parse_button;
use flydigi_proto::DeviceState;

use super::{filter_to_i16, Engine};

impl Engine {
    /// Gyro activation, gyro→stick, stick→mouse and mouse→stick for this
    /// frame. Returns the accumulated mouse movement.
    pub(crate) fn process_gyro(
        &mut self,
        input: &DeviceState,
        pad: &mut DeviceState,
        dt_ms: f32,
        now_ms: u64,
    ) -> (i32, i32) {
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
        mouse_move
    }
    /// Stick filtering + deadzone/curve and trigger processing for this
    /// frame. Returns the filtered (pre-deadzone) stick values used for
    /// zone magnitudes.
    pub(crate) fn process_sticks(
        &mut self,
        input: &DeviceState,
        dt_ms: f32,
        pad: &mut DeviceState,
    ) -> (i16, i16, i16, i16) {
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
        (flx_i, fly_i, frx_i, fry_i)
    }
}
