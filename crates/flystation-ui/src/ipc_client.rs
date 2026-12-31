//! Asynchronous IPC calls for the UI. flystation_ipc::request is a synchronous
//! Unix socket, so every call runs in spawn_blocking and does NOT
//! block the iced/tokio runtime threads (audit 2026-12-04, P2).
//! Waiting for the LED write is an async sleep, not thread::sleep.

use flystation_ipc::{
    DaemonStatus, DeviceInfo, InputEvent, LiveState, MotionSettings, Request, Response,
};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct DaemonSnapshot {
    /// Daemon status; None + error = daemon unavailable.
    pub status: Option<DaemonStatus>,
    pub error: Option<String>,
    pub profile_name: Option<String>,
    /// Active profile file stem (unambiguous identity for the UI list).
    pub profile_stem: Option<String>,
    /// CurrentProfile error kept separate from daemon unavailability
    /// (audit stage 4): profile not applied ≠ service dead.
    pub profile_error: Option<String>,
    pub device_info: Option<DeviceInfo>,
    /// DeviceInfo error kept separate (the device may be absent).
    pub device_info_error: Option<String>,
    pub live_state: Option<LiveState>,
    pub live_error: Option<String>,
}

async fn req(request: Request, timeout: Duration) -> Result<Response, String> {
    tokio::task::spawn_blocking(move || flystation_ipc::request(&request, timeout))
        .await
        .map_err(|e| crate::tr_format!("IPC-задача прервана: {e}", "IPC task interrupted: {e}"))?
        .map_err(|e| crate::tr_format!("сервис недоступен: {e}", "service unavailable: {e}"))
}

pub async fn load_snapshot() -> DaemonSnapshot {
    let timeout = Duration::from_millis(500);
    // Fast path: one composite Snapshot round-trip. Fall back to the
    // individual requests below if the daemon is older / Snapshot fails.
    if let Ok(resp) = req(Request::Snapshot, timeout).await {
        if resp.ok && resp.status.is_some() {
            return DaemonSnapshot {
                status: resp.status,
                profile_name: resp.profile_name,
                profile_stem: resp.profile_stem,
                device_info: resp.device_info,
                live_state: resp.live_state,
                ..DaemonSnapshot::default()
            };
        }
    }
    let mut snap = DaemonSnapshot::default();
    match req(Request::Status, timeout).await {
        Ok(resp) if resp.ok => snap.status = resp.status,
        Ok(resp) => {
            snap.error = Some(resp.error.unwrap_or_else(|| {
                crate::i18n::tr("сервис ответил ошибкой", "the service returned an error").into()
            }));
            return snap;
        }
        Err(e) => {
            snap.error = Some(e);
            return snap;
        }
    }
    // Independent requests run concurrently (tokio::join!) instead of
    // four sequential round-trips; Status above gates daemon availability.
    let (profile_resp, device_resp, live_resp) = tokio::join!(
        req(Request::CurrentProfile, timeout),
        req(Request::DeviceInfo, timeout),
        req(Request::GetLiveState, timeout),
    );
    match profile_resp {
        Ok(resp) if resp.ok => {
            snap.profile_name = resp.profile_name;
            snap.profile_stem = resp.profile_stem;
        }
        Ok(resp) => {
            snap.profile_error = Some(resp.error.unwrap_or_else(|| {
                crate::i18n::tr(
                    "сервис не вернул активный профиль",
                    "the service did not return the active profile",
                )
                .into()
            }));
        }
        Err(e) => snap.profile_error = Some(e),
    }
    match device_resp {
        Ok(resp) if resp.ok => snap.device_info = resp.device_info,
        Ok(resp) => {
            snap.device_info_error = Some(resp.error.unwrap_or_else(|| {
                crate::i18n::tr(
                    "сервис не вернул информацию об устройстве",
                    "the service did not return device information",
                )
                .into()
            }));
        }
        Err(e) => snap.device_info_error = Some(e),
    }
    match live_resp {
        Ok(resp) if resp.ok => snap.live_state = resp.live_state,
        Ok(resp) => snap.live_error = resp.error,
        Err(e) => snap.live_error = Some(e),
    }
    snap
}

pub async fn load_live_state() -> Result<LiveState, String> {
    match req(Request::GetLiveState, Duration::from_millis(200)).await {
        Ok(resp) if resp.ok => resp.live_state.ok_or_else(|| {
            crate::i18n::tr(
                "сервис не вернул живое состояние",
                "the service did not return live state",
            )
            .to_string()
        }),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("живое состояние недоступно", "live state unavailable").into()
        })),
        Err(e) => Err(e),
    }
}

/// Button events from the daemon buffer newer than since_seq (macro recording).
pub async fn load_input_events(since_seq: u64) -> Result<Vec<InputEvent>, String> {
    match req(
        Request::GetInputEvents { since_seq },
        Duration::from_millis(500),
    )
    .await
    {
        Ok(resp) if resp.ok => resp.input_events.ok_or_else(|| {
            crate::i18n::tr(
                "сервис не вернул события кнопок",
                "the service did not return button events",
            )
            .to_string()
        }),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис ответил ошибкой", "the service returned an error").into()
        })),
        Err(e) => Err(e),
    }
}

/// Mute the engine output while recording a macro. The daemon lifts the mute
/// itself after 10 s without renewal, so an unmute error is not fatal.
pub async fn set_output_mute(muted: bool) -> Result<(), String> {
    match req(Request::SetOutputMute { muted }, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr(
                "сервис отклонил mute вывода",
                "the service rejected output mute",
            )
            .into()
        })),
        Err(e) => Err(e),
    }
}

/// Set the daemon's host polling rate (0 — auto, otherwise 125/250/500/1000).
pub async fn set_polling_rate(hz: u16) -> Result<(), String> {
    match req(Request::SetPollingRate { hz }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr(
                "сервис отклонил частоту опроса",
                "the service rejected the polling rate",
            )
            .into()
        })),
        Err(e) => Err(e),
    }
}

/// Rumble test: the service sets pending_rumble, the session applies
/// it via RumbleMixer to the physical gamepad (V1 — HID packet,
/// XInput — evdev FF_RUMBLE; XInput has no trigger motors).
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
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис отклонил вибрацию", "the service rejected rumble").into()
        })),
        Err(e) => Err(e),
    }
}

pub async fn load_motion() -> Result<MotionSettings, String> {
    match req(Request::GetMotionSettings, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => resp.motion_settings.ok_or_else(|| {
            crate::i18n::tr(
                "сервис не вернул настройки",
                "the service did not return settings",
            )
            .to_string()
        }),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис ответил ошибкой", "the service returned an error").into()
        })),
        Err(e) => Err(e),
    }
}

pub async fn load_profile() -> Result<(String, String, Option<String>), String> {
    match req(Request::GetProfile, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => match (resp.profile_name, resp.profile_toml) {
            (Some(name), Some(toml)) => Ok((name, toml, resp.profile_stem)),
            _ => Err(crate::i18n::tr(
                "сервис не вернул полный профиль",
                "the service did not return a complete profile",
            )
            .to_string()),
        },
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис ответил ошибкой", "the service returned an error").into()
        })),
        Err(e) => Err(e),
    }
}

pub async fn apply_profile(toml: String, stem: Option<String>) -> Result<String, String> {
    match req(Request::ApplyProfile { toml, stem }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => resp.profile_name.ok_or_else(|| {
            crate::i18n::tr(
                "сервис не вернул имя применённого профиля",
                "the service did not return the applied profile name",
            )
            .to_string()
        }),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr(
                "сервис отклонил профиль",
                "the service rejected the profile",
            )
            .into()
        })),
        Err(e) => Err(e),
    }
}

pub async fn save_profile_file(toml: String) -> Result<(String, Option<String>), String> {
    match req(Request::SaveProfile { toml }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => resp
            .profile_name
            .map(|name| (name, resp.profile_stem))
            .ok_or_else(|| {
                crate::i18n::tr(
                    "сервис не вернул имя сохранённого профиля",
                    "the service did not return the saved profile name",
                )
                .to_string()
            }),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис отклонил сохранение", "the service rejected saving").into()
        })),
        Err(e) => Err(e),
    }
}

pub async fn list_profiles() -> Result<Vec<flystation_ipc::ProfileSummary>, String> {
    match req(Request::ListProfiles, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => resp.profile_summaries.ok_or_else(|| {
            crate::i18n::tr(
                "сервис не вернул список профилей",
                "the service did not return the profile list",
            )
            .to_string()
        }),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис ответил ошибкой", "the service returned an error").into()
        })),
        Err(e) => Err(e),
    }
}

/// Multi-gamepad switcher: the connected pads and the pinned selection.
pub async fn list_devices() -> Result<(Vec<flystation_ipc::DeviceSummary>, Option<String>), String>
{
    match req(Request::ListDevices, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => Ok((resp.devices.unwrap_or_default(), resp.selected_device)),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис ответил ошибкой", "the service returned an error").into()
        })),
        Err(e) => Err(e),
    }
}

/// Choose the active pad (None = automatic priority selection).
pub async fn select_device(id: Option<String>) -> Result<(), String> {
    match req(Request::SelectDevice { id }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr(
                "сервис отклонил выбор устройства",
                "the service rejected device selection",
            )
            .into()
        })),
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
            _ => Err(crate::i18n::tr(
                "сервис не вернул полный профиль",
                "the service did not return a complete profile",
            )
            .to_string()),
        },
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис ответил ошибкой", "the service returned an error").into()
        })),
        Err(e) => Err(e),
    }
}

pub async fn export_profile_file(path: String, toml: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        flystation_ipc::write_file_atomic(Path::new(&path), &toml).map_err(|e| {
            crate::tr_format!(
                "не удалось записать файл экспорта: {e}",
                "could not write the export file: {e}"
            )
        })?;
        Ok(path)
    })
    .await
    .map_err(|e| {
        crate::tr_format!(
            "задача экспорта прервана: {e}",
            "export task interrupted: {e}"
        )
    })?
}

pub async fn import_profile_file(path: String) -> Result<(String, String), String> {
    let toml = tokio::task::spawn_blocking(move || {
        std::fs::read_to_string(&path).map_err(|e| {
            crate::tr_format!(
                "не удалось прочитать файл импорта: {e}",
                "could not read the import file: {e}"
            )
        })
    })
    .await
    .map_err(|e| {
        crate::tr_format!(
            "задача импорта прервана: {e}",
            "import task interrupted: {e}"
        )
    })??;
    // parse without validation → allow references to the pattern library →
    // validate: importing a profile that references a library pattern must not
    // be rejected as "pattern not found".
    let mut profile = input_engine::profile::Profile::parse_toml(&toml).map_err(|e| {
        crate::tr_format!(
            "неверный профиль в файле: {e}",
            "invalid profile in file: {e}"
        )
    })?;
    let lib = list_rumble_patterns().await.unwrap_or_default();
    profile.resolve_rumble_library(&lib);
    profile.validate()?;
    Ok((profile.name, toml))
}

pub async fn delete_profile(name: String) -> Result<(), String> {
    match req(Request::DeleteProfile { name }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис отклонил удаление", "the service rejected deletion").into()
        })),
        Err(e) => Err(e),
    }
}

/// Global rumble pattern library (rumble patterns feature).
pub async fn list_rumble_patterns() -> Result<Vec<input_engine::rumble::RumblePattern>, String> {
    match req(Request::ListRumblePatterns, Duration::from_millis(500)).await {
        Ok(resp) if resp.ok => Ok(resp.rumble_patterns.unwrap_or_default()),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис ответил ошибкой", "the service returned an error").into()
        })),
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
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr(
                "сервис отклонил паттерн",
                "the service rejected the pattern",
            )
            .into()
        })),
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
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис отклонил удаление", "the service rejected deletion").into()
        })),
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
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис отклонил превью", "the service rejected the preview").into()
        })),
        Err(e) => Err(e),
    }
}

pub async fn stop_rumble_preview() -> Result<(), String> {
    match req(Request::StopRumblePreview, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => Ok(()),
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr("сервис отклонил остановку", "the service rejected stopping").into()
        })),
        Err(e) => Err(e),
    }
}

/// The daemon queues config reads in the session and answers
/// "… читается из устройства, повторите через секунду" until the result
/// is cached. Poll until the summary or a real error arrives: returning
/// that answer as an error left the Device page showing "читается"
/// indefinitely, because the tick does not auto-retry after an error
/// (owner report 2026-12-24: config reading appeared to hang >5 min).
const CONFIG_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// 720 polls × 250 ms = 180 s, covering a read queued behind another
/// config operation and a slow packet-by-packet read on a lossy link.
const CONFIG_READ_POLLS: usize = 720;

fn is_being_read_error(error: &str) -> bool {
    error.contains("читается")
}

async fn poll_config_summary<F, Fut>(
    force: bool,
    max_polls: usize,
    interval: Duration,
    mut fetch: F,
) -> Result<String, String>
where
    F: FnMut(bool) -> Fut,
    Fut: std::future::Future<Output = Result<String, String>>,
{
    // `force` applies to the first request only: repeating it would clear
    // the cached summary/error and queue the read again on every poll.
    let mut force = force;
    for poll in 0..max_polls {
        match fetch(force).await {
            Ok(summary) => return Ok(summary),
            Err(e) if is_being_read_error(&e) => {
                if poll + 1 >= max_polls {
                    break;
                }
                force = false;
                tokio::time::sleep(interval).await;
            }
            Err(e) => return Err(e),
        }
    }
    Err(crate::i18n::tr(
        "превышено время ожидания чтения конфига из устройства (180 с)",
        "timed out waiting to read the config from the device (180 s)",
    )
    .into())
}

/// Device LED config summary, waiting for the daemon's queued read.
pub async fn load_led_config(force: bool) -> Result<String, String> {
    poll_config_summary(
        force,
        CONFIG_READ_POLLS,
        CONFIG_POLL_INTERVAL,
        |force| async move {
            match req(Request::GetLedConfig { force }, Duration::from_secs(2)).await {
                Ok(resp) if resp.ok => resp.led_summary.ok_or_else(|| {
                    crate::i18n::tr(
                        "сервис не вернул LED-конфиг",
                        "the service did not return the LED config",
                    )
                    .to_string()
                }),
                Ok(resp) => Err(resp.error.unwrap_or_else(|| {
                    crate::i18n::tr("сервис ответил ошибкой", "the service returned an error")
                        .into()
                })),
                Err(e) => Err(e),
            }
        },
    )
    .await
}

/// Main device config summary, waiting for the daemon's queued read.
pub async fn load_device_config(force: bool) -> Result<String, String> {
    poll_config_summary(
        force,
        CONFIG_READ_POLLS,
        CONFIG_POLL_INTERVAL,
        |force| async move {
            match req(Request::GetDeviceConfig { force }, Duration::from_secs(2)).await {
                Ok(resp) if resp.ok => resp.device_summary.ok_or_else(|| {
                    crate::i18n::tr(
                        "сервис не вернул конфиг устройства",
                        "the service did not return the device config",
                    )
                    .to_string()
                }),
                Ok(resp) => Err(resp.error.unwrap_or_else(|| {
                    crate::i18n::tr("сервис ответил ошибкой", "the service returned an error")
                        .into()
                })),
                Err(e) => Err(e),
            }
        },
    )
    .await
}

/// Wait for the daemon's queued sleep-timeout read/operation and return the
/// confirmed minutes value. `force` applies to the first request only.
async fn poll_sleep_timeout(force: bool) -> Result<u8, String> {
    let mut force = force;
    for poll in 0..CONFIG_READ_POLLS {
        let resp = req(Request::GetSleepTimeout { force }, Duration::from_secs(2)).await;
        match resp {
            Ok(resp) if resp.ok => {
                return resp.sleep_timeout_minutes.ok_or_else(|| {
                    crate::i18n::tr(
                        "сервис не вернул значение таймера сна",
                        "the service did not return the sleep timer value",
                    )
                    .to_string()
                });
            }
            Ok(resp) => {
                let e = resp.error.unwrap_or_else(|| {
                    crate::i18n::tr("сервис ответил ошибкой", "the service returned an error")
                        .into()
                });
                if is_being_read_error(&e) {
                    if poll + 1 >= CONFIG_READ_POLLS {
                        break;
                    }
                    force = false;
                    tokio::time::sleep(CONFIG_POLL_INTERVAL).await;
                } else {
                    return Err(e);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(crate::i18n::tr(
        "превышено время ожидания чтения таймера сна из устройства (180 с)",
        "timed out waiting to read the sleep timer from the device (180 s)",
    )
    .into())
}

/// DInput auto-sleep timeout (minutes; 0 = never) of the controller,
/// waiting for the daemon's queued hardware status read.
pub async fn load_sleep_timeout(force: bool) -> Result<u8, String> {
    poll_sleep_timeout(force).await
}

/// Set the auto-sleep timeout through the daemon (safety model: backup of the
/// old value → journal → write → read-back → rollback). Returns the value
/// confirmed by read-back.
pub async fn set_sleep_timeout(minutes: u8) -> Result<u8, String> {
    match req(Request::SetSleepTimeout { minutes }, Duration::from_secs(2)).await {
        Ok(resp) if resp.ok => poll_sleep_timeout(false).await,
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr(
                "сервис отклонил запись таймера сна",
                "the service rejected writing the sleep timer",
            )
            .into()
        })),
        Err(e) => Err(e),
    }
}

/// Wait for the LED write to actually complete in the daemon.
/// SetLed* in IPC responds immediately once the operation is queued,
/// while the write itself (backup, 50 packets, read-back) takes seconds
/// in the daemon session. Until it completes, GetLedConfig returns a
/// "being read" error; afterwards — the finished summary on success or the operation's
/// error text on failure (the daemon puts it into device_op_error).
/// The sleep is async: the runtime thread is not blocked (audit P2).
async fn wait_led_write_done() -> Result<(), String> {
    // Consecutive transport errors abort the wait (audit stage 4):
    // the daemon dying mid-write previously meant a full-length wait.
    let mut transport_errors = 0u32;
    for _ in 0..360 {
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
                let e = resp.error.unwrap_or_else(|| {
                    crate::i18n::tr("сервис ответил ошибкой", "the service returned an error")
                        .into()
                });
                if is_being_read_error(&e) {
                    continue;
                }
                return Err(e);
            }
            Err(e) => {
                transport_errors += 1;
                if transport_errors >= 4 {
                    return Err(crate::tr_format!(
                        "сервис недоступен во время ожидания записи LED: {e}",
                        "service unavailable while waiting for the LED write: {e}"
                    ));
                }
            }
        }
    }
    Err(crate::i18n::tr(
        "превышено время ожидания записи LED (180 с)",
        "timed out waiting for the LED write (180 s)",
    )
    .into())
}

/// Writing LED steady via the daemon (safety model: backup → write →
/// read-back → rollback on mismatch). Returns Ok only after
/// the operation actually completes in the daemon session, not after
/// it is queued.
pub async fn set_led_steady(rgb: [u8; 3], brightness: Option<u8>) -> Result<(), String> {
    match req(
        Request::SetLedSteady { rgb, brightness },
        Duration::from_secs(2),
    )
    .await
    {
        Ok(resp) if resp.ok => wait_led_write_done().await,
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr(
                "сервис отклонил запись LED",
                "the service rejected writing LED settings",
            )
            .into()
        })),
        Err(e) => Err(e),
    }
}

/// Writing LED streamlined via the daemon; waiting for completion —
/// same as in set_led_steady.
pub async fn set_led_streamlined(speed: u8, brightness: Option<u8>) -> Result<(), String> {
    match req(
        Request::SetLedStreamlined { speed, brightness },
        Duration::from_secs(2),
    )
    .await
    {
        Ok(resp) if resp.ok => wait_led_write_done().await,
        Ok(resp) => Err(resp.error.unwrap_or_else(|| {
            crate::i18n::tr(
                "сервис отклонил запись LED",
                "the service rejected writing LED settings",
            )
            .into()
        })),
        Err(e) => Err(e),
    }
}

/// Audit 2026-12-13 (P3-8): file operations of the IPC client (profile
/// import/export). Socket calls are covered by flystation-ipc tests (mock server)
/// and flystation-cli (exit codes/guard on a mock socket).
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

        // Syntactically valid TOML, but a profile without layers does not pass
        // the engine's validation.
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

        // Nested directories are created on demand.
        let nested = path.with_extension("nested").join("file.toml");
        export_profile_file(nested.display().to_string(), VALID_PROFILE.into())
            .await
            .expect("экспорт создаёт вложенные каталоги");
        assert_eq!(std::fs::read_to_string(&nested).unwrap(), VALID_PROFILE);
        std::fs::remove_dir_all(path.with_extension("nested")).ok();

        // A target that is a directory cannot be written.
        let dir_target = path.parent().unwrap().to_path_buf();
        let err = export_profile_file(dir_target.display().to_string(), VALID_PROFILE.into())
            .await
            .expect_err("каталог вместо файла — ошибка");
        assert!(err.contains("не удалось записать"), "{err}");
    }

    #[tokio::test]
    async fn poll_config_summary_waits_for_being_read_then_succeeds() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let calls = Arc::new(AtomicUsize::new(0));
        let forces = Arc::new(std::sync::Mutex::new(Vec::new()));
        let calls2 = calls.clone();
        let forces2 = forces.clone();
        let result = poll_config_summary(true, 10, Duration::from_millis(1), move |force| {
            let calls = calls2.clone();
            let forces = forces2.clone();
            async move {
                forces.lock().unwrap().push(force);
                if calls.fetch_add(1, Ordering::SeqCst) < 3 {
                    Err("LED читается из устройства, повторите через секунду".to_string())
                } else {
                    Ok("summary".to_string())
                }
            }
        })
        .await;
        assert_eq!(result.unwrap(), "summary");
        // `force` is passed on the first poll only.
        assert_eq!(*forces.lock().unwrap(), vec![true, false, false, false]);
    }

    #[tokio::test]
    async fn poll_config_summary_returns_real_error_and_times_out() {
        let err = poll_config_summary(false, 10, Duration::from_millis(1), |_| async {
            Err::<String, _>("устройство не отвечает".to_string())
        })
        .await
        .unwrap_err();
        assert_eq!(err, "устройство не отвечает");
        let err = poll_config_summary(false, 3, Duration::from_millis(1), |_| async {
            Err::<String, _>("конфиг читается из устройства, повторите через секунду".to_string())
        })
        .await
        .unwrap_err();
        assert!(err.contains("превышено время ожидания"), "{err}");
    }
}
