//! FlyStation daemon: passthrough с exclusive grab, hotplug, FF-passthrough.
//!
//! Захватывает физический hidraw (SDL/Steam его не видят), создаёт виртуальный пад,
//! пересылает ввод и вибрацию. При переподключении устройства — автоматически
//! переоткрывает. Остановка — Ctrl-C / SIGTERM (systemd).

mod ipc;
mod logging;

use crate::ipc::{DeviceConfigOp, IpcServer, SharedState};
use input_engine::engine::Engine;
use input_engine::profile::Profile;
use platform::{HotplugMonitor, OutputBackend, PhysicalMouse, VirtualKeyboard, VirtualMouse};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let _guard = logging::init()?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "flystationd starting");

    let _instance = flystation_ipc::SingleInstance::acquire()?;
    let shared_state = Arc::new(Mutex::new(SharedState::default()));
    IpcServer::bind(shared_state.clone())?.spawn();

    let shutdown = Arc::new(AtomicBool::new(false));
    {
        let s = shutdown.clone();
        ctrlc::set_handler(move || {
            s.store(true, Ordering::SeqCst);
        })?;
    }

    // udev-hotplug поверх polling: события видны сразу и пишутся в лог;
    // если монитор недоступен — демон продолжает работать на опросе.
    #[cfg(target_os = "linux")]
    let mut hotplug = match platform::linux::UdevHotplug::new() {
        Ok(m) => Some(m),
        Err(e) => {
            tracing::warn!(error = %e, "udev-hotplug недоступен, остаёмся на polling discovery");
            None
        }
    };

    while !shutdown.load(Ordering::SeqCst) {
        #[cfg(target_os = "linux")]
        if let Some(m) = hotplug.as_mut() {
            while let Some(ev) = m.next_event() {
                tracing::info!(?ev, "hotplug-событие (udev)");
            }
        }
        let path = match find_vendor_path() {
            Some(p) => p,
            None => {
                tracing::debug!("устройство не найдено, ожидание...");
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        if let Err(e) = run_session(&path, &shutdown, &shared_state) {
            tracing::warn!(error = %e, "сессия завершена, переподключение...");
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    tracing::info!("flystationd остановлен");
    Ok(())
}

/// Путь к vendor-интерфейсу первого Flydigi V1: выбор по usage page
/// 0xFFA0 (см. `flydigi_proto::discovery::vendor_device`), а не по номеру
/// интерфейса.
fn find_vendor_path() -> Option<String> {
    let devices = flydigi_proto::discovery::list().ok()?;
    flydigi_proto::discovery::vendor_path(&devices)
}

#[cfg(target_os = "linux")]
fn run_session(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    let result = run_session_inner(path, shutdown, shared_state);
    // Как бы сессия ни завершилась, IPC не должен показывать устаревшее
    // «устройство подключено» и отдавать чужие device info / rumble.
    if let Ok(mut s) = shared_state.lock() {
        s.device_connected = false;
        s.device_path = None;
        s.device_info = None;
        s.live_state = None;
        s.pending_rumble = None;
        if s.pending_device_op.is_some() || s.device_op_busy {
            s.device_op_error =
                Some("устройство отключено во время операции с конфигом".to_string());
        }
        s.pending_device_op = None;
        s.device_op_busy = false;
        s.led_summary = None;
        s.device_summary = None;
        s.frames_hz = 0;
        s.latency_p50_us = 0;
        s.latency_p95_us = 0;
        s.latency_max_us = 0;
    }
    result
}

#[cfg(target_os = "linux")]
fn run_session_inner(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    let mut hid = platform::linux::HidRaw::open(path)
        .map_err(|e| anyhow::anyhow!("open/grab {path}: {e}"))?;
    let backend = platform::linux::LinuxOutput;
    let mut pad = backend
        .create_pad(vdev::PadModel::Xbox360)
        .map_err(|e| anyhow::anyhow!("create_pad: {e}"))?;
    let mut keyboard: Option<Box<dyn VirtualKeyboard>> = match backend.create_keyboard() {
        Ok(k) => Some(k),
        Err(e) => {
            tracing::warn!(error = %e, "виртуальная клавиатура недоступна: Key-действия профиля будут пропущены");
            None
        }
    };
    let mut mouse: Option<Box<dyn VirtualMouse>> = match backend.create_mouse() {
        Ok(m) => Some(m),
        Err(e) => {
            tracing::warn!(error = %e, "виртуальная мышь недоступна: MouseButton-действия профиля будут пропущены");
            None
        }
    };
    // Физическая мышь нужна только для mouse->stick; если её нет или
    // нет прав на /dev/input/event*, демон продолжает работать без неё.
    let mut physical_mouse: Option<Box<dyn PhysicalMouse>> = match backend.create_physical_mouse() {
        Ok(m) => Some(m),
        Err(e) => {
            tracing::warn!(error = %e, "физическая мышь недоступна: mouse->stick будет пропущен");
            None
        }
    };
    let (mut engine, mut applied_profile_toml) = engine_from_shared(shared_state);
    tracing::info!(profile = %engine.profile().name, "passthrough активен (grab + виртуальный пад)");
    if let Ok(mut s) = shared_state.lock() {
        s.device_connected = true;
        s.device_path = Some(path.to_string());
    }
    // Device info для IPC-клиентов: ответ 0xEC поймает основной цикл ниже.
    hid.write(&flydigi_proto::v1::device_info_request())?;

    // Детект зависания потока: vendor-интерфейс стримит безусловно
    // (~1000 Гц донгл / ~500 Гц провод), поэтому молчание дольше порога —
    // не норма, а зависший поток или отключение. Сессия завершается,
    // внешний цикл переоткроет устройство.
    const STALL_TIMEOUT: Duration = Duration::from_secs(3);
    // Метрики латентности: report ts (hidraw read) → pad.send выполнен.
    // Раз в секунду: p50/p95/max, частота, максимальный размер батча.
    const METRICS_INTERVAL: Duration = Duration::from_secs(1);
    let mut metrics = platform::linux::LatencyMetrics::new();
    let mut last_input = Instant::now();
    let mut last_metrics = Instant::now();
    let mut ipc_rumble_active = false;
    let mut ipc_rumble_until: Option<Instant> = None;
    let mut combo_rumble_active = false;
    let mut combo_rumble_until: Option<Instant> = None;
    let mut buf = [0u8; 64];
    while !shutdown.load(Ordering::SeqCst) {
        apply_pending_profile(&mut engine, &mut applied_profile_toml, shared_state);
        execute_device_op(&mut hid, shared_state);
        let n = hid.read_timeout(&mut buf, 5)?;
        if n > 0 {
            last_input = Instant::now();
            if let Some(mut s) = flydigi_proto::v1::parse_input(&buf[..n]) {
                s.timestamp_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                if let Some(pm) = physical_mouse.as_mut() {
                    match pm.poll_delta() {
                        Ok((dx, dy)) if (dx, dy) != (0, 0) => {
                            engine.feed_mouse_delta(dx, dy);
                        }
                        Ok(_) => {}
                        Err(e) => {
                            tracing::warn!(error = %e, "не удалось прочитать физическую мышь, отключаю mouse->stick до следующей сессии");
                            physical_mouse = None;
                        }
                    }
                }
                let out = engine.process(&s, s.timestamp_ms);
                if let Ok(mut shared) = shared_state.lock() {
                    shared.live_state = Some(flystation_ipc::LiveState {
                        buttons: input_engine::engine::ALL_BUTTONS
                            .iter()
                            .filter(|(_, flag)| s.buttons.contains(*flag))
                            .map(|(name, _)| name.to_string())
                            .collect(),
                        hat: format!("{:?}", s.hat),
                        lx: s.lx,
                        ly: s.ly,
                        rx: s.rx,
                        ry: s.ry,
                        lt: s.lt,
                        rt: s.rt,
                        gyro: s.gyro,
                        accel: s.accel,
                        battery: s.battery,
                        active_layer: out.active_layer.clone(),
                        timestamp_ms: s.timestamp_ms,
                    });
                }
                pad.send(&out.pad)?;
                if let Some(slot) = out.slot_request {
                    match crate::ipc::load_slot_profile(slot) {
                        Some(p) => {
                            tracing::info!(slot, profile = %p.name, "слот профиля запрошен движком");
                            if let Ok(mut shared) = shared_state.lock() {
                                shared.pending_profile = Some(p);
                            }
                        }
                        None => {
                            tracing::warn!(slot, "слот профиля не задан или профиль невалиден");
                        }
                    }
                }
                for ev in &out.rumble_events {
                    hid.write(&flydigi_proto::v1::rumble_packet(
                        ev.left,
                        ev.right,
                        ev.left_trigger,
                        ev.right_trigger,
                    ))?;
                    combo_rumble_active = true;
                    combo_rumble_until =
                        Some(Instant::now() + Duration::from_millis(ev.duration_ms));
                }
                if let Some(kb) = keyboard.as_mut() {
                    for ev in &out.key_events {
                        if let Err(e) = kb.send_key(&ev.code, ev.pressed) {
                            tracing::warn!(error = %e, code = %ev.code, "не удалось отправить клавишу");
                        }
                    }
                }
                if let Some(mouse) = mouse.as_mut() {
                    for ev in &out.mouse_events {
                        if let Err(e) = mouse.send_button(&ev.button, ev.pressed) {
                            tracing::warn!(error = %e, button = %ev.button, "не удалось отправить кнопку мыши");
                        }
                    }
                    if out.mouse_move != (0, 0) {
                        if let Err(e) = mouse.move_by(out.mouse_move.0, out.mouse_move.1) {
                            tracing::warn!(error = %e, "не удалось двигать виртуальную мышь");
                        }
                    }
                }
                metrics.observe(last_input.elapsed());
            } else if flydigi_proto::v1::is_info_response(&buf[..n]) {
                let i = flydigi_proto::v1::parse_device_info(&buf[..n]);
                if let Ok(mut shared) = shared_state.lock() {
                    shared.device_info = Some(flystation_ipc::DeviceInfo {
                        device_type: i.device_type as u16,
                        firmware: i.firmware as u16,
                        battery: i.battery as u8,
                        cpu: i.cpu as u8,
                        connection: i.connection as u8,
                        sensor: i.sensor as u8,
                        mac: i.mac,
                    });
                }
            }
        } else if last_input.elapsed() > STALL_TIMEOUT {
            anyhow::bail!("поток ввода завис: нет входных репортов дольше {STALL_TIMEOUT:?}");
        }
        // IPC-rumble от CLI/UI: применяем один раз, останавливаем по истечении срока.
        let pending_rumble = shared_state
            .lock()
            .ok()
            .and_then(|s| s.pending_rumble.clone());
        if let Some(req) = pending_rumble {
            if Instant::now() >= req.until {
                if ipc_rumble_active {
                    hid.write(&flydigi_proto::v1::rumble_packet(0, 0, 0, 0))?;
                    ipc_rumble_active = false;
                    ipc_rumble_until = None;
                }
                if let Ok(mut s) = shared_state.lock() {
                    if s.pending_rumble.as_ref().map(|r| r.until) == Some(req.until) {
                        s.pending_rumble = None;
                    }
                }
            } else if !ipc_rumble_active || ipc_rumble_until != Some(req.until) {
                hid.write(&flydigi_proto::v1::rumble_packet(
                    req.left,
                    req.right,
                    req.left_trigger,
                    req.right_trigger,
                ))?;
                ipc_rumble_active = true;
                ipc_rumble_until = Some(req.until);
            }
        }
        // Rumble от комбо (p4-3/p4-7): стоп по истечении длительности шага.
        if combo_rumble_active {
            if let Some(until) = combo_rumble_until {
                if Instant::now() >= until {
                    hid.write(&flydigi_proto::v1::rumble_packet(0, 0, 0, 0))?;
                    combo_rumble_active = false;
                    combo_rumble_until = None;
                }
            }
        }
        if let Some(cmd) = pad.poll_ff()? {
            // Каналы раздельные: триггеры — не копия основных моторов.
            let l = (cmd.left >> 8) as u8;
            let r = (cmd.right >> 8) as u8;
            let lt = (cmd.left_trigger >> 8) as u8;
            let rt = (cmd.right_trigger >> 8) as u8;
            hid.write(&flydigi_proto::v1::rumble_packet(l, r, lt, rt))?;
        }
        if last_metrics.elapsed() >= METRICS_INTERVAL {
            last_metrics = Instant::now();
            let (hz, p50, p95, max) = metrics.snapshot_and_reset();
            tracing::info!(
                frames_hz = hz,
                p50_us = p50,
                p95_us = p95,
                max_us = max,
                "латентность: read→send"
            );
            if let Ok(mut s) = shared_state.lock() {
                s.frames_hz = hz;
                s.latency_p50_us = p50;
                s.latency_p95_us = p95;
                s.latency_max_us = max;
            }
        }
    }
    Ok(())
}

/// Чтение блоба конфига с hidraw сессии (команды 235/229).
/// Устройство игнорирует запрос сразу после предыдущей передачи,
/// поэтому при неудаче — пауза 300 мс и повтор, до 3 попыток (как в CLI).
#[cfg(target_os = "linux")]
fn read_blob_from_hid(
    hid: &mut platform::linux::HidRaw,
    led: bool,
    config_id: u8,
) -> anyhow::Result<Vec<u8>> {
    use flydigi_proto::config::{read_config_request, ConfigReader};
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(300));
        }
        hid.write(&read_config_request(led, config_id))?;
        let mut reader = ConfigReader::new(led);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0u8; 64];
        while Instant::now() < deadline {
            let n = hid.read_timeout(&mut buf, 500)?;
            if n == 0 {
                continue;
            }
            reader.feed(&buf[..n], led);
            if reader.is_finished() {
                break;
            }
        }
        if let Some(data) = reader.data() {
            return Ok(data.to_vec());
        }
        tracing::warn!(attempt, led, "чтение конфига не собралось, повтор запроса");
    }
    anyhow::bail!("устройство не прислало все пакеты конфига за 3 попытки")
}

/// Запись блоба пакетами 234/231 с ожиданием ACK (как в CLI фазы 5).
#[cfg(target_os = "linux")]
fn write_blob_to_hid(
    hid: &mut platform::linux::HidRaw,
    data: &[u8],
    config_id: u8,
    led: bool,
) -> anyhow::Result<()> {
    use flydigi_proto::config::{write_ack, ConfigWriteSession};
    let mut session = ConfigWriteSession::new(data, config_id, led);
    let mut buf = [0u8; 64];
    while !session.is_finished() {
        let packet = *session
            .next_packet()
            .expect("пакет есть, пока сессия не завершена");
        hid.write(&packet)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut acked = false;
        while Instant::now() < deadline {
            let n = hid.read_timeout(&mut buf, 200)?;
            if n == 0 {
                continue;
            }
            if let Some(ack) = write_ack(&buf[..n], led) {
                if session.on_ack(ack) {
                    acked = true;
                    break;
                }
            }
        }
        if !acked && !session.on_timeout() {
            anyhow::bail!(
                "устройство не подтвердило пакет {} из {} (ACK не пришёл, повторы исчерпаны)",
                session.index() + 1,
                session.parcel_count()
            );
        }
    }
    Ok(())
}

/// Сравнение записанного блоба с read-back: общий префикс обязан
/// совпасть, хвосты за его пределами — быть нулевыми (как в CLI).
#[cfg(target_os = "linux")]
fn config_blobs_match(written: &[u8], readback: &[u8]) -> bool {
    let n = written.len().min(readback.len());
    written[..n] == readback[..n]
        && written[n..].iter().all(|b| *b == 0)
        && readback[n..].iter().all(|b| *b == 0)
}

#[cfg(target_os = "linux")]
fn led_backup_path() -> std::path::PathBuf {
    let base = dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("flystation")
        .join("device-backups");
    let _ = std::fs::create_dir_all(&base);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    base.join(format!("led-{stamp}.bin"))
}

/// Safety-запись LED (Фаза 5): бэкап в файл → запись → read-back →
/// откат записью бэкапа при несовпадении.
#[cfg(target_os = "linux")]
fn apply_led_safely(hid: &mut platform::linux::HidRaw, new_blob: &[u8]) -> Result<(), String> {
    let backup = read_blob_from_hid(hid, true, 0).map_err(|e| e.to_string())?;
    let path = led_backup_path();
    std::fs::write(&path, &backup)
        .map_err(|e| format!("не удалось сохранить бэкап LED {}: {e}", path.display()))?;
    tracing::info!(path = %path.display(), bytes = backup.len(), "бэкап LED перед записью из GUI");
    write_blob_to_hid(hid, new_blob, 0, true).map_err(|e| e.to_string())?;
    let readback = read_blob_from_hid(hid, true, 0).map_err(|e| e.to_string())?;
    if config_blobs_match(new_blob, &readback) {
        return Ok(());
    }
    tracing::warn!("read-back LED не совпал, откат к бэкапу");
    let _ = write_blob_to_hid(hid, &backup, 0, true);
    Err("read-back не совпал с записанным LED-блобом; выполнен откат к бэкапу".to_string())
}

#[cfg(target_os = "linux")]
fn led_summary(cfg: &flydigi_proto::config::LedConfig, bytes: usize) -> String {
    let colors: Vec<String> = cfg
        .units
        .iter()
        .enumerate()
        .filter(|(_, u)| **u != [0, 0, 0])
        .take(12)
        .map(|(i, u)| format!("#{i}: {:02X}{:02X}{:02X}", u[0], u[1], u[2]))
        .collect();
    format!(
        "LED-конфиг устройства ({bytes} байт)\nверсия: {}.{}\nрежим (mode): {}\nяркость (light_scale): {}\nrgb_num: {}\nloop: {}..={}, время {}\nнечёрные юниты: {}",
        cfg.version[0],
        cfg.version[1],
        cfg.mode,
        cfg.light_scale,
        cfg.rgb_num,
        cfg.loop_start,
        cfg.loop_end,
        cfg.loop_time,
        if colors.is_empty() {
            "нет".to_string()
        } else {
            colors.join(", ")
        }
    )
}

#[cfg(target_os = "linux")]
fn device_summary(cfg: &flydigi_proto::config::DeviceConfig) -> String {
    format!(
        "Основной конфиг устройства\nверсия: {}.{}\nдлина пакета: {}\nбазовый LED: режим {}, период {}, яркость {}, цвета {:02X?} и {:02X?}\nкривые: левый стик {:?}; правый стик {:?}; LT {:?}; RT {:?}\nmotion устройства: {:?}\nмоторы: {:?}\nхвост макросов: {} байт",
        cfg.version[0],
        cfg.version[1],
        cfg.package_length,
        cfg.led.mode,
        cfg.led.period,
        cfg.led.light,
        cfg.led.color0,
        cfg.led.color1,
        cfg.left_curve,
        cfg.right_curve,
        cfg.left_trigger_curve,
        cfg.right_trigger_curve,
        cfg.motion,
        cfg.motor,
        cfg.macro_tail.len()
    )
}

/// Выполнение одной queued-операции конфига из IPC (этап 6.5).
/// Операция блокирует цикл сессии на секунды — это осознанно:
/// передача конфига и поток ввода делят один vendor-интерфейс,
/// а чтение/запись из второго владельца HID недопустимы.
#[cfg(target_os = "linux")]
fn execute_device_op(hid: &mut platform::linux::HidRaw, shared_state: &Arc<Mutex<SharedState>>) {
    let op = {
        let Ok(mut s) = shared_state.lock() else {
            return;
        };
        if s.device_op_busy {
            return;
        }
        let Some(op) = s.pending_device_op.take() else {
            return;
        };
        s.device_op_busy = true;
        s.device_op_error = None;
        op
    };
    let (is_led, result): (bool, Result<String, String>) = match op {
        DeviceConfigOp::ReadLed => (
            true,
            read_blob_from_hid(hid, true, 0)
                .map_err(|e| e.to_string())
                .and_then(|blob| {
                    flydigi_proto::config::parse_led_config(&blob)
                        .map(|cfg| led_summary(&cfg, blob.len()))
                }),
        ),
        DeviceConfigOp::ReadDevice => (
            false,
            read_blob_from_hid(hid, false, 0)
                .map_err(|e| e.to_string())
                .and_then(|blob| {
                    flydigi_proto::config::parse_config(&blob).map(|cfg| device_summary(&cfg))
                }),
        ),
        DeviceConfigOp::SetLedSteady { rgb, brightness } => (
            true,
            (|| {
                let blob = read_blob_from_hid(hid, true, 0).map_err(|e| e.to_string())?;
                let mut cfg = flydigi_proto::config::parse_led_config(&blob)?;
                cfg.set_steady(rgb, brightness.unwrap_or(cfg.light_scale));
                let new_blob = flydigi_proto::config::serialize_led_write_blob(&cfg);
                apply_led_safely(hid, &new_blob)?;
                let back = read_blob_from_hid(hid, true, 0).map_err(|e| e.to_string())?;
                let cfg = flydigi_proto::config::parse_led_config(&back)?;
                Ok(led_summary(&cfg, back.len()))
            })(),
        ),
        DeviceConfigOp::SetLedStreamlined { speed, brightness } => (
            true,
            (|| {
                let blob = read_blob_from_hid(hid, true, 0).map_err(|e| e.to_string())?;
                let mut cfg = flydigi_proto::config::parse_led_config(&blob)?;
                cfg.set_streamlined(speed, brightness.unwrap_or(cfg.light_scale));
                let new_blob = flydigi_proto::config::serialize_led_write_blob(&cfg);
                apply_led_safely(hid, &new_blob)?;
                let back = read_blob_from_hid(hid, true, 0).map_err(|e| e.to_string())?;
                let cfg = flydigi_proto::config::parse_led_config(&back)?;
                Ok(led_summary(&cfg, back.len()))
            })(),
        ),
    };
    if let Ok(mut s) = shared_state.lock() {
        s.device_op_busy = false;
        match result {
            Ok(summary) => {
                if is_led {
                    s.led_summary = Some(summary);
                } else {
                    s.device_summary = Some(summary);
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "операция с конфигом устройства не удалась");
                s.device_op_error = Some(e);
                if is_led {
                    s.led_summary = None;
                } else {
                    s.device_summary = None;
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn engine_from_shared(shared_state: &Arc<Mutex<SharedState>>) -> (Engine, Option<String>) {
    let pending = shared_state
        .lock()
        .ok()
        .and_then(|s| s.pending_profile.clone());
    if let Some(p) = pending {
        match Profile::from_toml(&p.toml) {
            Ok(profile) if profile.validate().is_ok() => {
                if let Ok(mut s) = shared_state.lock() {
                    s.active_profile_name = Some(profile.name.clone());
                }
                return (Engine::new(profile), Some(p.toml));
            }
            _ => {
                tracing::warn!(profile = %p.name, "pending-профиль невалиден, использую default");
            }
        }
    }
    (Engine::new(Profile::default()), None)
}

#[cfg(target_os = "linux")]
fn apply_pending_profile(
    engine: &mut Engine,
    applied_toml: &mut Option<String>,
    shared_state: &Arc<Mutex<SharedState>>,
) {
    let pending = shared_state
        .lock()
        .ok()
        .and_then(|s| s.pending_profile.clone());
    let Some(p) = pending else {
        return;
    };
    if applied_toml.as_deref() == Some(p.toml.as_str()) {
        return;
    }
    match Profile::from_toml(&p.toml) {
        Ok(profile) if profile.validate().is_ok() => {
            tracing::info!(profile = %profile.name, "горячая замена профиля в сессии");
            if let Ok(mut s) = shared_state.lock() {
                s.active_profile_name = Some(profile.name.clone());
            }
            engine.set_profile(profile);
            *applied_toml = Some(p.toml);
        }
        _ => {
            tracing::warn!(profile = %p.name, "pending-профиль отклонён при горячей замене");
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn run_session(
    _path: &str,
    _shutdown: &AtomicBool,
    _shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    anyhow::bail!("демон пока реализован только для Linux")
}
