use super::*;

pub(crate) fn update_analog(state: &mut FlyStation, msg: AnalogMessage) -> Task<Message> {
    let control = state.analog_control;
    match msg {
        AnalogMessage::Ignore => Task::none(),
        AnalogMessage::ToggleZones => {
            state.zones_open = !state.zones_open;
            Task::none()
        }
        AnalogMessage::SelectControl(c) => {
            state.analog_control = c;
            Task::none()
        }
        AnalogMessage::DeadzoneChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                // The inner handle stays below the outer one (min gap 0.01).
                let outer = analog::outer_deadzone_of(p, control);
                *analog::deadzone_mut(p, control) = v
                    .clamp(0.0, 0.9)
                    .min((outer - crate::widgets::range_slider::MIN_GAP).max(0.0));
            });
            Task::none()
        }
        AnalogMessage::OuterDeadzoneChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                let inner = analog::deadzone_of(p, control);
                *analog::outer_deadzone_mut(p, control) = v
                    .clamp(0.0, 1.0)
                    .max((inner + crate::widgets::range_slider::MIN_GAP).min(1.0));
            });
            Task::none()
        }
        AnalogMessage::StickFilteringChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(f) = analog::filtering_mut(p, control) {
                    *f = v.clamp(-1.0, 1.0);
                }
            });
            Task::none()
        }
        AnalogMessage::ApplyCurvePreset(preset) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                let curve = analog::curve_mut(p, control);
                *curve = preset.to_curve(curve);
            });
            Task::none()
        }
        AnalogMessage::ExponentChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Curve::Exponential { exponent } = analog::curve_mut(p, control) {
                    *exponent = v.clamp(0.1, 5.0);
                }
            });
            Task::none()
        }
        AnalogMessage::CustomPointChanged(i, v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Curve::Custom { points } = analog::curve_mut(p, control) {
                    // The endpoints (0,0) and (1,1) are fixed — only interior points move.
                    if i > 0 && i < points.len().saturating_sub(1) {
                        points[i].1 = v.clamp(0.0, 1.0);
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::InvertX(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| match control {
                AnalogControl::LeftStick => p.analog.left_stick.invert_x = v,
                AnalogControl::RightStick => p.analog.right_stick.invert_x = v,
                _ => {}
            });
            Task::none()
        }
        AnalogMessage::InvertY(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| match control {
                AnalogControl::LeftStick => p.analog.left_stick.invert_y = v,
                AnalogControl::RightStick => p.analog.right_stick.invert_y = v,
                _ => {}
            });
            Task::none()
        }
        AnalogMessage::StickMouseEnabled(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.enabled = v;
                }
            });
            Task::none()
        }
        AnalogMessage::StickMouseInvertX(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.invert_x = v;
                }
            });
            Task::none()
        }
        AnalogMessage::StickMouseInvertY(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.invert_y = v;
                }
            });
            Task::none()
        }
        AnalogMessage::StickMouseSensitivityX(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.sensitivity_x = v.clamp(0.0, 10000.0);
                }
            });
            Task::none()
        }
        AnalogMessage::StickMouseSensitivityY(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.sensitivity_y = v.clamp(0.0, 10000.0);
                }
            });
            Task::none()
        }
        AnalogMessage::StickMouseDeadzone(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.deadzone = v.clamp(0.0, 0.9);
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneNameChanged(idx, s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    zone.name = s;
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneMinChanged(idx, v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    zone.min = v.clamp(0.0, 0.99);
                    if zone.min >= zone.max {
                        zone.max = (zone.min + 0.05).min(1.0);
                        if zone.min >= zone.max {
                            zone.min = (zone.max - 0.05).max(0.0);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneMaxChanged(idx, v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    zone.max = v.clamp(0.01, 1.0);
                    if zone.max <= zone.min {
                        zone.min = (zone.max - 0.05).max(0.0);
                        if zone.max <= zone.min {
                            zone.max = (zone.min + 0.05).min(1.0);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneDirectionChanged(idx, dir) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    zone.direction = dir;
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneMappingKindChanged(idx, mi, kind) => {
            // Macro and Radial cannot be selected without a single combo/menu —
            // a toast, as in the button inspector (otherwise an invalid reference).
            let has_combos = state
                .draft
                .as_ref()
                .map(|d| !d.current().combos.is_empty())
                .unwrap_or(false);
            let has_menus = state
                .draft
                .as_ref()
                .map(|d| !d.current().radial_menus.is_empty())
                .unwrap_or(false);
            if kind == analog::ZoneMappingKind::Combo && !has_combos {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "в профиле нет макросов — сначала создайте макрос в панели «Макросы»",
                        "the profile has no macros — create a macro in the “Macros” panel first",
                    )
                    .into(),
                );
                return Task::none();
            }
            if kind == analog::ZoneMappingKind::Radial && !has_menus {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "в профиле нет radial-меню — сначала создайте его в панели Radial",
                        "the profile has no radial menu — create one in the Radial panel first",
                    )
                    .into(),
                );
                return Task::none();
            }
            // Zone rumble (owner request 2026-12-21): needs at least one
            // pattern — profile-local or in the global library.
            let has_patterns = state
                .draft
                .as_ref()
                .map(|d| !d.current().rumble_patterns.is_empty())
                .unwrap_or(false)
                || !state.rumble_lib.is_empty();
            if kind == analog::ZoneMappingKind::Rumble && !has_patterns {
                push_toast(
                    state,
                    crate::i18n::tr("нет вибро-паттернов — сначала создайте паттерн в разделе «Паттерны вибрации»", "no rumble patterns — create a pattern in “Rumble patterns” first")
                        .into(),
                );
                return Task::none();
            }
            let lib_first_pattern = state
                .rumble_lib
                .first()
                .map(|p| p.name.clone())
                .unwrap_or_default();
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                // Default names — before borrowing the zone.
                let first_combo = p.combos.first().map(|c| c.name.clone()).unwrap_or_default();
                let first_menu = p
                    .radial_menus
                    .first()
                    .map(|m| m.name.clone())
                    .unwrap_or_default();
                let first_pattern = p
                    .rumble_patterns
                    .first()
                    .map(|x| x.name.clone())
                    .unwrap_or_else(|| lib_first_pattern.clone());
                let shift_target = p
                    .layers
                    .iter()
                    .find(|l| l.name != layer_name)
                    .map(|l| l.name.clone())
                    .or_else(|| p.layers.first().map(|l| l.name.clone()))
                    .unwrap_or_default();
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let old = analog::parse_zone_mapping_full(m);
                        // Target/rate are preserved between modes where
                        // it makes sense (like SetActionKind for buttons).
                        let (old_inner, old_code, old_rate) = match &old {
                            analog::ParsedZoneMapping::Single { kind: k, code } => {
                                (Some(*k), code.to_string(), None)
                            }
                            analog::ParsedZoneMapping::Turbo {
                                rate_hz,
                                inner,
                                code,
                            } => (Some(*inner), code.to_string(), Some(*rate_hz)),
                            analog::ParsedZoneMapping::Toggle { inner, code } => {
                                (Some(*inner), code.to_string(), None)
                            }
                            _ => (None, String::new(), None),
                        };
                        let preserved_code = if old_inner.is_some() {
                            old_code.clone()
                        } else {
                            analog::ZoneMappingKind::Key.default_code().to_string()
                        };
                        let preserved_inner = old_inner.unwrap_or(analog::ZoneMappingKind::Key);
                        *m = match kind {
                            analog::ZoneMappingKind::Key
                            | analog::ZoneMappingKind::Button
                            | analog::ZoneMappingKind::Mouse => {
                                let code = if old_inner == Some(kind) {
                                    old_code.clone()
                                } else {
                                    kind.default_code().to_string()
                                };
                                analog::build_zone_mapping(kind, &code)
                            }
                            analog::ZoneMappingKind::Turbo => analog::build_turbo_mapping(
                                old_rate.unwrap_or(10),
                                preserved_inner,
                                &preserved_code,
                            ),
                            analog::ZoneMappingKind::Toggle => {
                                analog::build_toggle_mapping(preserved_inner, &preserved_code)
                            }
                            analog::ZoneMappingKind::Chord => {
                                if matches!(old, analog::ParsedZoneMapping::Chord(_)) {
                                    m.clone()
                                } else {
                                    analog::build_chord_mapping(&[
                                        (analog::ZoneMappingKind::Key, "KEY_LEFTCTRL".to_string()),
                                        (analog::ZoneMappingKind::Key, "KEY_C".to_string()),
                                    ])
                                }
                            }
                            analog::ZoneMappingKind::Combo => {
                                analog::build_zone_mapping(kind, &first_combo)
                            }
                            analog::ZoneMappingKind::Shift => {
                                analog::build_zone_mapping(kind, &shift_target)
                            }
                            analog::ZoneMappingKind::Radial => {
                                analog::build_zone_mapping(kind, &first_menu)
                            }
                            analog::ZoneMappingKind::Rumble => {
                                analog::build_zone_mapping(kind, &first_pattern)
                            }
                            analog::ZoneMappingKind::GyroToggle
                            | analog::ZoneMappingKind::GyroOn
                            | analog::ZoneMappingKind::GyroOff => {
                                analog::build_zone_mapping(kind, "")
                            }
                        };
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneMappingTargetChanged(idx, mi, code) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let parsed = analog::parse_zone_mapping_full(m);
                        *m = match parsed {
                            analog::ParsedZoneMapping::Single { kind, .. } => {
                                analog::build_zone_mapping(kind, &code)
                            }
                            analog::ParsedZoneMapping::Turbo { rate_hz, inner, .. } => {
                                analog::build_turbo_mapping(rate_hz, inner, &code)
                            }
                            analog::ParsedZoneMapping::Toggle { inner, .. } => {
                                analog::build_toggle_mapping(inner, &code)
                            }
                            analog::ParsedZoneMapping::Named { kind, .. } => {
                                analog::build_zone_mapping(kind, &code)
                            }
                            analog::ParsedZoneMapping::Gyro(kind) => {
                                analog::build_zone_mapping(kind, "")
                            }
                            analog::ParsedZoneMapping::Chord(targets) => {
                                analog::build_chord_mapping(&targets)
                            }
                        };
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneMappingSubKindChanged(idx, mi, inner_kind) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let parsed = analog::parse_zone_mapping_full(m);
                        *m = match parsed {
                            analog::ParsedZoneMapping::Turbo {
                                rate_hz,
                                inner: old_inner,
                                code,
                            } => {
                                let new_code = if old_inner == inner_kind {
                                    code.to_string()
                                } else {
                                    inner_kind.default_code().to_string()
                                };
                                analog::build_turbo_mapping(rate_hz, inner_kind, &new_code)
                            }
                            analog::ParsedZoneMapping::Toggle {
                                inner: old_inner,
                                code,
                            } => {
                                let new_code = if old_inner == inner_kind {
                                    code.to_string()
                                } else {
                                    inner_kind.default_code().to_string()
                                };
                                analog::build_toggle_mapping(inner_kind, &new_code)
                            }
                            _ => m.clone(),
                        };
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneTurboRateChanged(idx, mi, value) => {
            let rate_hz = (value as u32).clamp(1, 50);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        if let analog::ParsedZoneMapping::Turbo { inner, code, .. } =
                            analog::parse_zone_mapping_full(m)
                        {
                            *m = analog::build_turbo_mapping(rate_hz, inner, code);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneChordTargetKindChanged(idx, mi, ti, kind) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let mut targets = analog::chord_targets_of(m);
                        if ti < targets.len() {
                            let code = if targets[ti].0 == kind {
                                targets[ti].1.clone()
                            } else {
                                kind.default_code().to_string()
                            };
                            targets[ti] = (kind, code);
                            *m = analog::build_chord_mapping(&targets);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneChordTargetChanged(idx, mi, ti, code) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let mut targets = analog::chord_targets_of(m);
                        if ti < targets.len() {
                            targets[ti].1 = code;
                            *m = analog::build_chord_mapping(&targets);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneAddChordTarget(idx, mi) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let mut targets = analog::chord_targets_of(m);
                        if targets.len() < input_engine::profile::MAX_CHORD_TARGETS {
                            targets.push((analog::ZoneMappingKind::Key, "KEY_A".to_string()));
                            *m = analog::build_chord_mapping(&targets);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneDeleteChordTarget(idx, mi, ti) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let mut targets = analog::chord_targets_of(m);
                        if ti < targets.len() {
                            targets.remove(ti);
                            *m = analog::build_chord_mapping(&targets);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::AddZoneMapping(idx) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if zone.mappings.len() < input_engine::analog::MAX_ZONE_MAPPINGS {
                        zone.mappings.push(analog::build_zone_mapping(
                            analog::ZoneMappingKind::Key,
                            "KEY_A",
                        ));
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::DeleteZoneMapping(idx, mi) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if mi < zone.mappings.len() {
                        zone.mappings.remove(mi);
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::AddZone => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                let zones = analog::zones_mut(p, control);
                let mut n = zones.len() + 1;
                let mut name = format!("zone{n}");
                while zones.iter().any(|z| z.name == name) {
                    n += 1;
                    name = format!("zone{n}");
                }
                zones.push(input_engine::analog::AnalogZone {
                    name,
                    min: 0.25,
                    max: 0.75,
                    mappings: Vec::new(),
                    direction: input_engine::analog::ZoneDirection::Any,
                });
            });
            Task::none()
        }
        AnalogMessage::DeleteZone(idx) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                let zones = analog::zones_mut(p, control);
                if idx < zones.len() {
                    zones.remove(idx);
                }
            });
            Task::none()
        }
        AnalogMessage::GyroTarget(target) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.target = target);
            Task::none()
        }
        AnalogMessage::GyroActivationMode(mode) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.activation_mode = mode);
            Task::none()
        }
        AnalogMessage::GyroActivationChanged(s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                let trimmed = s.trim().to_string();
                p.gyro.activation_button = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
            });
            Task::none()
        }
        AnalogMessage::GyroActivationInvert(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.activation_invert = v);
            Task::none()
        }
        AnalogMessage::GyroFullScaleChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.stick_full_scale_dps = v.clamp(10.0, 5000.0));
            Task::none()
        }
        AnalogMessage::FlickEnabled(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.flick.enabled = v);
            Task::none()
        }
        AnalogMessage::FlickThresholdChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.flick.threshold_dps = v.clamp(10.0, 5000.0));
            Task::none()
        }
        AnalogMessage::FlickDurationChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.flick.duration_ms = (v as u64).min(5000));
            Task::none()
        }
        AnalogMessage::FlickCooldownChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.flick.cooldown_ms = (v as u64).min(10000));
            Task::none()
        }
        AnalogMessage::FlickMagnitudeChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.flick.magnitude = v.clamp(0.0, 1.0));
            Task::none()
        }
        AnalogMessage::VirtualEnabled(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.virtual_gyro.enabled = v);
            Task::none()
        }
        AnalogMessage::VirtualSource(source) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.virtual_gyro.source = source);
            Task::none()
        }
        AnalogMessage::VirtualScaleChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.virtual_gyro.scale_dps = v.clamp(1.0, 5000.0));
            Task::none()
        }
        AnalogMessage::VirtualInvertX(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.virtual_gyro.invert_x = v);
            Task::none()
        }
        AnalogMessage::VirtualInvertY(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.virtual_gyro.invert_y = v);
            Task::none()
        }
        AnalogMessage::NumberEditStarted(target) => start_number_edit(state, target),
        AnalogMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        AnalogMessage::SliderReleased => {
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            Task::none()
        }
        AnalogMessage::NumberSubmitted => {
            let task = submit_number_edit(state);
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            task
        }
    }
}
