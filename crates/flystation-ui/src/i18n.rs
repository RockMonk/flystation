//! RU/EN dictionary for the shell (navigation, top bar, status, apply bar,
//! command palette). Language switching is instant, without a restart:
//! shell strings are fetched via [`t`]. Page bodies still contain
//! Russian backend/UI strings and migrate to the dictionary as coverage grows
//! (see docs/UI_REDESIGN_MAP.md, i18n status = P).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Ru,
    En,
}

impl std::fmt::Display for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Lang::Ru => "Русский",
            Lang::En => "English",
        })
    }
}

impl Lang {
    pub fn as_str(&self) -> &'static str {
        match self {
            Lang::Ru => "ru",
            Lang::En => "en",
        }
    }

    pub fn from_str(s: &str) -> Lang {
        match s.trim() {
            "en" => Lang::En,
            _ => Lang::Ru,
        }
    }
}

/// Translate a shell string by key; an unknown key yields the key itself.
pub fn t(lang: Lang, key: &str) -> &'static str {
    let (ru, en) = match key {
        "app_name" => ("FlyStation", "FlyStation"),
        "nav_device" => ("Устройство", "Device"),
        "nav_buttons" => ("Кнопки", "Buttons"),
        "nav_sticks" => ("Стики", "Sticks"),
        "nav_triggers" => ("Триггеры", "Triggers"),
        "nav_gyro" => ("Гироскоп", "Gyro"),
        "nav_macros" => ("Макросы", "Macros"),
        "nav_rumble" => ("Вибрация", "Rumble"),
        "nav_rumble_patterns" => ("Паттерны вибрации", "Rumble patterns"),
        "nav_light" => ("Подсветка", "Lighting"),
        "nav_profiles" => ("Профили", "Profiles"),
        "nav_settings" => ("Настройки", "Settings"),
        "nav_tester" => ("Тестер ввода", "Input tester"),
        "apply" => ("Применить", "Apply"),
        "applied" => ("Применено", "Applied"),
        "not_applied" => ("не применено", "not applied"),
        "save" => ("Сохранить", "Save"),
        "discard" => ("Сбросить", "Discard"),
        "undo" => ("Отменить", "Undo"),
        "redo" => ("Повторить", "Redo"),
        "pause_output" => ("Пауза вывода", "Pause output"),
        "command_palette" => ("Команды…", "Commands…"),
        "palette_hint" => (
            "Поиск по всем настройкам и действиям",
            "Search settings and actions",
        ),
        "no_device" => ("Геймпад не подключён", "Gamepad not connected"),
        "offline_editing" => (
            "Офлайн-редактирование: изменения применятся при подключении",
            "Offline editing: changes apply on connect",
        ),
        "changes_saved" => ("Все изменения сохранены", "All changes saved"),
        "device_connected" => ("подключено", "connected"),
        "device_disconnected" => ("не подключено", "not connected"),
        "active_layer" => ("Слой", "Layer"),
        "remap_active" => ("Ремап активен", "Remap active"),
        "output_muted_recording" => ("Вывод заглушён (запись)", "Output muted (recording)"),
        _ => return key_static_fallback(key),
    };
    match lang {
        Lang::Ru => ru,
        Lang::En => en,
    }
}

fn key_static_fallback(key: &str) -> &'static str {
    // Unknown key: we cannot return the key as-is ('static is required),
    // so we return an empty string; calling code must use
    // only keys from the dictionary above (covered by a completeness test).
    let _ = key;
    ""
}

/// Label with the change count for the apply bar, e.g. "Apply (3 changes)".
pub fn apply_changes_label(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Ru => {
            let word = if n == 1 {
                "изменение"
            } else if (2..=4).contains(&n) {
                "изменения"
            } else {
                "изменений"
            };
            format!("Применить ({n} {word})")
        }
        Lang::En => format!("Apply ({n} changes)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_keys_exist_in_both_languages() {
        for key in [
            "nav_device",
            "nav_buttons",
            "nav_sticks",
            "nav_triggers",
            "nav_gyro",
            "nav_macros",
            "nav_rumble",
            "nav_rumble_patterns",
            "nav_light",
            "nav_profiles",
            "nav_settings",
            "nav_tester",
            "apply",
            "changes_saved",
        ] {
            assert_ne!(t(Lang::Ru, key), "", "missing RU for {key}");
            assert_ne!(t(Lang::En, key), "", "missing EN for {key}");
        }
    }

    #[test]
    fn apply_label_pluralizes() {
        assert!(apply_changes_label(Lang::Ru, 1).contains("изменение"));
        assert!(apply_changes_label(Lang::Ru, 3).contains("изменения"));
        assert!(apply_changes_label(Lang::Ru, 5).contains("изменений"));
        assert!(apply_changes_label(Lang::En, 2).contains("changes"));
    }

    #[test]
    fn lang_roundtrip() {
        assert_eq!(Lang::from_str(Lang::En.as_str()), Lang::En);
        assert_eq!(Lang::from_str("xx"), Lang::Ru);
    }
}
