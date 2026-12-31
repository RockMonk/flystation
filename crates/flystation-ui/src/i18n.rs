//! RU/EN strings for the FlyStation UI. Language switching is instant,
//! without a restart: shell strings are fetched via [`t`], page bodies
//! use [`tr`] and `crate::tr_format!`. The current language mirrors
//! `AppSettings::lang`: it is set at boot, on every language switch,
//! and at the start of `app::update`/`app::view`, so strings produced
//! in async tasks (IPC/service errors) follow the same language.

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
        match s.trim().trim_matches('"') {
            "en" | "EN" | "english" | "English" => Lang::En,
            _ => Lang::Ru,
        }
    }
}

/// Pick a localized string at the call site. Page bodies use this helper
/// with the language threaded through their view state, so switching the
/// language re-renders every visible element without a restart.
pub fn pick<'a>(lang: Lang, ru: &'a str, en: &'a str) -> &'a str {
    match lang {
        Lang::Ru => ru,
        Lang::En => en,
    }
}

#[cfg(not(test))]
static CURRENT_LANG: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

// Tests run in parallel in one process: a process-wide language would
// leak between them, so test builds keep it per-thread (default RU,
// matching the historical test expectations).
#[cfg(test)]
thread_local! {
    static CURRENT_LANG: std::cell::Cell<Lang> = const { std::cell::Cell::new(Lang::Ru) };
}

pub fn set_current(lang: Lang) {
    #[cfg(not(test))]
    {
        CURRENT_LANG.store(
            match lang {
                Lang::Ru => 0,
                Lang::En => 1,
            },
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    #[cfg(test)]
    {
        CURRENT_LANG.with(|c| c.set(lang));
    }
}

pub fn current() -> Lang {
    #[cfg(not(test))]
    {
        match CURRENT_LANG.load(std::sync::atomic::Ordering::Relaxed) {
            1 => Lang::En,
            _ => Lang::Ru,
        }
    }
    #[cfg(test)]
    {
        CURRENT_LANG.with(|c| c.get())
    }
}

/// Localized string in the current language. Page bodies and error
/// paths use this instead of a bare Russian literal.
pub fn tr(ru: &'static str, en: &'static str) -> &'static str {
    pick(current(), ru, en)
}

/// Format a localized string. `format!` needs a literal format string,
/// so the language choice happens around two `format!` calls; the
/// arguments are written once at the call site.
#[macro_export]
macro_rules! tr_format {
    ($ru:literal, $en:literal $(, $($rest:tt)*)?) => {
        match $crate::i18n::current() {
            $crate::i18n::Lang::Ru => format!($ru $(, $($rest)*)?),
            $crate::i18n::Lang::En => format!($en $(, $($rest)*)?),
        }
    };
}

/// Translate a shell string by key; an unknown key yields the key itself
/// (visible in UI, never a panic). Prefer `tr(ru, en)` for new strings;
/// this keyed table covers only the static shell chrome.
pub fn t(lang: Lang, key: &str) -> &'static str {
    let (ru, en) = match key {
        "app_name" => ("FlyStation", "FlyStation"),
        "nav_device" => ("Устройство", "Device"),
        "nav_buttons" => ("Кнопки", "Buttons"),
        "nav_sticks" => ("Стики", "Sticks"),
        "nav_triggers" => ("Триггеры", "Triggers"),
        "nav_gyro" => ("Гироскоп", "Gyro"),
        "nav_macros" => ("Макросы", "Macros"),
        "nav_radial" => ("Radial", "Radial"),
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

/// Typed shell-chrome keys. Prefer this over raw `&str` keys so a typo
/// is a compile error instead of a blank label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // variants are adopted incrementally; tests cover all
pub enum ShellKey {
    AppName,
    NavDevice,
    NavButtons,
    NavSticks,
    NavTriggers,
    NavGyro,
    NavMacros,
    NavRadial,
    NavRumble,
    NavRumblePatterns,
    NavLight,
    NavProfiles,
    NavSettings,
    NavTester,
    Apply,
    Applied,
    NotApplied,
    Save,
    Discard,
    Undo,
    Redo,
    PauseOutput,
    CommandPalette,
    PaletteHint,
    NoDevice,
    OfflineEditing,
    ChangesSaved,
    DeviceConnected,
    DeviceDisconnected,
    ActiveLayer,
    RemapActive,
}

impl ShellKey {
    pub fn as_key(self) -> &'static str {
        match self {
            ShellKey::AppName => "app_name",
            ShellKey::NavDevice => "nav_device",
            ShellKey::NavButtons => "nav_buttons",
            ShellKey::NavSticks => "nav_sticks",
            ShellKey::NavTriggers => "nav_triggers",
            ShellKey::NavGyro => "nav_gyro",
            ShellKey::NavMacros => "nav_macros",
            ShellKey::NavRadial => "nav_radial",
            ShellKey::NavRumble => "nav_rumble",
            ShellKey::NavRumblePatterns => "nav_rumble_patterns",
            ShellKey::NavLight => "nav_light",
            ShellKey::NavProfiles => "nav_profiles",
            ShellKey::NavSettings => "nav_settings",
            ShellKey::NavTester => "nav_tester",
            ShellKey::Apply => "apply",
            ShellKey::Applied => "applied",
            ShellKey::NotApplied => "not_applied",
            ShellKey::Save => "save",
            ShellKey::Discard => "discard",
            ShellKey::Undo => "undo",
            ShellKey::Redo => "redo",
            ShellKey::PauseOutput => "pause_output",
            ShellKey::CommandPalette => "command_palette",
            ShellKey::PaletteHint => "palette_hint",
            ShellKey::NoDevice => "no_device",
            ShellKey::OfflineEditing => "offline_editing",
            ShellKey::ChangesSaved => "changes_saved",
            ShellKey::DeviceConnected => "device_connected",
            ShellKey::DeviceDisconnected => "device_disconnected",
            ShellKey::ActiveLayer => "active_layer",
            ShellKey::RemapActive => "remap_active",
        }
    }
}

/// Translate a typed shell key; always resolves (every variant is in
/// the dictionary, covered by a completeness test).
pub fn t_key(lang: Lang, key: ShellKey) -> &'static str {
    t(lang, key.as_key())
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
        Lang::En => {
            let word = if n == 1 { "change" } else { "changes" };
            format!("Apply ({n} {word})")
        }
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
            "nav_radial",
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
    fn every_shell_key_resolves_in_both_languages() {
        use ShellKey::*;
        for key in [
            AppName,
            NavDevice,
            NavButtons,
            NavSticks,
            NavTriggers,
            NavGyro,
            NavMacros,
            NavRadial,
            NavRumble,
            NavRumblePatterns,
            NavLight,
            NavProfiles,
            NavSettings,
            NavTester,
            Apply,
            Applied,
            NotApplied,
            Save,
            Discard,
            Undo,
            Redo,
            PauseOutput,
            CommandPalette,
            PaletteHint,
            NoDevice,
            OfflineEditing,
            ChangesSaved,
            DeviceConnected,
            DeviceDisconnected,
            ActiveLayer,
            RemapActive,
        ] {
            assert_ne!(t_key(Lang::Ru, key), "", "missing RU for {:?}", key);
            assert_ne!(t_key(Lang::En, key), "", "missing EN for {:?}", key);
        }
    }

    #[test]
    fn apply_label_pluralizes() {
        assert!(apply_changes_label(Lang::Ru, 1).contains("изменение"));
        assert!(apply_changes_label(Lang::Ru, 3).contains("изменения"));
        assert!(apply_changes_label(Lang::Ru, 5).contains("изменений"));
        assert!(apply_changes_label(Lang::En, 2).contains("changes"));
        assert_eq!(apply_changes_label(Lang::En, 1), "Apply (1 change)");
    }

    #[test]
    fn lang_roundtrip() {
        assert_eq!(Lang::from_str(Lang::En.as_str()), Lang::En);
        assert_eq!(Lang::from_str("\"en\""), Lang::En);
        assert_eq!(Lang::from_str("English"), Lang::En);
        assert_eq!(Lang::from_str("xx"), Lang::Ru);
    }

    #[test]
    fn pick_and_tr_format_follow_language() {
        assert_eq!(pick(Lang::Ru, "Сверху", "Top"), "Сверху");
        assert_eq!(pick(Lang::En, "Сверху", "Top"), "Top");
        set_current(Lang::Ru);
        assert_eq!(tr("Сверху", "Top"), "Сверху");
        assert_eq!(crate::tr_format!("{} мс", "{} ms", 5), "5 мс");
        set_current(Lang::En);
        assert_eq!(tr("Сверху", "Top"), "Top");
        assert_eq!(
            crate::tr_format!("привет, {name}", "hello, {name}", name = "FlyStation"),
            "hello, FlyStation"
        );
        set_current(Lang::Ru);
    }
}
