//! Асинхронные IPC-вызовы для UI. flystation_ipc::request — синхронный
//! Unix-сокет, поэтому каждый вызов выполняется в spawn_blocking и НЕ
//! блокирует потоки рантайма iced/tokio (аудит 2026-12-04, P2).
//! Ожидание LED-записи — асинхронный сон, а не thread::sleep.

use flystation_ipc::{
    DaemonStatus, DeviceInfo, InputEvent, LiveState, MotionSettings, Request, Response,
};
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct DaemonSnapshot {
    /// Статус демона; None + error = демон недоступен.
    pub status: Option<DaemonStatus>,
    pub error: Option<String>,
    pub profile_name: Option<String>,
    /// Ошибка CurrentProfile отдельно от недоступности демона
    /// (аудит этап 4): профиль не применён ≠ сервис мёртв.
    pub profile_error: Option<String>,
    pub device_info: Option<DeviceInfo>,
    /// Ошибка DeviceInfo отдельно (устройство может отсутствовать).
    pub device_info_error: Option<String>,
    pub live_state: Option<LiveState>,
    pub live_error: Option<String>,
}

async fn req(request: Request, timeout: Duration) -> Result<Response, String> {
    tokio::task::spawn_blocking(move || flystation_ipc::request(&request, timeout))
        .await
        .map_err(|e| format!("IPC-задача прервана: {e}"))?
        .map_err(|e| format!("сервис недоступен: {e}"))
}

pub async fn load_snapshot() -> DaemonSnapshot {
    let timeout = Duration::from_millis(500);
    let mut snap = DaemonSnapshot::default();
    match req(Request::Status, timeout).await {
        Ok(resp) if resp.ok => snap.status = resp.status,
        Ok(resp) => {
            snap.error = Some(
                resp.error
                    .unwrap_or_else(|| "сервис ответил ошибкой".into()),
            );
            return snap;
        }
        Err(e) => {
            snap.error = Some(e);
            return snap;
        }
    }
    // Ошибки CurrentProfile/DeviceInfo не глотаем (аудит этап 4):
    // иначе UI врёт «профиль не применён» при живом демоне.
    match req(Request::CurrentProfile, timeout).await {
        Ok(resp) if resp.ok => snap.profile_name = resp.profile_name,
        Ok(resp) => {
            snap.profile_error = Some(
                resp.error
                    .unwrap_or_else(|| "сервис не вернул активный профиль".into()),
            );
        }
        Err(e) => snap.profile_error = Some(e),
    }
    match req(Request::DeviceInfo, timeout).await {
        Ok(resp) if resp.ok => snap.device_info = resp.device_info,
        Ok(resp) => {
            snap.device_info_error = Some(
                resp.error
                    .unwrap_or_else(|| "сервис не вернул информацию об устройстве".into()),
            );
        }
        Err(e) => snap.device_info_error = Some(e),
    }
    match req(Request::GetLiveState, timeout).await {
        Ok(resp) if resp.ok => snap.live_state = resp.live_state,
        Ok(resp) => snap.live_error = resp.error,
        Err(e) => snap.live_error = Some(e),
    }
    snap
}

pub async fn load_live_state() -> Result<LiveState, String> {
    match req(Request::GetLiveState, Duration::from_millis(200)).await {
        Ok(resp) if resp.ok => resp
            .live_state
            .ok_or_else(|| "сервис не вернул живое состояние".to_string()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "живое состояние недоступно".into())),
        Err(e) => Err(e),
    }
}

/// События кнопок из буфера демона новее since_seq (запись макросов).
pub async fn load_input_events(since_seq: u64) -> Result<Vec<InputEvent>, String> {
    match req(
        Request::GetInputEvents { since_seq },
        Duration::from_millis(500),
    )
    .await
    {
        Ok(resp) if resp.ok => resp
            .input_events
            .ok_or_else(|| "сервис не вернул события кнопок".to_string()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис ответил ошибкой".into())),
        Err(e) => Err(e),
    }
}

/// Mute вывода движка на время записи макроса. Демон сам снимает mute
/// через 10 с без продления, поэтому ошибка снятия не фатальна.
pub async fn set_output_mute(muted: bool) -> Result<(), String> {
    match req(Request::SetOutputMute { muted }, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил mute вывода".into())),
        Err(e) => Err(e),
    }
}

/// Установить частоту хост-опроса демоном (0 — авто, иначе 125/250/500/1000).
pub async fn set_polling_rate(hz: u16) -> Result<(), String> {
    match req(Request::SetPollingRate { hz }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил частоту опроса".into())),
        Err(e) => Err(e),
    }
}

/// Проверка вибрации: сервис ставит pending_rumble, сессия применяет
/// его через RumbleMixer к физическому геймпаду (V1 — HID-пакет,
/// XInput — evdev FF_RUMBLE; моторов триггеров у XInput нет).
pub async fn send_rumble(
    left: u8,
    right: u8,
    left_trigger: u8,
    right_trigger: u8,
    duration_ms: u64,
) -> Result<(), String> {
    match req(
        Request::Rumble {
            left,
            right,
            left_trigger,
            right_trigger,
            duration_ms,
        },
        Duration::from_secs(2),
    )
    .await
    {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил вибрацию".into())),
        Err(e) => Err(e),
    }
}

pub async fn load_motion() -> Result<MotionSettings, String> {
    match req(Request::GetMotionSettings, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => resp
            .motion_settings
            .ok_or_else(|| "сервис не вернул настройки".to_string()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис ответил ошибкой".into())),
        Err(e) => Err(e),
    }
}

pub async fn save_motion(settings: MotionSettings) -> Result<MotionSettings, String> {
    match req(
        Request::SetMotionSettings {
            settings: settings.clone(),
        },
        Duration::from_secs(2),
    )
    .await
    {
        Ok(resp) if resp.ok => Ok(resp.motion_settings.unwrap_or(settings)),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил настройки".into())),
        Err(e) => Err(e),
    }
}

pub async fn load_profile() -> Result<(String, String), String> {
    match req(Request::GetProfile, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => match (resp.profile_name, resp.profile_toml) {
            (Some(name), Some(toml)) => Ok((name, toml)),
            _ => Err("сервис не вернул полный профиль".to_string()),
        },
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис ответил ошибкой".into())),
        Err(e) => Err(e),
    }
}

pub async fn apply_profile(toml: String) -> Result<String, String> {
    match req(Request::ApplyProfile { toml }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => resp
            .profile_name
            .ok_or_else(|| "сервис не вернул имя применённого профиля".to_string()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил профиль".into())),
        Err(e) => Err(e),
    }
}

pub async fn save_profile_file(toml: String) -> Result<String, String> {
    match req(Request::SaveProfile { toml }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => resp
            .profile_name
            .ok_or_else(|| "сервис не вернул имя сохранённого профиля".to_string()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил сохранение".into())),
        Err(e) => Err(e),
    }
}

pub async fn list_profiles() -> Result<Vec<flystation_ipc::ProfileSummary>, String> {
    match req(Request::ListProfiles, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => resp
            .profile_summaries
            .ok_or_else(|| "сервис не вернул список профилей".to_string()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис ответил ошибкой".into())),
        Err(e) => Err(e),
    }
}

pub async fn load_named_profile(name: String) -> Result<(String, String), String> {
    match req(
        Request::GetNamedProfile { name },
        Duration::from_millis(500),
    )
    .await
    {
        Ok(resp) if resp.ok => match (resp.profile_name, resp.profile_toml) {
            (Some(name), Some(toml)) => Ok((name, toml)),
            _ => Err("сервис не вернул полный профиль".to_string()),
        },
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис ответил ошибкой".into())),
        Err(e) => Err(e),
    }
}

pub async fn export_profile_file(path: String, toml: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        std::fs::write(&path, toml)
            .map_err(|e| format!("не удалось записать файл экспорта: {e}"))?;
        Ok(path)
    })
    .await
    .map_err(|e| format!("задача экспорта прервана: {e}"))?
}

pub async fn import_profile_file(path: String) -> Result<(String, String), String> {
    let toml = tokio::task::spawn_blocking(move || {
        std::fs::read_to_string(&path)
            .map_err(|e| format!("не удалось прочитать файл импорта: {e}"))
    })
    .await
    .map_err(|e| format!("задача импорта прервана: {e}"))??;
    // parse без валидации → разрешаем ссылки на библиотеку паттернов →
    // validate: импорт профиля со ссылкой на библиотечный паттерн не должен
    // отклоняться как «паттерн не найден».
    let mut profile = input_engine::profile::Profile::parse_toml(&toml)
        .map_err(|e| format!("неверный профиль в файле: {e}"))?;
    let lib = list_rumble_patterns().await.unwrap_or_default();
    profile.resolve_rumble_library(&lib);
    profile.validate()?;
    Ok((profile.name, toml))
}

pub async fn delete_profile(name: String) -> Result<(), String> {
    match req(Request::DeleteProfile { name }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил удаление".into())),
        Err(e) => Err(e),
    }
}

/// Глобальная библиотека паттернов вибрации (фича rumble patterns).
pub async fn list_rumble_patterns() -> Result<Vec<input_engine::rumble::RumblePattern>, String> {
    match req(Request::ListRumblePatterns, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => Ok(resp.rumble_patterns.unwrap_or_default()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис ответил ошибкой".into())),
        Err(e) => Err(e),
    }
}

pub async fn save_rumble_pattern(
    pattern: input_engine::rumble::RumblePattern,
) -> Result<(), String> {
    match req(
        Request::SaveRumblePattern { pattern },
        Duration::from_secs(2),
    )
    .await
    {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил паттерн".into())),
        Err(e) => Err(e),
    }
}

pub async fn delete_rumble_pattern(name: String) -> Result<(), String> {
    match req(
        Request::DeleteRumblePattern { name },
        Duration::from_secs(2),
    )
    .await
    {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил удаление".into())),
        Err(e) => Err(e),
    }
}

pub async fn test_rumble_pattern(
    steps: Vec<input_engine::rumble::RumbleStep>,
    looped: bool,
) -> Result<(), String> {
    match req(
        Request::TestRumblePattern { steps, looped },
        Duration::from_secs(2),
    )
    .await
    {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил превью".into())),
        Err(e) => Err(e),
    }
}

pub async fn stop_rumble_preview() -> Result<(), String> {
    match req(Request::StopRumblePreview, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил остановку".into())),
        Err(e) => Err(e),
    }
}

/// LED-конфиг устройства: демон ставит чтение в очередь сессии,
/// поэтому при первом вызове может прийти ошибка «читается» —
/// вызывающий код повторяет запрос через секунду.
pub async fn load_led_config(force: bool) -> Result<String, String> {
    match req(Request::GetLedConfig { force }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => resp
            .led_summary
            .ok_or_else(|| "сервис не вернул LED-конфиг".to_string()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис ответил ошибкой".into())),
        Err(e) => Err(e),
    }
}

/// Основной конфиг устройства (только чтение, сводка от демона).
pub async fn load_device_config(force: bool) -> Result<String, String> {
    match req(Request::GetDeviceConfig { force }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => resp
            .device_summary
            .ok_or_else(|| "сервис не вернул конфиг устройства".to_string()),
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис ответил ошибкой".into())),
        Err(e) => Err(e),
    }
}

/// Ожидание реального завершения записи LED в демоне.
/// SetLed* в IPC отвечает сразу при постановке операции в очередь,
/// а сама запись (бэкап, 50 пакетов, read-back) занимает секунды
/// в сессии демона. До завершения GetLedConfig отдаёт ошибку
/// «читается», после — готовую сводку при успехе или текст ошибки
/// операции при провале (демон кладёт её в device_op_error).
/// Сон асинхронный: поток рантайма не блокируется (аудит P2).
async fn wait_led_write_done() -> Result<(), String> {
    // Транспортные ошибки подряд прерывают ожидание (аудит этап 4):
    // смерть демона посреди записи раньше означала полные 60 с ожидания.
    let mut transport_errors = 0u32;
    for _ in 0..120 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        match req(
            Request::GetLedConfig { force: false },
            Duration::from_secs(2),
        )
        .await
        {
            Ok(resp) if resp.ok => return Ok(()),
            Ok(resp) => {
                transport_errors = 0;
                let e = resp
                    .error
                    .unwrap_or_else(|| "сервис ответил ошибкой".into());
                if e.contains("читается") {
                    continue;
                }
                return Err(e);
            }
            Err(e) => {
                transport_errors += 1;
                if transport_errors >= 4 {
                    return Err(format!(
                        "сервис недоступен во время ожидания записи LED: {e}"
                    ));
                }
            }
        }
    }
    Err("превышено время ожидания записи LED (60 с)".into())
}

/// Запись LED steady через демона (safety-модель: бэкап → запись →
/// read-back → откат при несовпадении). Возвращает Ok только после
/// фактического завершения операции в сессии демона, а не после
/// постановки в очередь.
pub async fn set_led_steady(rgb: [u8; 3], brightness: Option<u8>) -> Result<(), String> {
    match req(
        Request::SetLedSteady { rgb, brightness },
        Duration::from_secs(2),
    )
    .await
    {
        Ok(resp) if resp.ok => wait_led_write_done().await,
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил запись LED".into())),
        Err(e) => Err(e),
    }
}

/// Запись LED streamlined через демона; ожидание завершения —
/// как в set_led_steady.
pub async fn set_led_streamlined(speed: u8, brightness: Option<u8>) -> Result<(), String> {
    match req(
        Request::SetLedStreamlined { speed, brightness },
        Duration::from_secs(2),
    )
    .await
    {
        Ok(resp) if resp.ok => wait_led_write_done().await,
        Ok(resp) => Err(resp
            .error
            .unwrap_or_else(|| "сервис отклонил запись LED".into())),
        Err(e) => Err(e),
    }
}

/// Аудит 2026-12-13 (P3-8): файловые операции IPC-клиента (импорт/экспорт
/// профилей). Сокетные вызовы покрыты тестами flystation-ipc (mock-сервер)
/// и flystation-cli (exit-коды/guard на mock-сокете).
#[cfg(test)]
mod tests {
    use super::*;

    const VALID_PROFILE: &str =
        "name = \"test\"\ndevice = \"flydigi-v1\"\n\n[[layers]]\nname = \"base\"\n[layers.map]\n";

    fn tmp_path(tag: &str) -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "flystation-ui-ipc-test-{tag}-{}-{nonce}",
            std::process::id()
        ))
    }

    #[tokio::test]
    async fn import_valid_profile_returns_name_and_toml() {
        let path = tmp_path("import-ok");
        std::fs::write(&path, VALID_PROFILE).unwrap();
        let (name, toml) = import_profile_file(path.display().to_string())
            .await
            .expect("валидный профиль импортируется");
        assert_eq!(name, "test");
        assert_eq!(toml, VALID_PROFILE);
        std::fs::remove_file(&path).ok();
    }

    #[tokio::test]
    async fn import_rejects_garbage_and_invalid_profile() {
        let path = tmp_path("import-bad");
        std::fs::write(&path, "это не toml {{{").unwrap();
        let err = import_profile_file(path.display().to_string())
            .await
            .expect_err("мусор не импортируется");
        assert!(err.contains("неверный профиль"), "{err}");

        // Синтаксически валидный TOML, но профиль без слоёв — не проходит
        // валидацию движка.
        std::fs::write(&path, "name = \"x\"\ndevice = \"flydigi-v1\"\n").unwrap();
        let err = import_profile_file(path.display().to_string())
            .await
            .expect_err("профиль без слоёв не импортируется");
        assert!(err.contains("без слоёв"), "{err}");

        let err = import_profile_file(path.with_extension("absent").display().to_string())
            .await
            .expect_err("несуществующий файл не читается");
        assert!(err.contains("не удалось прочитать"), "{err}");
        std::fs::remove_file(&path).ok();
    }

    #[tokio::test]
    async fn export_writes_file_and_reports_errors() {
        let path = tmp_path("export-ok");
        let returned = export_profile_file(path.display().to_string(), VALID_PROFILE.into())
            .await
            .expect("экспорт в доступный каталог");
        assert_eq!(returned, path.display().to_string());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), VALID_PROFILE);
        std::fs::remove_file(&path).ok();

        let bad = path.join("nested").join("file.toml");
        let err = export_profile_file(bad.display().to_string(), VALID_PROFILE.into())
            .await
            .expect_err("несуществующий каталог — ошибка");
        assert!(err.contains("не удалось записать"), "{err}");
    }
}
