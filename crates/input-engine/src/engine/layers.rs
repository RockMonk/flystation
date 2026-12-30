//! Shift-layer resolution: walk the Shift chain from the base layer
//! (cached by button set) and activate the resulting layer.

use crate::profile::Action;
use flydigi_proto::DeviceState;

use super::action::Engine;
use super::events::{
    intern_code, release_layer_owners, release_owner, KeyEvent, MouseEvent, Owner,
};
use super::parse_button;
use super::N;

impl Engine {
    /// Walk the Shift chain from the base layer and activate the
    /// resulting layer. Button Shift is cached by the button set
    /// (recomputed only on change); zone Shift depends on analog
    /// input and is applied on top of the button chain every frame.
    pub(crate) fn resolve_shifted_layer(
        &mut self,
        input: &DeviceState,
        zone_shift_target: Option<usize>,
    ) {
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
                        .push(intern_code(&mut self.intern, &self.profile.layers[0].name));
                    loop {
                        let next: Option<&str> = {
                            let current = &self.shift_cache_path[self.shift_cache_current];
                            self.profile
                                .layers
                                .iter()
                                .find(|l| l.name == **current)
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
                            Some(target)
                                if !self.shift_cache_path.iter().any(|s| s.as_ref() == target) =>
                            {
                                self.shift_cache_path
                                    .push(intern_code(&mut self.intern, target));
                                self.shift_cache_current = self.shift_cache_path.len() - 1;
                            }
                            _ => break,
                        }
                    }
                }
                // Zone Shift on top of the button chain: the target layer is active
                // while the input is in the zone (target = base means return to base).
                if let Some(target_idx) = zone_shift_target {
                    let target = &self.profile.layers[target_idx].name;
                    if let Some(pos) = self
                        .shift_cache_path
                        .iter()
                        .position(|s| s.as_ref() == target)
                    {
                        self.shift_cache_current = pos;
                    } else if !self.shift_cache_path.is_empty() {
                        self.shift_cache_path
                            .push(intern_code(&mut self.intern, target));
                        self.shift_cache_current = self.shift_cache_path.len() - 1;
                    }
                }
                self.shift_cache_key = input.buttons;
                self.shift_cache_valid = true;
            }
            // Activation from the cache: allocate only on an actual layer change.
            if let Some(current) = self.shift_cache_path.get(self.shift_cache_current) {
                if current != &self.shift_cache_path[0] {
                    if self.layer_stack.shifted() != Some(&**current) {
                        self.layer_stack.activate_shift(current.clone());
                    }
                } else {
                    self.layer_stack.clear();
                }
            }
        } else if self.layer_stack.shifted().is_some() {
            self.layer_stack.clear();
        }
    }
    /// Handle a layer change: release everything held by the old layer's
    /// remap (the source may not be mapped in the new layer, and the
    /// edge release would never reach it) and reset per-layer state.
    /// Returns whether the layer changed.
    pub(crate) fn handle_layer_change(
        &mut self,
        key_events: &mut Vec<KeyEvent>,
        mouse_events: &mut Vec<MouseEvent>,
    ) -> bool {
        let active_name = self.layer_stack.current();
        if active_name != &*self.prev_layer {
            release_layer_owners(&mut self.key_owners, key_events);
            release_layer_owners(&mut self.mouse_owners, mouse_events);
            release_owner(&mut self.key_owners, Owner::Radial, key_events);
            release_owner(&mut self.mouse_owners, Owner::Radial, mouse_events);
            self.radial = None;
            self.radial_pulse = None;
            self.toggle_latched = [false; N];
            self.turbo_on = [false; N];
            self.turbo_last_flip = [0; N];
            self.pulse_until = [0; N];
            self.prev_effective = [false; N];
            self.binding_states.clear();
            self.active_layer_name = intern_code(&mut self.intern, active_name);
            self.prev_layer = self.active_layer_name.clone();
            return true;
        }
        false
    }
}
