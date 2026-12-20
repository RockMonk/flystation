use super::*;

pub(crate) fn update_profiles(state: &mut FlyStation, msg: ProfilesMessage) -> Task<Message> {
    match msg {
        ProfilesMessage::Apply(stem) => {
            let kind = connected_kind(state);
            let mismatched = state
                .profiles
                .iter()
                .find(|s| s.stem == stem)
                .map(|s| !input_engine::profile::profile_matches_connected(&s.device, kind))
                .unwrap_or(false);
            if mismatched {
                if let Some(summary) = state.profiles.iter().find(|s| s.stem == stem) {
                    push_toast(
                        state,
                        format!(
                            "профиль '{}' создан для {} и не подходит для подключённого геймпада",
                            summary.name,
                            input_engine::profile::device_label(&summary.device)
                        ),
                    );
                }
                return Task::none();
            }
            named_for_apply_task(&state.backend, stem)
        }
        ProfilesMessage::View(stem) => named_for_preview_task(&state.backend, stem),
        ProfilesMessage::RetargetPreview => {
            let kind = connected_kind(state);
            let Some(profile) = state.preview_profile.clone() else {
                return Task::none();
            };
            if kind.is_empty() {
                push_toast(state, "геймпад не подключён — привязывать не к чему".into());
                return Task::none();
            }
            if input_engine::profile::profile_matches_connected(&profile.device, kind) {
                // Already compatible: load it into the draft for editing. It is
                // not applied yet — keep tracking what the daemon actually runs
                // so "Apply" stays available (user request 2026-12-20).
                let prev_applied = state.draft.as_ref().map(|d| d.applied_baseline().clone());
                let mut draft = ProfileDraft::new(profile);
                if let Some(applied) = prev_applied {
                    draft.set_applied_baseline(applied);
                }
                state.draft = Some(draft);
                state.draft_stem = state.preview_stem.clone();
                state.preview_profile = None;
                state.preview_stem = None;
                state.draft_error = None;
                sync_motion_from_draft(state);
                return Task::none();
            }
            if state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false) {
                push_toast(
                    state,
                    "в черновике есть несохранённые правки — сохраните или отмените их перед привязкой другого профиля".into(),
                );
                return Task::none();
            }
            let device = device_for_connected(state);
            let label = input_engine::profile::device_label(&device).to_string();
            let hidden = capabilities(state).hidden_buttons;
            let mut profile = profile;
            profile.device = device;
            let inactive = inactive_mapping_count(&profile, hidden);
            let prev_applied = state.draft.as_ref().map(|d| d.applied_baseline().clone());
            let mut draft = ProfileDraft::new(profile);
            if let Some(applied) = prev_applied {
                draft.set_applied_baseline(applied);
            }
            state.draft = Some(draft);
            state.draft_stem = state.preview_stem.clone();
            state.preview_profile = None;
            state.preview_stem = None;
            state.draft_error = None;
            sync_motion_from_draft(state);
            let mut notice = format!("профиль привязан к {label} — сохраните и примените");
            if inactive > 0 {
                notice.push_str(&format!(
                    "; {inactive} назначений на кнопки, которых нет на этом устройстве, останутся неактивными"
                ));
            }
            push_toast(state, notice);
            Task::none()
        }
        ProfilesMessage::ClosePreview => {
            state.preview_profile = None;
            state.preview_stem = None;
            Task::none()
        }
        ProfilesMessage::Duplicate(stem) => named_for_duplicate_task(&state.backend, stem),
        ProfilesMessage::ConfirmDelete(stem) => {
            state.confirm_delete = Some(stem);
            Task::none()
        }
        ProfilesMessage::CancelDelete => {
            state.confirm_delete = None;
            Task::none()
        }
        ProfilesMessage::Delete(stem) => Task::perform(
            state.backend.load_named_profile(stem.clone()),
            move |result| Message::ProfileForDelete {
                stem: stem.clone(),
                result,
            },
        ),
        ProfilesMessage::NewNameChanged(s) => {
            state.new_profile_name = s;
            Task::none()
        }
        ProfilesMessage::CreateNew => {
            let name = state.new_profile_name.trim().to_string();
            if name.is_empty() {
                push_toast(state, "укажите имя нового профиля".into());
                return Task::none();
            }
            let mut profile = state
                .draft
                .as_ref()
                .map(|d| d.current().clone())
                .unwrap_or_default();
            profile.name = name;
            profile.device = device_for_connected(state);
            profile.resolve_rumble_library(&state.rumble_lib);
            let created = profile
                .validate()
                .map_err(|e| e.to_string())
                .and_then(|_| profile.to_toml().map_err(|e| e.to_string()));
            match created {
                Ok(toml) => {
                    state.new_profile_name.clear();
                    Task::perform(state.backend.save_profile_file(toml), Message::ProfileSaved)
                }
                Err(e) => {
                    push_toast(state, format!("не удалось создать профиль: {e}"));
                    Task::none()
                }
            }
        }
        ProfilesMessage::Export => {
            let path = state.export_path.trim().to_string();
            if path.is_empty() {
                push_toast(state, "укажите путь файла для экспорта".into());
                return Task::none();
            }
            let Some(draft) = &state.draft else {
                push_toast(state, "нет активного профиля для экспорта".into());
                return Task::none();
            };
            match draft.current().to_toml() {
                Ok(toml) => Task::perform(
                    state.backend.export_profile_file(path, toml),
                    Message::ProfileExported,
                ),
                Err(e) => {
                    push_toast(state, format!("не удалось сериализовать профиль: {e}"));
                    Task::none()
                }
            }
        }
        ProfilesMessage::ExportPathChanged(s) => {
            state.export_path = s;
            Task::none()
        }
        ProfilesMessage::ImportPathChanged(s) => {
            state.import_path = s;
            Task::none()
        }
        ProfilesMessage::Import => {
            let path = state.import_path.trim().to_string();
            if path.is_empty() {
                push_toast(state, "укажите путь файла для импорта".into());
                return Task::none();
            }
            Task::perform(
                state.backend.import_profile_file(path),
                Message::ProfileImported,
            )
        }
        ProfilesMessage::Refresh => profiles_task(state, true),
    }
}
