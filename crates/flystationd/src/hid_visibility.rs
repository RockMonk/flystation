//! Автоматическое скрытие/возврат игрового интерфейса Flydigi V1.
//!
//! На ядре 7.x HIDIOCGRAB удалён, поэтому в виртуальных режимах игровой
//! интерфейс (iface 0) отвязан от hid-generic udev-правилом при
//! подключении донгла. В родном режиме вывода (native) его нужно
//! вернуть системе, а при уходе из native — отвязать обратно. Писать
//! в sysfs bind/unbind может только root, поэтому демон вызывает
//! помощник /usr/local/bin/flystation-hid-switch через sudo -n
//! (правило — contrib/sudoers.d/flystation-hid). Если помощник не
//! установлен, демон предупреждает в лог и продолжает работу:
//! клавиатура/мышь родного режима при этом всё равно работают.

use std::time::{Duration, Instant};

const HELPER: &str = "/usr/local/bin/flystation-hid-switch";
const RETRY_INTERVAL: Duration = Duration::from_secs(5);

/// HID_PHYS из uevent устройства, например
/// "usb-0000:0a:00.3-2.1/input0".
pub fn hid_phys(uevent: &str) -> Option<&str> {
    uevent
        .lines()
        .find_map(|line| line.strip_prefix("HID_PHYS="))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Игровой интерфейс — только iface 0 (HID_PHYS .../input0).
/// Vendor (.../input2) и мышь (.../input1) не трогаем никогда.
pub fn is_game_interface(uevent: &str) -> bool {
    hid_phys(uevent)
        .map(|phys| phys.ends_with("/input0"))
        .unwrap_or(false)
}

/// Устройство Flydigi V1 по имени каталога в /sys/bus/hid/devices:
/// 0003:04B4:2412.XXXX (Vader) или 0003:37D7:XXXX.* (прочие Flydigi).
pub fn is_flydigi_v1_device(dir_name: &str) -> bool {
    dir_name.starts_with("0003:04B4:2412.") || dir_name.starts_with("0003:37D7:")
}

/// В родном режиме игровой интерфейс привязан к hid-generic,
/// в виртуальных — отвязан.
pub fn desired_bound(output_device: &str) -> bool {
    input_engine::profile::is_native_output(output_device)
}

/// (есть ли хоть один игровой интерфейс, все ли привязаны).
/// Второе — None при смешанном состоянии интерфейсов.
fn game_interfaces_state() -> (bool, Option<bool>) {
    let mut any = false;
    let mut bound: Option<bool> = None;
    let Ok(entries) = std::fs::read_dir("/sys/bus/hid/devices") else {
        return (false, None);
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_flydigi_v1_device(&name) {
            continue;
        }
        let Ok(uevent) = std::fs::read_to_string(entry.path().join("uevent")) else {
            continue;
        };
        if !is_game_interface(&uevent) {
            continue;
        }
        any = true;
        let b = entry.path().join("driver").exists();
        match bound {
            None => bound = Some(b),
            Some(prev) if prev != b => return (true, None),
            _ => {}
        }
    }
    (any, bound)
}

#[derive(Default)]
pub struct HidVisibility {
    last_attempt: Option<Instant>,
    /// Последнее достигнутое состояние (bound), чтобы не дёргать
    /// помощник и не спамить лог на каждом кадре.
    applied: Option<bool>,
    warned_missing_helper: bool,
}

impl HidVisibility {
    /// Привести видимость игрового интерфейса к режиму выхода профиля.
    /// Вызывается из цикла V1-сессии; при совпадении состояния — no-op.
    pub fn sync(&mut self, output_device: &str) {
        let want_bound = desired_bound(output_device);
        if self.applied == Some(want_bound) {
            return;
        }
        let (any, current) = game_interfaces_state();
        if !any {
            return; // донгл не подключён — переключать нечего
        }
        if current == Some(want_bound) {
            self.applied = Some(want_bound);
            return;
        }
        // current != want (или состояние смешанное) — нужен помощник.
        if self
            .last_attempt
            .map(|t| t.elapsed() < RETRY_INTERVAL)
            .unwrap_or(false)
        {
            return;
        }
        self.last_attempt = Some(Instant::now());
        if !std::path::Path::new(HELPER).exists() {
            if !self.warned_missing_helper {
                self.warned_missing_helper = true;
                tracing::warn!(
                    helper = HELPER,
                    "помощник переключения игрового интерфейса не установлен: в родном режиме установите его (contrib/helper + contrib/sudoers.d), иначе игры не увидят физический геймпад"
                );
            }
            return;
        }
        let action = if want_bound { "bind" } else { "unbind" };
        match std::process::Command::new("sudo")
            .args(["-n", HELPER, action])
            .output()
        {
            Ok(out) if out.status.success() => {
                self.applied = Some(want_bound);
                tracing::info!(
                    action,
                    native = want_bound,
                    "игровой интерфейс Flydigi переключён под режим выхода"
                );
            }
            Ok(out) => {
                tracing::warn!(
                    action,
                    stderr = %String::from_utf8_lossy(&out.stderr).trim(),
                    "помощник переключения игрового интерфейса вернул ошибку"
                );
            }
            Err(e) => {
                tracing::warn!(error = %e, "не удалось запустить помощник переключения интерфейса");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_interface_is_input0_only() {
        assert!(is_game_interface(
            "HID_PHYS=usb-1/input0\nHID_ID=0003:000004B4:00002412"
        ));
        assert!(!is_game_interface("HID_PHYS=usb-1/input2"));
        assert!(!is_game_interface("HID_PHYS=usb-1/input1"));
        assert!(!is_game_interface("HID_ID=0003:000004B4:00002412"));
        assert!(!is_game_interface(""));
    }

    #[test]
    fn flydigi_v1_device_names() {
        assert!(is_flydigi_v1_device("0003:04B4:2412.001C"));
        assert!(is_flydigi_v1_device("0003:37D7:2401.0001"));
        assert!(!is_flydigi_v1_device("0003:057E:2009.0001"));
        assert!(!is_flydigi_v1_device("0003:045E:028E.0001"));
    }

    #[test]
    fn native_wants_bound_virtual_wants_unbound() {
        assert!(desired_bound("native"));
        assert!(!desired_bound("xinput"));
        assert!(!desired_bound("switch-pro"));
    }
}
