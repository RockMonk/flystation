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
            profile.device = match connected_v1_model(state) {
                Some(model) => input_engine::profile::device_for_v1_model(model).to_string(),
                None => {
                    input_engine::profile::default_device_for_connected_kind(connected_kind(state))
                        .to_string()
                }
            };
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
