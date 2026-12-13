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

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

const HELPER: &str = "/usr/local/bin/flystation-hid-switch";
const RETRY_INTERVAL: Duration = Duration::from_secs(5);
/// Потолок ожидания помощника в фоновом потоке: зависший `sudo` не должен
/// висеть вечно, но сессию демона он больше не блокирует (аудит 2026-12-10).
const HELPER_TIMEOUT: Duration = Duration::from_secs(5);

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

/// Есть ли VID/PID в списке `SDL_GAMECONTROLLER_IGNORE_DEVICES`
/// (запятая-разделённые записи `0xVID/0xPID`, hex без учёта регистра).
/// Чистая функция — тестируется без окружения.
pub fn sdl_ignore_contains(env_value: &str, vid: u16, pid: u16) -> bool {
    env_value.split(',').any(|entry| {
        let Some((v, p)) = entry.trim().split_once('/') else {
            return false;
        };
        let parse = |s: &str| {
            u16::from_str_radix(
                s.trim().trim_start_matches("0x").trim_start_matches("0X"),
                16,
            )
            .ok()
        };
        parse(v) == Some(vid) && parse(p) == Some(pid)
    })
}

/// В native-режиме статический SDL-ignore гасит возврат интерфейса:
/// SDL/Steam читают список из окружения при старте, и игра не увидит
/// физический геймпад даже после перезапуска (аудит 2026-12-13, P1-2).
/// Демон предупреждает один раз за сессию; исправление — убрать запись
/// из ~/.config/environment.d/flystation.conf и перелогиниться.
/// `sdl_ignore_env` читается вызывающим один раз за сессию (окружение
/// процесса не меняется) — без аллокаций в горячем цикле.
pub fn warn_if_native_sdl_ignored(
    vid: u16,
    pid: u16,
    output_device: &str,
    sdl_ignore_env: &str,
    warned: &mut bool,
) {
    if *warned || !desired_bound(output_device) {
        return;
    }
    if sdl_ignore_contains(sdl_ignore_env, vid, pid) {
        *warned = true;
        tracing::warn!(
            vid = format_args!("{vid:04x}"),
            pid = format_args!("{pid:04x}"),
            "native-режим: SDL/Steam игнорирует это устройство через SDL_GAMECONTROLLER_IGNORE_DEVICES в окружении — игра не увидит физический геймпад; уберите запись из environment.d/flystation.conf и перелогиньтесь"
        );
    }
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

/// Потолок backoff между попытками помощника после подряд идущих ошибок.
const BACKOFF_MAX: Duration = Duration::from_secs(60);

/// Интервал до следующей попытки: RETRY_INTERVAL, удваивающийся за каждую
/// подряд идущую ошибку помощника, с потолком BACKOFF_MAX (аудит P3-4:
/// раньше warn повторялся каждые 5 с без backoff).
fn backoff_interval(failures: u32) -> Duration {
    let mult = 1u64.checked_shl(failures.min(16)).unwrap_or(u64::MAX);
    RETRY_INTERVAL
        .checked_mul(mult.min(u32::MAX as u64) as u32)
        .unwrap_or(BACKOFF_MAX)
        .min(BACKOFF_MAX)
}

/// Прошло ли не меньше `interval` с прошлого скана sysfs.
/// Чистая функция — тестируется без настоящего sysfs и помощника.
fn retry_due(last_scan: Option<Instant>, now: Instant, interval: Duration) -> bool {
    last_scan
        .and_then(|t| now.checked_duration_since(t))
        .map(|d| d >= interval)
        .unwrap_or(true)
}

/// Результат фонового запуска помощника.
struct HelperOutcome {
    want_bound: bool,
    result: std::io::Result<std::process::Output>,
}

/// `sudo -n HELPER action` с потолком ожидания. Выполняется в отдельном
/// потоке; вывод помощника мал (несколько строк), поэтому polling без
/// чтения труб до завершения не рискует дедлоком на полном pipe-буфере.
fn run_helper(action: &'static str) -> std::io::Result<std::process::Output> {
    use std::io;
    use std::process::{Command, Stdio};
    let mut child = Command::new("sudo")
        .args(["-n", HELPER, action])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + HELPER_TIMEOUT;
    loop {
        match child.try_wait()? {
            Some(_) => return child.wait_with_output(),
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!(
                            "помощник переключения интерфейса не завершился за {HELPER_TIMEOUT:?}"
                        ),
                    ));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

#[derive(Default)]
pub struct HidVisibility {
    /// Когда в последний раз сканировали sysfs (троттлинг до скана).
    last_scan: Option<Instant>,
    /// Последнее достигнутое состояние (bound), чтобы не дёргать
    /// помощник и не спамить лог на каждом кадре.
    applied: Option<bool>,
    warned_missing_helper: bool,
    /// Подряд идущие ошибки помощника — растят backoff до BACKOFF_MAX.
    failures: u32,
    /// Последнее желаемое состояние: смена режима профиля сбрасывает
    /// backoff — переключение не должно ждать паузу, накопленную ошибками
    /// другого режима.
    last_want: Option<bool>,
    /// Идёт фоновый запуск помощника; результат забирается следующим sync.
    pending: Option<Receiver<HelperOutcome>>,
}

impl HidVisibility {
    /// Привести видимость игрового интерфейса к режиму выхода профиля.
    /// Вызывается из горячего цикла V1-сессии и обязан быть неблокирующим:
    /// скан sysfs — не чаще `RETRY_INTERVAL`, `sudo` — в отдельном потоке.
    pub fn sync(&mut self, output_device: &str) {
        let want_bound = desired_bound(output_device);
        if self.last_want != Some(want_bound) {
            self.last_want = Some(want_bound);
            self.failures = 0;
        }

        // Забрать результат фонового помощника, если он уже пришёл.
        // Пока помощник работает — просто возвращаемся, сессия не ждёт.
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(outcome) => {
                    self.pending = None;
                    self.apply_outcome(outcome);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                }
            }
        }

        if self.applied == Some(want_bound) {
            return;
        }
        // Аудит 2026-12-10 (P1): троттлинг — ДО скана sysfs. Раньше скан
        // стоял первым, и при отсутствующем помощнике `applied` никогда
        // не выставлялся — sysfs обходился в каждом кадре (~1000 Гц).
        let now = Instant::now();
        if !retry_due(self.last_scan, now, backoff_interval(self.failures)) {
            return;
        }
        self.last_scan = Some(now);
        let (any, current) = game_interfaces_state();
        if !any {
            return; // донгл не подключён — переключать нечего
        }
        if current == Some(want_bound) {
            self.applied = Some(want_bound);
            return;
        }
        // current != want (или состояние смешанное) — нужен помощник.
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
        // Запуск в отдельном потоке с таймаутом: горячий цикл не блокируется
        // ни на время sudo, ни при его зависании.
        let (tx, rx) = std::sync::mpsc::channel();
        let action = if want_bound { "bind" } else { "unbind" };
        let spawned = std::thread::Builder::new()
            .name("hid-visibility-helper".to_string())
            .spawn(move || {
                let result = run_helper(action);
                let _ = tx.send(HelperOutcome { want_bound, result });
            });
        match spawned {
            Ok(_) => {
                self.pending = Some(rx);
            }
            Err(e) => {
                tracing::warn!(error = %e, "не удалось запустить поток помощника переключения интерфейса");
            }
        }
    }

    fn apply_outcome(&mut self, outcome: HelperOutcome) {
        let want_bound = outcome.want_bound;
        let action = if want_bound { "bind" } else { "unbind" };
        match outcome.result {
            Ok(out) if out.status.success() => {
                self.applied = Some(want_bound);
                self.failures = 0;
                tracing::info!(
                    action,
                    native = want_bound,
                    "игровой интерфейс Flydigi переключён под режим выхода"
                );
            }
            Ok(out) => {
                self.failures = self.failures.saturating_add(1);
                tracing::warn!(
                    action,
                    stderr = %String::from_utf8_lossy(&out.stderr).trim(),
                    next_attempt_in = ?backoff_interval(self.failures),
                    "помощник переключения игрового интерфейса вернул ошибку"
                );
            }
            Err(e) => {
                self.failures = self.failures.saturating_add(1);
                tracing::warn!(
                    error = %e,
                    next_attempt_in = ?backoff_interval(self.failures),
                    "не удалось запустить помощник переключения интерфейса"
                );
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

    #[test]
    fn sdl_ignore_list_parsing() {
        let list = "0x04b4/0x2412,0x37d7/0x3001,0x057e/0x2009";
        assert!(sdl_ignore_contains(list, 0x04b4, 0x2412));
        assert!(sdl_ignore_contains(list, 0x37d7, 0x3001));
        assert!(sdl_ignore_contains(list, 0x057e, 0x2009));
        assert!(!sdl_ignore_contains(list, 0x045e, 0x028e));
        assert!(!sdl_ignore_contains(list, 0x054c, 0x0ce6));
        // Регистр hex и пробелы не важны; битые записи пропускаются.
        assert!(sdl_ignore_contains(
            " 0X04B4 / 0X2412 ,junk",
            0x04b4,
            0x2412
        ));
        assert!(!sdl_ignore_contains("", 0x04b4, 0x2412));
        assert!(!sdl_ignore_contains("0x04b4", 0x04b4, 0x2412));
        // Новый конфиг (аудит 2026-12-13): Flydigi убраны, Switch остался.
        let new_list = "0x057e/0x2009";
        assert!(!sdl_ignore_contains(new_list, 0x04b4, 0x2412));
        assert!(sdl_ignore_contains(new_list, 0x057e, 0x2009));
    }

    #[test]
    fn retry_due_gates_sysfs_scan() {
        // Аудит 2026-12-10 (P1): скан sysfs не чаще раза в RETRY_INTERVAL,
        // иначе при отсутствующем помощнике он повторяется каждый кадр.
        let now = Instant::now();
        assert!(retry_due(None, now, RETRY_INTERVAL));
        assert!(!retry_due(Some(now), now, RETRY_INTERVAL));
        assert!(!retry_due(
            Some(now - Duration::from_secs(1)),
            now,
            RETRY_INTERVAL
        ));
        assert!(retry_due(
            Some(now - RETRY_INTERVAL - Duration::from_secs(1)),
            now,
            RETRY_INTERVAL
        ));
    }

    #[test]
    fn helper_errors_back_off_and_mode_switch_resets() {
        // Аудит 2026-12-13 (P3-4): интервал растёт с ошибками до потолка,
        // смена режима профиля сбрасывает накопленный backoff.
        assert_eq!(backoff_interval(0), RETRY_INTERVAL);
        assert_eq!(backoff_interval(1), RETRY_INTERVAL * 2);
        assert_eq!(backoff_interval(2), RETRY_INTERVAL * 4);
        assert_eq!(backoff_interval(10), BACKOFF_MAX);
        assert_eq!(backoff_interval(u32::MAX), BACKOFF_MAX);

        let fail = std::process::Command::new("false")
            .status()
            .expect("false exists on Linux");
        let ok = std::process::Command::new("true")
            .status()
            .expect("true exists on Linux");
        let outcome = |status: std::process::ExitStatus| HelperOutcome {
            want_bound: true,
            result: Ok(std::process::Output {
                status,
                stdout: Vec::new(),
                stderr: Vec::new(),
            }),
        };
        let mut vis = HidVisibility::default();
        vis.apply_outcome(outcome(fail));
        vis.apply_outcome(outcome(fail));
        assert_eq!(vis.failures, 2);
        // После двух ошибок пауза 20 с: скан через 6 с ещё не должен пройти.
        let now = Instant::now();
        assert!(!retry_due(
            Some(now - Duration::from_secs(6)),
            now,
            backoff_interval(vis.failures)
        ));
        vis.apply_outcome(outcome(ok));
        assert_eq!(vis.failures, 0);
        assert_eq!(vis.applied, Some(true));

        // Смена желаемого режима сбрасывает backoff до обычного интервала.
        vis.failures = 5;
        vis.last_want = Some(true);
        vis.last_scan = Some(Instant::now());
        vis.applied = None;
        vis.sync("xinput"); // want_bound=false != last_want → failures=0
        assert_eq!(vis.failures, 0);
        assert_eq!(vis.last_want, Some(false));
    }

    #[test]
    fn sync_processes_pending_helper_outcome_without_blocking() {
        // Готовый результат помощника применяется следующим sync без
        // ожидания: applied выставляется из outcome, спавн не нужен.
        let (tx, rx) = std::sync::mpsc::channel();
        let mut vis = HidVisibility {
            pending: Some(rx),
            ..HidVisibility::default()
        };
        let status = std::process::Command::new("true")
            .status()
            .expect("true exists on Linux");
        tx.send(HelperOutcome {
            want_bound: true,
            result: Ok(std::process::Output {
                status,
                stdout: Vec::new(),
                stderr: Vec::new(),
            }),
        })
        .expect("send outcome");
        vis.sync("native");
        assert_eq!(vis.applied, Some(true));
        assert!(vis.pending.is_none());
    }

    #[test]
    fn sync_throttles_before_scan() {
        // Свежий last_scan: sync обязан вернуться до скана sysfs —
        // last_scan не перезаписывается и помощник не спавнится.
        let t = Instant::now();
        let mut vis = HidVisibility {
            last_scan: Some(t),
            ..HidVisibility::default()
        };
        vis.sync("xinput");
        assert_eq!(vis.last_scan, Some(t));
        assert!(vis.pending.is_none());
        assert!(!vis.warned_missing_helper);
    }
}
