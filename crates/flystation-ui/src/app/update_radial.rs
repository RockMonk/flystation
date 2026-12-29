use super::*;

pub(crate) fn update_radial(state: &mut FlyStation, msg: RadialMessage) -> Task<Message> {
    match msg {
        RadialMessage::Select(idx) => {
            state.radial_selected = Some(idx);
            Task::none()
        }
        RadialMessage::AddMenu => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            let mut new_idx = 0usize;
            draft.edit(|p| {
                let mut n = p.radial_menus.len() + 1;
                let mut name = format!("radial{n}");
                while p.radial_menus.iter().any(|m| m.name == name) {
                    n += 1;
                    name = format!("radial{n}");
                }
                new_idx = p.radial_menus.len();
                p.radial_menus.push(input_engine::profile::RadialMenu {
                    name,
                    sectors: vec![
                        input_engine::profile::RadialSector {
                            label: crate::i18n::tr("Вверх", "Up").into(),
                            target: "key:KEY_W".into(),
                        },
                        input_engine::profile::RadialSector {
                            label: crate::i18n::tr("Вправо", "Right").into(),
                            target: "key:KEY_D".into(),
                        },
                        input_engine::profile::RadialSector {
                            label: crate::i18n::tr("Вниз", "Down").into(),
                            target: "key:KEY_S".into(),
                        },
                        input_engine::profile::RadialSector {
                            label: crate::i18n::tr("Влево", "Left").into(),
                            target: "key:KEY_A".into(),
                        },
                    ],
                });
            });
            state.radial_selected = Some(new_idx);
            Task::none()
        }
        RadialMessage::Delete(idx) => {
            let Some((name, used)) = state.draft.as_ref().and_then(|d| {
                let p = d.current();
                let m = p.radial_menus.get(idx)?;
                let used = p
                    .layers
                    .iter()
                    .flat_map(|l| l.map.values())
                    .any(|a| matches!(a, Action::Radial { menu } if menu == &m.name));
                Some((m.name.clone(), used))
            }) else {
                return Task::none();
            };
            if used {
                push_toast(
                    state,
                    crate::tr_format!(
                        "radial-меню {name} используется в раскладке — сначала уберите действие Radial", "radial menu {name} is used in the layout — remove the Radial action first"
                    ),
                );
                return Task::none();
            }
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if idx < p.radial_menus.len() {
                        p.radial_menus.remove(idx);
                    }
                });
            }
            if state.radial_selected == Some(idx) {
                state.radial_selected = None;
            }
            Task::none()
        }
        RadialMessage::NameChanged(idx, s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(menu) = p.radial_menus.get_mut(idx) {
                    let old = menu.name.clone();
                    menu.name = s.clone();
                    for layer in &mut p.layers {
                        for action in layer.map.values_mut() {
                            if let Action::Radial { menu: m } = action {
                                if *m == old {
                                    *m = s.clone();
                                }
                            }
                        }
                    }
                }
            });
            Task::none()
        }
        RadialMessage::AddSector(idx) => {
            let full = state
                .draft
                .as_ref()
                .and_then(|d| d.current().radial_menus.get(idx))
                .map(|m| m.sectors.len() >= input_engine::profile::MAX_RADIAL_SECTORS)
                .unwrap_or(true);
            if full {
                push_toast(
                    state,
                    crate::tr_format!(
                        "секторов не больше {}",
                        "no more than {} sectors",
                        input_engine::profile::MAX_RADIAL_SECTORS
                    ),
                );
                return Task::none();
            }
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(m) = p.radial_menus.get_mut(idx) {
                        let n = m.sectors.len() + 1;
                        m.sectors.push(radial::default_sector(n));
                    }
                });
            }
            Task::none()
        }
        RadialMessage::DeleteSector(idx, j) => {
            let minimal = state
                .draft
                .as_ref()
                .and_then(|d| d.current().radial_menus.get(idx))
                .map(|m| m.sectors.len() <= input_engine::profile::MIN_RADIAL_SECTORS)
                .unwrap_or(true);
            if minimal {
                push_toast(
                    state,
                    crate::tr_format!(
                        "секторов не меньше {}",
                        "no fewer than {} sectors",
                        input_engine::profile::MIN_RADIAL_SECTORS
                    ),
                );
                return Task::none();
            }
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(m) = p.radial_menus.get_mut(idx) {
                        if j < m.sectors.len() {
                            m.sectors.remove(j);
                        }
                    }
                });
            }
            Task::none()
        }
        RadialMessage::MoveSectorUp(idx, j) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(m) = p.radial_menus.get_mut(idx) {
                        if j > 0 && j < m.sectors.len() {
                            m.sectors.swap(j - 1, j);
                        }
                    }
                });
            }
            Task::none()
        }
        RadialMessage::MoveSectorDown(idx, j) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(m) = p.radial_menus.get_mut(idx) {
                        if j + 1 < m.sectors.len() {
                            m.sectors.swap(j, j + 1);
                        }
                    }
                });
            }
            Task::none()
        }
        RadialMessage::SectorLabelChanged(idx, j, s) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(sector) = p
                        .radial_menus
                        .get_mut(idx)
                        .and_then(|m| m.sectors.get_mut(j))
                    {
                        sector.label = s;
                    }
                });
            }
            Task::none()
        }
        RadialMessage::SectorTargetKindChanged(idx, j, kind) => {
            if kind == radial::SectorTargetKind::Combo
                && state
                    .draft
                    .as_ref()
                    .map(|d| d.current().combos.is_empty())
                    .unwrap_or(true)
            {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "в профиле нет макросов — сначала создайте макрос",
                        "the profile has no macros — create a macro first",
                    )
                    .into(),
                );
                return Task::none();
            }
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    let target = radial::default_sector_target(kind, p);
                    if let Some(sector) = p
                        .radial_menus
                        .get_mut(idx)
                        .and_then(|m| m.sectors.get_mut(j))
                    {
                        sector.target = target;
                    }
                });
            }
            Task::none()
        }
        RadialMessage::SectorTargetValueChanged(idx, j, v) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(sector) = p
                        .radial_menus
                        .get_mut(idx)
                        .and_then(|m| m.sectors.get_mut(j))
                    {
                        sector.target = match radial::sector_target_kind(&sector.target) {
                            radial::SectorTargetKind::Key => format!("key:{v}"),
                            radial::SectorTargetKind::Button => format!("button:{v}"),
                            radial::SectorTargetKind::Mouse => format!("mouse:{v}"),
                            radial::SectorTargetKind::Combo => format!("combo:{v}"),
                        };
                    }
                });
            }
            Task::none()
        }
    }
}
