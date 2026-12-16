//! FlyStation daemon: passthrough with exclusive grab, hotplug, FF passthrough.
//!
//! Grabs the physical hidraw (SDL/Steam don't see it), creates a virtual pad,
//! forwards input and rumble. Reopens automatically when the device is
//! reconnected. Shutdown via Ctrl-C / SIGTERM (systemd).
//!
//! The implementation is Linux-only (evdev/uinput/udev, Unix socket IPC): on
//! other OSes `main` exits with an explicit error (audit 2026-12-10, stage 6;
//! Windows — Phase 9: ViGEm/HidHide/named pipes on top of the same PAL traits).

#[cfg(target_os = "linux")]
mod device_op;
#[cfg(target_os = "linux")]
mod hid_visibility;
#[cfg(target_os = "linux")]
mod ipc;
mod logging;

#[cfg(target_os = "linux")]
use crate::ipc::{IpcServer, SharedState};
#[cfg(target_os = "linux")]
use input_engine::engine::Engine;
#[cfg(target_os = "linux")]
use input_engine::profile::Profile;
#[cfg(target_os = "linux")]
use platform::{HotplugMonitor, OutputBackend, PhysicalMouse, VirtualKeyboard, VirtualMouse};
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "linux")]
use std::sync::{Arc, Mutex};
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let _guard = logging::init()?;
    // Audit 2026-12-10, stage 6: standalone Windows is not supported —
    // an honest error instead of pretending to work without sessions and IPC.
    #[cfg(not(target_os = "linux"))]
    anyhow::bail!(
        "flystationd автономно поддерживается только на Linux (Windows — Фаза 9: ViGEm/HidHide/named pipes)"
    );
    #[cfg(target_os = "linux")]
    run_daemon()
}

#[cfg(target_os = "linux")]
fn run_daemon() -> anyhow::Result<()> {
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "flystationd starting");

    // Config backup retention at startup (audit 2026-12-13, P2-4);
    // the active journal's backup is protected inside prune_backups.
    device_op::prune_default_backups();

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

    // udev hotplug on top of polling: events are visible immediately and logged;
    // if the monitor is unavailable the daemon keeps working on polling.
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
        if let Some(p) = find_vendor_path() {
            if let Err(e) = run_session(&p, &shutdown, &shared_state) {
                tracing::warn!(error = %e, "сессия завершена, переподключение...");
            }
        } else if let Some(p) = find_switch_path() {
            if let Err(e) = run_switch_session(&p, &shutdown, &shared_state) {
                tracing::warn!(error = %e, "сессия Switch Pro завершена, переподключение...");
            }
        } else if let Some(p) = find_xinput_path() {
            if let Err(e) = run_xinput_session(&p, &shutdown, &shared_state) {
                tracing::warn!(error = %e, "сессия XInput завершена, переподключение...");
            }
        } else if let Some((kind, p, motion)) = find_sony_path() {
            if let Err(e) = run_sony_session(kind, &p, motion.as_deref(), &shutdown, &shared_state)
            {
                tracing::warn!(error = %e, "сессия Sony завершена, переподключение...");
            }
        } else {
            tracing::debug!("устройство не найдено, ожидание...");
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    tracing::info!("flystationd остановлен");
    Ok(())
}

/// Path to the vendor interface of the first Flydigi V1: selected by usage
/// page 0xFFA0 (see `flydigi_proto::discovery::vendor_device`), not by
/// interface number.
#[cfg(target_os = "linux")]
fn find_vendor_path() -> Option<String> {
    let devices = flydigi_proto::discovery::list().ok()?;
    flydigi_proto::discovery::vendor_path(&devices)
}

/// Path to the Nintendo Switch Pro Controller hidraw (057e:2009).
#[cfg(target_os = "linux")]
fn find_switch_path() -> Option<String> {
    let devices = flydigi_proto::discovery::list().ok()?;
    flydigi_proto::discovery::switch_path(&devices)
}

#[cfg(target_os = "linux")]
fn find_xinput_path() -> Option<std::path::PathBuf> {
    platform::linux::find_xinput_path()
}

/// Sony controller (DS4/DualSense/Edge) among hid-playstation evdev nodes:
/// (model, gamepad node, Motion Sensors node if present).
#[cfg(target_os = "linux")]
fn find_sony_path() -> Option<(
    flydigi_proto::sony::SonyKind,
    std::path::PathBuf,
    Option<std::path::PathBuf>,
)> {
    platform::linux::find_sony_paths()
}

/// Whether the analog values changed enough to record a new snapshot (deadband):
/// sticks > 256 i16 (~0.8% of travel), triggers > 4. The first snapshot — always.
#[cfg(target_os = "linux")]
fn analog_changed(
    prev: Option<flystation_ipc::AnalogSample>,
    cur: flystation_ipc::AnalogSample,
) -> bool {
    match prev {
        None => true,
        Some(p) => {
            (p.lx as i32 - cur.lx as i32).abs() > 256
                || (p.ly as i32 - cur.ly as i32).abs() > 256
                || (p.rx as i32 - cur.rx as i32).abs() > 256
                || (p.ry as i32 - cur.ry as i32).abs() > 256
                || (p.lt as i32 - cur.lt as i32).abs() > 4
                || (p.rt as i32 - cur.rt as i32).abs() > 4
        }
    }
}

#[cfg(target_os = "linux")]
fn run_session(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    let result = run_session_inner(path, shutdown, shared_state);
    clear_session_state(shared_state);
    result
}

#[cfg(target_os = "linux")]
fn run_xinput_session(
    path: &std::path::Path,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    let result = (|| {
        let pad = platform::linux::XInputPad::open(path)
            .map_err(|e| anyhow::anyhow!("open XInput {}: {e}", path.display()))?;
        run_evdev_session_inner(pad, "xinput", "XInput", path, shutdown, shared_state)
    })();
    clear_session_state(shared_state);
    result
}

#[cfg(target_os = "linux")]
fn run_sony_session(
    kind: flydigi_proto::sony::SonyKind,
    path: &std::path::Path,
    motion_path: Option<&std::path::Path>,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    let result = (|| {
        let pad = platform::linux::SonyPad::open(path, motion_path)
            .map_err(|e| anyhow::anyhow!("open Sony {}: {e}", path.display()))?;
        run_evdev_session_inner(
            pad,
            kind.connected_kind(),
            kind.name(),
            path,
            shutdown,
            shared_state,
        )
    })();
    clear_session_state(shared_state);
    result
}

#[cfg(target_os = "linux")]
fn run_switch_session(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    let result = run_switch_session_inner(path, shutdown, shared_state);
    clear_session_state(shared_state);
    result
}

/// However the session ends, IPC must not show a stale "device connected"
/// or hand out someone else's device info / rumble.
#[cfg(target_os = "linux")]
fn clear_session_state(shared_state: &Arc<Mutex<SharedState>>) {
    let lock_result = shared_state.lock();
    if let Err(e) = &lock_result {
        tracing::error!(error = %e, "SharedState lock poisoned при завершении сессии");
    }
    if let Ok(mut s) = lock_result {
        s.device_connected = false;
        s.device_path = None;
        s.device_kind = String::new();
        s.device_info = None;
        s.live_state = None;
        s.pending_rumble = None;
        s.rumble_preview = None;
        if s.pending_device_op.is_some() || s.device_op_busy {
            let is_led = s
                .pending_device_op
                .as_ref()
                .map(|o| o.is_led())
                .unwrap_or(s.busy_device_op_is_led);
            let msg = "устройство отключено во время операции с конфигом".to_string();
            if is_led {
                s.led_op_error = Some(msg);
            } else {
                s.device_cfg_error = Some(msg);
            }
        }
        s.pending_device_op = None;
        s.pending_device_op_queued_at = None;
        s.device_op_busy = false;
        s.busy_device_op_is_led = true;
        s.led_summary = None;
        s.device_summary = None;
        s.led_blob = None;
        s.device_blob = None;
        // Without a device there is no applied profile either: the UI must not show
        // "profile applied" without a pad (audit 2026-12-13, P3-9). On reconnect
        // pending_profile will be applied and the name restored.
        s.active_profile_name = None;
        // Device disconnect lifts the output mute (protection against getting stuck).
        s.output_mute_until_ms = None;
        s.frames_hz = 0;
        s.latency_p50_us = 0;
        s.latency_p95_us = 0;
        s.latency_max_us = 0;
    }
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
    // The virtual pad is created by sync_output_pad according to the applied
    // profile's output_device; in native mode there is none.
    let mut pad: Option<Box<dyn platform::VirtualPad>> = None;
    let mut output_device = String::new();
    let mut output_attempt: Option<Instant> = None;
    let mut hid_visibility = hid_visibility::HidVisibility::default();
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
    // The physical mouse is only needed for mouse->stick; if it is absent or
    // there are no permissions for /dev/input/event*, the daemon keeps working without it.
    let mut physical_mouse: Option<Box<dyn PhysicalMouse>> = match backend.create_physical_mouse() {
        Ok(m) => Some(m),
        Err(e) => {
            tracing::warn!(error = %e, "физическая мышь недоступна: mouse->stick будет пропущен");
            None
        }
    };
    if let Ok(mut s) = shared_state.lock() {
        s.device_connected = true;
        s.device_path = Some(path.to_string());
        s.device_kind = "flydigi-v1".to_string();
    }
    let (mut engine, mut applied_profile_toml) = engine_from_shared(shared_state);
    tracing::info!(profile = %engine.profile().name, "passthrough активен (grab + виртуальный пад)");
    // Device info for IPC clients: the 0xEC response is caught by the main loop below.
    // The request is repeated until a response arrives: the dongle loses ~15% of packets,
    // a single request at startup is not enough (audit 2026-12-13, P1-1).
    hid.write(&flydigi_proto::v1::device_info_request())?;
    let mut info_received = false;
    let mut last_info_request = Instant::now();
    // VID/PID of the connected device — for the SDL-ignore warning
    // in native mode (audit 2026-12-13, P1-2). None if discovery did not
    // find the device by path (the warning is simply not emitted).
    let session_ids: Option<(u16, u16)> =
        flydigi_proto::discovery::list().ok().and_then(|devices| {
            devices
                .into_iter()
                .find(|d| d.path == path)
                .map(|d| (d.vid, d.pid))
        });
    let mut sdl_ignore_warned = false;
    let sdl_ignore_env = std::env::var("SDL_GAMECONTROLLER_IGNORE_DEVICES").unwrap_or_default();

    // Stream stall detection: the vendor interface streams unconditionally
    // (~1000 Hz dongle / ~500 Hz wired), so silence longer than the threshold
    // is not normal but a stalled stream or a disconnect. The session ends
    // and the outer loop reopens the device.
    const STALL_TIMEOUT: Duration = Duration::from_secs(3);
    // Latency metrics: report ts (hidraw read) → pad.send completed.
    // Once per second: p50/p95/max, rate, maximum batch size.
    const METRICS_INTERVAL: Duration = Duration::from_secs(1);
    // V1 motors (Vader 2/2P) auto-stop: active rumble is refreshed
    // every 50 ms, like Switch (see rumble_refresh_due).
    const RUMBLE_REFRESH: Duration = Duration::from_millis(50);
    // LiveState for the UI is built at monitor rate (~30 Hz), not
    // every frame: button names/layer are string allocations, no need
    // to do them at 1000 Hz (audit P2).
    const LIVE_INTERVAL: Duration = Duration::from_millis(33);
    let mut metrics = platform::linux::LatencyMetrics::new();
    let mut last_input = Instant::now();
    let mut last_metrics = Instant::now();
    let mut last_live: Option<Instant> = None;
    let mut last_frame: Option<Instant> = None;
    let mut ipc_rumble_until: Option<Instant> = None;
    // Host polling (SetPollingRate): target rate for processing the stream.
    // 0 — auto: every report as before. Otherwise the loop is paced by sleeping
    // until the period and drains the queue, processing only the last
    // input report of the period (intermediate ones do not make it into
    // the macro journal: a deliberate trade-off of the low rate).
    let mut poll_rate_hz: u16 = 0;
    let mut poll_last_cfg: Option<Instant> = None;
    let mut next_poll_at: Option<Instant> = None;
    // Macro recording: button transitions go into the IPC ring buffer;
    // output mute is read from SharedState at the live monitor rate.
    let mut prev_buttons = flydigi_proto::state::Buttons::empty();
    let mut muted = false;
    let mut was_muted = false;
    // Analog recording (sticks/triggers) while muted: time throttling
    // (~50 Hz) and deadband — see record_macro_input.
    let mut last_analog: Option<Instant> = None;
    let mut prev_analog: Option<flystation_ipc::AnalogSample> = None;
    // Single rumble arbiter: FF/IPC/combo are mixed; stopping one
    // source does not silence the others (audit P1).
    let mut mixer = platform::RumbleMixer::default();
    // V1 rumble refresh: the last sent command (l, r, lt, rt)
    // and its send time — for periodically resending active rumble.
    let mut current_rumble: (u8, u8, u8, u8) = (0, 0, 0, 0);
    let mut last_rumble_sent = Instant::now();
    // Device-config operation is a step-by-step state machine:
    // input keeps flowing between config packets (audit P3).
    let mut device_op: Option<device_op::DeviceOpRunner> = None;
    // Audit 2026-12-10 (stage 2): an unfinished write from the previous session
    // (intent journal) — emergency rollback to the backup first, then the queue.
    // Audit 2026-12-13 (P3-2): the rollback waits for the model confirmed by the
    // 0xEC response — LED/config blobs are not portable between V1 models (a V4P
    // journal on a Vader 2 caused an endless "rollback not confirmed"). While the
    // rollback waits, the config queue is not taken: a new write would overwrite the journal.
    let mut recovery_op: Option<ipc::DeviceConfigOp> = device_op::recovery_op();
    let recovery_model: Option<String> = device_op::recovery_journal_model();
    // V1 model: until the 0xEC response we behave as with a Vader 4 Pro
    // (previous behavior). The info response refines the button map, sensor
    // scales and config-write availability.
    let mut v1_model = flydigi_proto::v1::V1Model::Vader4Pro;
    let mut buf = [0u8; 64];
    while !shutdown.load(Ordering::SeqCst) {
        if let Some(batch) =
            apply_pending_profile(&mut engine, &mut applied_profile_toml, shared_state)
        {
            // A hot swap must send releases for everything the old profile
            // was holding, otherwise keys/buttons stick (audit P1).
            send_release_batch(&batch, &mut keyboard, &mut mouse, false);
        }
        sync_output_pad(
            &backend,
            &mut pad,
            &mut output_device,
            &engine.profile().output_device,
            &mut output_attempt,
        );
        // Native mode: the physical gamepad is visible to games, the grab is released,
        // and the game interface is returned to hid-generic by the helper
        // (on kernel 7.x hiding is a udev unbind, grab is unavailable).
        hid.set_grabbed(!input_engine::profile::is_native_output(
            &engine.profile().output_device,
        ));
        hid_visibility.sync(&engine.profile().output_device);
        if let Some((vid, pid)) = session_ids {
            hid_visibility::warn_if_native_sdl_ignored(
                vid,
                pid,
                &engine.profile().output_device,
                &sdl_ignore_env,
                &mut sdl_ignore_warned,
            );
        }
        // Re-request device info until a response arrives: with throttled polling
        // the response could have come in the same batch as input and been lost,
        // or the request itself could have vanished (P1-1).
        if info_retry_due(last_info_request, Instant::now(), info_received) {
            hid.write(&flydigi_proto::v1::device_info_request())?;
            last_info_request = Instant::now();
        }
        // Take the queued config operation from IPC: the session is the single
        // hidraw owner; no second process writes to the device.
        if device_op.is_none() && recovery_op.is_none() {
            let queued = shared_state.lock().ok().and_then(|mut s| {
                // TTL: do not run an operation that went stale in the queue (stage 2).
                ipc::expire_pending_device_op(&mut s, Instant::now());
                if s.device_op_busy {
                    return None;
                }
                let op = s.pending_device_op.take()?;
                s.pending_device_op_queued_at = None;
                s.device_op_busy = true;
                s.busy_device_op_is_led = op.is_led();
                if op.is_led() {
                    s.led_op_error = None;
                } else {
                    s.device_cfg_error = None;
                }
                Some(op)
            });
            if let Some(op) = queued {
                let mut runner = device_op::DeviceOpRunner::new(op, Instant::now());
                runner.set_device_model(v1_model.name());
                device_op = Some(runner);
            }
        }
        // Host polling pacing: re-read the target rate from SharedState
        // every 100 ms; with a set rate, sleep until the next period
        // so the hot loop does not spin idly.
        if poll_last_cfg
            .map(|t| t.elapsed() >= Duration::from_millis(100))
            .unwrap_or(true)
        {
            poll_last_cfg = Some(Instant::now());
            if let Ok(s) = shared_state.lock() {
                if s.polling_rate_hz != poll_rate_hz {
                    poll_rate_hz = s.polling_rate_hz;
                    next_poll_at = None;
                    tracing::info!(
                        polling_rate_hz = poll_rate_hz,
                        "частота хост-опроса изменена"
                    );
                }
            }
        }
        let throttled = poll_rate_hz > 0 && poll_rate_hz < 1000;
        let poll_interval = if poll_rate_hz == 0 {
            Duration::ZERO
        } else {
            Duration::from_micros(1_000_000 / u64::from(poll_rate_hz))
        };
        let iter_start = Instant::now();
        if throttled {
            if let Some(next) = next_poll_at {
                if next > iter_start {
                    std::thread::sleep(next - iter_start);
                }
            }
            next_poll_at = Some(iter_start + poll_interval);
        }
        // Reading: in auto — one report (as before); when throttled —
        // drain the period's queue and take only the last input report
        // (+ the info response). All config/ACK packets go to the runner,
        // none skipped.
        let mut pending_state: Option<flydigi_proto::state::DeviceState> = None;
        let mut info_report: Option<([u8; 64], usize)> = None;
        let mut got_any = false;
        loop {
            let n = hid.read_timeout(&mut buf, if got_any || throttled { 0 } else { 5 })?;
            if n == 0 {
                break;
            }
            got_any = true;
            last_input = Instant::now();
            if let Some(runner) = device_op.as_mut() {
                runner.feed(&buf[..n]);
            }
            if let Some(parsed) = flydigi_proto::v1::parse_input_model(&buf[..n], v1_model) {
                pending_state = Some(parsed);
            } else if flydigi_proto::v1::is_info_response(&buf[..n]) {
                info_report = Some((buf, n));
            }
            if !throttled {
                break;
            }
        }
        if got_any {
            if let Some(mut s) = pending_state {
                s.timestamp_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                record_macro_input(
                    shared_state,
                    &s,
                    &mut prev_buttons,
                    muted,
                    &mut last_analog,
                    &mut prev_analog,
                );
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
                // Fractional dt from Instant between frames — no quantization
                // to whole ms at 1000 Hz (audit P3).
                let dt_ms = last_frame
                    .map(|t| t.elapsed().as_secs_f32() * 1000.0)
                    .unwrap_or(16.0);
                last_frame = Some(Instant::now());
                let out = engine.process_with_dt(&s, s.timestamp_ms, dt_ms);
                if last_live
                    .map(|t| t.elapsed() >= LIVE_INTERVAL)
                    .unwrap_or(true)
                {
                    last_live = Some(Instant::now());
                    muted = publish_live_state(
                        shared_state,
                        &s,
                        &out.active_layer,
                        muted,
                        out.radial_menu
                            .as_ref()
                            .map(|snap| flystation_ipc::RadialLive {
                                name: snap.name.clone(),
                                labels: snap.labels.clone(),
                                selected: snap.selected,
                            }),
                    );
                }
                if muted && !was_muted {
                    // Mute start (macro recording): release everything held
                    // and zero the pad so buttons/keys do not stay stuck
                    // muted for the duration of the recording.
                    let batch = engine.release_held();
                    if let Some(kb) = keyboard.as_mut() {
                        for ev in &batch.key_events {
                            let _ = kb.send_key(&ev.code, false);
                        }
                    }
                    if let Some(mouse) = mouse.as_mut() {
                        for ev in &batch.mouse_events {
                            let _ = mouse.send_button(&ev.button, false);
                        }
                    }
                    if let Some(pad) = pad.as_mut() {
                        pad.send(&flydigi_proto::state::DeviceState::default())?;
                    }
                }
                was_muted = muted;
                if let Some(slot) = out.slot_request {
                    handle_slot_request(shared_state, slot);
                }
                // Mute silences only the engine's output: input, the event buffer
                // and the live monitor keep working.
                if !muted {
                    if let Some(pad) = pad.as_mut() {
                        pad.send(&out.pad)?;
                    }
                    for ev in &out.rumble_events {
                        mixer.set_combo(
                            platform::RumbleCommand {
                                left: (ev.left as u16) << 8,
                                right: (ev.right as u16) << 8,
                                left_trigger: (ev.left_trigger as u16) << 8,
                                right_trigger: (ev.right_trigger as u16) << 8,
                            },
                            Instant::now() + Duration::from_millis(ev.duration_ms),
                        );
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
                }
                metrics.observe(last_input.elapsed());
            }
            // The info response is processed INDEPENDENTLY of an input report in the same
            // batch: with throttled polling they almost always arrive together,
            // and the old else if lost the info forever — the model was never identified
            // (audit 2026-12-13, P1-1).
            if let Some((info_buf, info_len)) = info_report {
                apply_info_response(&info_buf[..info_len], &mut v1_model, shared_state);
                info_received = true;
                // Model confirmed — decide the fate of the recovery rollback (P3-2).
                if let Some(op) = recovery_op.take() {
                    let mismatch = recovery_model
                        .as_deref()
                        .is_some_and(|m| m != v1_model.name());
                    if mismatch {
                        device_op::archive_mismatched_journal(
                            &device_op::default_backup_dir(),
                            recovery_model.as_deref().unwrap_or_default(),
                            v1_model.name(),
                        );
                    } else {
                        tracing::warn!(
                            "обнаружена незавершённая запись конфига (журнал намерения), откат к бэкапу"
                        );
                        let is_led = op.is_led();
                        device_op = Some(device_op::DeviceOpRunner::new(op, Instant::now()));
                        if let Ok(mut s) = shared_state.lock() {
                            s.device_op_busy = true;
                            s.busy_device_op_is_led = is_led;
                        }
                    }
                }
            }
        } else if !got_any && last_input.elapsed() > STALL_TIMEOUT {
            anyhow::bail!("поток ввода завис: нет входных репортов дольше {STALL_TIMEOUT:?}");
        }
        // Config operation step: sending packets/checking deadlines.
        if let Some(runner) = device_op.as_mut() {
            if let Some(result) = runner.tick(&mut hid, Instant::now()) {
                let is_led = runner.is_led();
                let read_blob = runner.read_blob().map(|b| b.to_vec());
                device_op = None;
                if let Ok(mut s) = shared_state.lock() {
                    s.device_op_busy = false;
                    s.busy_device_op_is_led = true;
                    match result {
                        Ok(summary) => {
                            if is_led {
                                s.led_summary = Some(summary);
                                if let Some(blob) = read_blob {
                                    s.led_blob = Some(blob);
                                }
                            } else {
                                s.device_summary = Some(summary);
                                if let Some(blob) = read_blob {
                                    s.device_blob = Some(blob);
                                }
                            }
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "операция с конфигом устройства не удалась");
                            if is_led {
                                s.led_op_error = Some(e);
                                s.led_summary = None;
                            } else {
                                s.device_cfg_error = Some(e);
                                s.device_summary = None;
                            }
                        }
                    }
                }
                // Backup retention after the operation finishes (P2-4):
                // on success the journal is cleared, on failure its backup is protected.
                device_op::prune_default_backups();
            }
        }
        // IPC rumble from CLI/UI: a shared helper for all three sessions.
        poll_ipc_rumble(shared_state, &mut mixer, &mut ipc_rumble_until);
        if let Some(cmd) = pad
            .as_mut()
            .and_then(|p| p.poll_ff().transpose())
            .transpose()?
        {
            mixer.set_ff(cmd);
        }
        mixer.set_level(engine.profile().rumble_level);
        let rumble_now = Instant::now();
        if let Some(cmd) = mixer.poll(rumble_now) {
            // Apex 4 / Vader 3 Pro have no trigger motors: we do not send the LT/RT
            // bytes of the V1 command for them (zeros instead of values).
            let (lt, rt) = if v1_model.has_trigger_rumble() {
                (
                    (cmd.left_trigger >> 8) as u8,
                    (cmd.right_trigger >> 8) as u8,
                )
            } else {
                (0, 0)
            };
            let (l, r) = ((cmd.left >> 8) as u8, (cmd.right >> 8) as u8);
            current_rumble = (l, r, lt, rt);
            tracing::debug!(
                left = l,
                right = r,
                lt,
                rt,
                model = v1_model.name(),
                "rumble → устройство (V1)"
            );
            hid.write(&flydigi_proto::v1::rumble_packet(l, r, lt, rt))?;
            last_rumble_sent = rumble_now;
        } else if rumble_refresh_due(current_rumble, last_rumble_sent, rumble_now, RUMBLE_REFRESH) {
            // Vader 2/2P motors auto-stop: while rumble is active we refresh
            // the command every RUMBLE_REFRESH, otherwise it cuts off as a short
            // pulse at any strength/duration (hardware 2026-12-15).
            let (l, r, lt, rt) = current_rumble;
            hid.write(&flydigi_proto::v1::rumble_packet(l, r, lt, rt))?;
            last_rumble_sent = rumble_now;
        }
        if last_metrics.elapsed() >= METRICS_INTERVAL {
            last_metrics = Instant::now();
            publish_metrics(shared_state, &mut metrics);
        }
    }
    Ok(())
}

/// Waiting for a Switch Pro reply: a `report_id` report, for a subcommand —
/// with the command echoed in byte 14. Input reports during initialization
/// are skipped; a missing reply is not fatal, the session will still
/// try to read the standard stream.
#[cfg(target_os = "linux")]
fn switch_wait_for_reply(
    hid: &mut platform::linux::HidRaw,
    report_id: u8,
    subcommand: Option<u8>,
) -> Option<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_millis(500);
    let mut buf = [0u8; 64];
    while Instant::now() < deadline {
        match hid.read_timeout(&mut buf, 50) {
            Ok(n) if n > 0 => {
                if buf[0] == report_id && subcommand.map(|c| n > 14 && buf[14] == c).unwrap_or(true)
                {
                    return Some(buf[..n].to_vec());
                }
            }
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

/// Reading stick calibration from SPI. User calibration starts
/// with the magic B2 A1, followed by the same 9 bytes as the factory one.
#[cfg(target_os = "linux")]
fn switch_read_calibration(
    hid: &mut platform::linux::HidRaw,
    counter: &mut u8,
    address: u32,
    user: bool,
    left: bool,
) -> Option<flydigi_proto::switch::StickCalibration> {
    use flydigi_proto::switch;
    let packet = switch::spi_read_packet(*counter, address, if user { 11 } else { 9 });
    *counter = (*counter + 1) & 0x0f;
    hid.write(&packet).ok()?;
    let raw = switch_wait_for_reply(
        hid,
        switch::REPORT_SUBCOMMAND_REPLY,
        Some(switch::subcommand::SPI_READ),
    )?;
    let reply = switch::parse_subcommand_reply(&raw)?;
    if !reply.is_success() {
        return None;
    }
    let spi = switch::parse_spi_read_reply(&reply)?;
    if spi.address != address {
        return None;
    }
    let data = if user {
        if spi.data.len() < 11 || !(spi.data[..2] == [0xb2, 0xa1] || spi.data[..2] == [0xa1, 0xb2])
        {
            return None;
        }
        &spi.data[2..11]
    } else {
        spi.data
    };
    if left {
        switch::parse_left_stick_calibration(data)
    } else {
        switch::parse_right_stick_calibration(data)
    }
}

/// Switch Pro initialization: USB handshake/baud/no-timeout (skipped
/// on Bluetooth — there is no 0x81 reply there), vibration and IMU
/// enabled, player LED, stick calibrations from
/// SPI (user over factory), report mode 0x30 —
/// last. Returns the calibrations and the next packet counter.
#[cfg(target_os = "linux")]
fn switch_init(
    hid: &mut platform::linux::HidRaw,
) -> (
    flydigi_proto::switch::StickCalibration,
    flydigi_proto::switch::StickCalibration,
    u8,
) {
    use flydigi_proto::switch;
    let mut left_cal = switch::StickCalibration::default();
    let mut right_cal = switch::StickCalibration::default();
    for (i, command) in switch::usb_init_sequence().into_iter().enumerate() {
        let replied = hid.write(&command).is_ok()
            && switch_wait_for_reply(hid, switch::REPORT_USB_REPLY, None).is_some();
        if i == 0 && !replied {
            // No 0x81 reply to the handshake — this is Bluetooth: USB commands
            // are not supported there, skip the remaining steps.
            break;
        }
    }
    let packets = [
        switch::enable_vibration_packet(0, true),
        switch::enable_imu_packet(1, true),
        switch::set_player_lights_packet(2, 0x01),
    ];
    let mut counter = 3u8;
    for packet in packets {
        if hid.write(&packet).is_ok() {
            let _ = switch_wait_for_reply(hid, switch::REPORT_SUBCOMMAND_REPLY, Some(packet[10]));
        }
    }
    if let Some(cal) = switch_read_calibration(
        hid,
        &mut counter,
        switch::SPI_LEFT_STICK_FACTORY_CAL,
        false,
        true,
    ) {
        left_cal = cal;
    }
    if let Some(cal) = switch_read_calibration(
        hid,
        &mut counter,
        switch::SPI_RIGHT_STICK_FACTORY_CAL,
        false,
        false,
    ) {
        right_cal = cal;
    }
    if let Some(cal) = switch_read_calibration(
        hid,
        &mut counter,
        switch::SPI_LEFT_STICK_USER_CAL,
        true,
        true,
    ) {
        left_cal = cal;
    }
    if let Some(cal) = switch_read_calibration(
        hid,
        &mut counter,
        switch::SPI_RIGHT_STICK_USER_CAL,
        true,
        false,
    ) {
        right_cal = cal;
    }
    let packet = switch::set_report_mode_packet(counter, switch::REPORT_STANDARD);
    counter = (counter + 1) & 0x0f;
    if hid.write(&packet).is_ok() {
        let _ = switch_wait_for_reply(
            hid,
            switch::REPORT_SUBCOMMAND_REPLY,
            Some(switch::subcommand::SET_REPORT_MODE),
        );
    }
    (left_cal, right_cal, counter)
}

#[cfg(target_os = "linux")]
fn run_switch_session_inner(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    use flydigi_proto::switch;
    let mut hid = platform::linux::HidRaw::open(path)
        .map_err(|e| anyhow::anyhow!("open/grab {path}: {e}"))?;
    // Hide the physical hid-nintendo evdev for the whole session, otherwise
    // games would see input both directly and through the virtual pad.
    let mut switch_evdev_grab = platform::linux::grab_switch_evdev();
    let backend = platform::linux::LinuxOutput;
    // The virtual pad is created by sync_output_pad according to the applied
    // profile's output_device; in native mode there is none.
    let mut pad: Option<Box<dyn platform::VirtualPad>> = None;
    let mut output_device = String::new();
    let mut output_attempt: Option<Instant> = None;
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
    let mut physical_mouse: Option<Box<dyn PhysicalMouse>> = match backend.create_physical_mouse() {
        Ok(m) => Some(m),
        Err(e) => {
            tracing::warn!(error = %e, "физическая мышь недоступна: mouse->stick будет пропущен");
            None
        }
    };
    if let Ok(mut s) = shared_state.lock() {
        s.device_connected = true;
        s.device_path = Some(path.to_string());
        s.device_kind = "switch-pro".to_string();
        s.device_info = None;
        s.led_summary = None;
        s.device_summary = None;
        s.led_blob = None;
        s.device_blob = None;
        s.led_op_error = None;
        s.device_cfg_error = None;
    }
    let (mut engine, mut applied_profile_toml) = engine_from_shared(shared_state);
    let (left_cal, right_cal, mut counter) = switch_init(&mut hid);
    tracing::info!(profile = %engine.profile().name, path, "Switch Pro passthrough активен (hidraw + виртуальный пад)");
    const STALL_TIMEOUT: Duration = Duration::from_secs(3);
    const METRICS_INTERVAL: Duration = Duration::from_secs(1);
    const LIVE_INTERVAL: Duration = Duration::from_millis(33);
    const RUMBLE_REFRESH: Duration = Duration::from_millis(50);
    let mut metrics = platform::linux::LatencyMetrics::new();
    let mut last_input = Instant::now();
    let mut last_metrics = Instant::now();
    let mut last_live: Option<Instant> = None;
    let mut last_frame: Option<Instant> = None;
    let mut ipc_rumble_until: Option<Instant> = None;
    let mut prev_buttons = flydigi_proto::state::Buttons::empty();
    let mut muted = false;
    let mut was_muted = false;
    let mut last_analog: Option<Instant> = None;
    let mut prev_analog: Option<flystation_ipc::AnalogSample> = None;
    let mut mixer = platform::RumbleMixer::default();
    let mut current_rumble = (0u16, 0u16);
    let mut last_rumble_sent = Instant::now();
    let mut sdl_ignore_warned = false;
    let sdl_ignore_env = std::env::var("SDL_GAMECONTROLLER_IGNORE_DEVICES").unwrap_or_default();
    let mut buf = [0u8; 64];
    while !shutdown.load(Ordering::SeqCst) {
        if let Some(batch) =
            apply_pending_profile(&mut engine, &mut applied_profile_toml, shared_state)
        {
            send_release_batch(&batch, &mut keyboard, &mut mouse, false);
        }
        sync_output_pad(
            &backend,
            &mut pad,
            &mut output_device,
            &engine.profile().output_device,
            &mut output_attempt,
        );
        // Native mode: the physical gamepad is visible to games, grabs released.
        let native = input_engine::profile::is_native_output(&engine.profile().output_device);
        hid.set_grabbed(!native);
        if let Some(grab) = switch_evdev_grab.as_mut() {
            grab.set_grabbed(!native);
        }
        // Releasing the grab does not help if SDL ignores the device via
        // the environment (audit 2026-12-13, P1-2).
        hid_visibility::warn_if_native_sdl_ignored(
            flydigi_proto::switch::SWITCH_PRO_VID,
            flydigi_proto::switch::SWITCH_PRO_PID,
            &engine.profile().output_device,
            &sdl_ignore_env,
            &mut sdl_ignore_warned,
        );
        reject_pending_device_op(shared_state, "Switch Pro");
        let n = hid.read_timeout(&mut buf, 5)?;
        if n > 0 {
            if let Some(mut s) = switch::parse_input_calibrated(&buf[..n], &left_cal, &right_cal) {
                last_input = Instant::now();
                s.timestamp_ms = now_wall_ms();
                record_macro_input(
                    shared_state,
                    &s,
                    &mut prev_buttons,
                    muted,
                    &mut last_analog,
                    &mut prev_analog,
                );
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
                let dt_ms = last_frame
                    .map(|t| t.elapsed().as_secs_f32() * 1000.0)
                    .unwrap_or(16.0);
                last_frame = Some(Instant::now());
                let out = engine.process_with_dt(&s, s.timestamp_ms, dt_ms);
                if last_live
                    .map(|t| t.elapsed() >= LIVE_INTERVAL)
                    .unwrap_or(true)
                {
                    last_live = Some(Instant::now());
                    muted = publish_live_state(
                        shared_state,
                        &s,
                        &out.active_layer,
                        muted,
                        out.radial_menu
                            .as_ref()
                            .map(|snap| flystation_ipc::RadialLive {
                                name: snap.name.clone(),
                                labels: snap.labels.clone(),
                                selected: snap.selected,
                            }),
                    );
                }
                if muted && !was_muted {
                    let batch = engine.release_held();
                    send_release_batch(&batch, &mut keyboard, &mut mouse, true);
                    if let Some(pad) = pad.as_mut() {
                        pad.send(&flydigi_proto::state::DeviceState::default())?;
                    }
                }
                was_muted = muted;
                if let Some(slot) = out.slot_request {
                    handle_slot_request(shared_state, slot);
                }
                if !muted {
                    if let Some(pad) = pad.as_mut() {
                        pad.send(&out.pad)?;
                    }
                    for ev in &out.rumble_events {
                        mixer.set_combo(
                            platform::RumbleCommand {
                                left: (ev.left as u16) << 8,
                                right: (ev.right as u16) << 8,
                                left_trigger: (ev.left_trigger as u16) << 8,
                                right_trigger: (ev.right_trigger as u16) << 8,
                            },
                            Instant::now() + Duration::from_millis(ev.duration_ms),
                        );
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
                }
                // Single metrics point across all sessions: read→send
                // (audit 2026-12-13, P2-5; this used to be engine→send).
                metrics.observe(last_input.elapsed());
            }
        } else if last_input.elapsed() > STALL_TIMEOUT {
            anyhow::bail!("поток Switch Pro завис: нет репортов 0x30 дольше {STALL_TIMEOUT:?}");
        }
        poll_ipc_rumble(shared_state, &mut mixer, &mut ipc_rumble_until);
        if let Some(cmd) = pad
            .as_mut()
            .and_then(|p| p.poll_ff().transpose())
            .transpose()?
        {
            mixer.set_ff(cmd);
        }
        mixer.set_level(engine.profile().rumble_level);
        if let Some(cmd) = mixer.poll(Instant::now()) {
            current_rumble = (
                cmd.left.max(cmd.left_trigger),
                cmd.right.max(cmd.right_trigger),
            );
            hid.write(&switch::rumble_packet(
                counter,
                current_rumble.0,
                current_rumble.1,
            ))?;
            counter = (counter + 1) & 0x0f;
            last_rumble_sent = Instant::now();
        } else if current_rumble != (0, 0) && last_rumble_sent.elapsed() >= RUMBLE_REFRESH {
            hid.write(&switch::rumble_packet(
                counter,
                current_rumble.0,
                current_rumble.1,
            ))?;
            counter = (counter + 1) & 0x0f;
            last_rumble_sent = Instant::now();
        }
        if last_metrics.elapsed() >= METRICS_INTERVAL {
            last_metrics = Instant::now();
            publish_metrics(shared_state, &mut metrics);
        }
    }
    let _ = hid.write(&switch::rumble_packet(counter, 0, 0));
    Ok(())
}

#[cfg(target_os = "linux")]
fn run_evdev_session_inner<P: platform::linux::EvdevGamepad>(
    mut pad_in: P,
    kind: &str,
    label: &str,
    path: &std::path::Path,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    let backend = platform::linux::LinuxOutput;
    // The virtual pad is created by sync_output_pad according to the applied
    // profile's output_device; in native mode there is none.
    let mut pad: Option<Box<dyn platform::VirtualPad>> = None;
    let mut output_device = String::new();
    let mut output_attempt: Option<Instant> = None;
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
    let mut physical_mouse: Option<Box<dyn PhysicalMouse>> = match backend.create_physical_mouse() {
        Ok(m) => Some(m),
        Err(e) => {
            tracing::warn!(error = %e, "физическая мышь недоступна: mouse->stick будет пропущен");
            None
        }
    };
    if let Ok(mut s) = shared_state.lock() {
        s.device_connected = true;
        s.device_path = Some(path.display().to_string());
        s.device_kind = kind.to_string();
        s.device_info = None;
        s.led_summary = None;
        s.device_summary = None;
        s.led_blob = None;
        s.device_blob = None;
        s.led_op_error = None;
        s.device_cfg_error = None;
    }
    let (mut engine, mut applied_profile_toml) = engine_from_shared(shared_state);
    tracing::info!(profile = %engine.profile().name, path = %path.display(), kind, "{label} passthrough активен (evdev grab + виртуальный пад)");
    const METRICS_INTERVAL: Duration = Duration::from_secs(1);
    const LIVE_INTERVAL: Duration = Duration::from_millis(33);
    const DEVICE_CHECK_INTERVAL: Duration = Duration::from_secs(1);
    let mut metrics = platform::linux::LatencyMetrics::new();
    let mut last_metrics = Instant::now();
    let mut last_live: Option<Instant> = None;
    let mut last_frame: Option<Instant> = None;
    let mut last_device_check = Instant::now();
    let mut ipc_rumble_until: Option<Instant> = None;
    // Host polling (SetPollingRate): with a set rate the loop is paced
    // by sleeping until the period, evdev is drained into state with poll_timeout(0).
    let mut poll_rate_hz: u16 = 0;
    let mut poll_last_cfg: Option<Instant> = None;
    let mut next_poll_at: Option<Instant> = None;
    let mut prev_buttons = flydigi_proto::state::Buttons::empty();
    let mut muted = false;
    let mut was_muted = false;
    let mut last_analog: Option<Instant> = None;
    let mut prev_analog: Option<flystation_ipc::AnalogSample> = None;
    let mut mixer = platform::RumbleMixer::default();
    while !shutdown.load(Ordering::SeqCst) {
        if let Some(batch) =
            apply_pending_profile(&mut engine, &mut applied_profile_toml, shared_state)
        {
            send_release_batch(&batch, &mut keyboard, &mut mouse, false);
        }
        sync_output_pad(
            &backend,
            &mut pad,
            &mut output_device,
            &engine.profile().output_device,
            &mut output_attempt,
        );
        // Native mode: the physical gamepad is visible to games, the grab is released.
        pad_in.set_evdev_grabbed(!input_engine::profile::is_native_output(
            &engine.profile().output_device,
        ));
        reject_pending_device_op(shared_state, label);
        // Host polling pacing (as in the V1 session): rate from SharedState
        // every 100 ms, sleep until the next period with a set rate.
        if poll_last_cfg
            .map(|t| t.elapsed() >= Duration::from_millis(100))
            .unwrap_or(true)
        {
            poll_last_cfg = Some(Instant::now());
            if let Ok(s) = shared_state.lock() {
                if s.polling_rate_hz != poll_rate_hz {
                    poll_rate_hz = s.polling_rate_hz;
                    next_poll_at = None;
                    tracing::info!(
                        polling_rate_hz = poll_rate_hz,
                        "частота хост-опроса изменена"
                    );
                }
            }
        }
        let throttled = poll_rate_hz > 0 && poll_rate_hz < 1000;
        if throttled {
            let interval = Duration::from_micros(1_000_000 / u64::from(poll_rate_hz));
            let now = Instant::now();
            if let Some(next) = next_poll_at {
                if next > now {
                    std::thread::sleep(next - now);
                }
            }
            next_poll_at = Some(now + interval);
        }
        pad_in
            .poll_evdev(if throttled { 0 } else { 5 })
            .map_err(|e| anyhow::anyhow!("чтение {label} {}: {e}", path.display()))?;
        let frame_start = Instant::now();
        if last_device_check.elapsed() >= DEVICE_CHECK_INTERVAL {
            last_device_check = Instant::now();
            if !path.exists() {
                anyhow::bail!("{label}-устройство отключено");
            }
            // evdev is event-driven: there are no events when idle, so a
            // silence-based stall timeout does not apply here. Liveness is
            // checked with an ioctl probe; on ENODEV the session ends
            // and the outer loop reopens the device.
            if let Err(e) = pad_in.check_evdev_alive() {
                anyhow::bail!("{label}-устройство недоступно: {e}");
            }
        }
        let mut s = pad_in.evdev_state();
        s.timestamp_ms = now_wall_ms();
        record_macro_input(
            shared_state,
            &s,
            &mut prev_buttons,
            muted,
            &mut last_analog,
            &mut prev_analog,
        );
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
        let dt_ms = last_frame
            .map(|t| t.elapsed().as_secs_f32() * 1000.0)
            .unwrap_or(16.0);
        last_frame = Some(Instant::now());
        let out = engine.process_with_dt(&s, s.timestamp_ms, dt_ms);
        if last_live
            .map(|t| t.elapsed() >= LIVE_INTERVAL)
            .unwrap_or(true)
        {
            last_live = Some(Instant::now());
            muted = publish_live_state(
                shared_state,
                &s,
                &out.active_layer,
                muted,
                out.radial_menu
                    .as_ref()
                    .map(|snap| flystation_ipc::RadialLive {
                        name: snap.name.clone(),
                        labels: snap.labels.clone(),
                        selected: snap.selected,
                    }),
            );
        }
        if muted && !was_muted {
            let batch = engine.release_held();
            send_release_batch(&batch, &mut keyboard, &mut mouse, true);
            if let Some(pad) = pad.as_mut() {
                pad.send(&flydigi_proto::state::DeviceState::default())?;
            }
        }
        was_muted = muted;
        if let Some(slot) = out.slot_request {
            handle_slot_request(shared_state, slot);
        }
        if !muted {
            if let Some(pad) = pad.as_mut() {
                pad.send(&out.pad)?;
            }
            for ev in &out.rumble_events {
                mixer.set_combo(
                    platform::RumbleCommand {
                        left: (ev.left as u16) << 8,
                        right: (ev.right as u16) << 8,
                        left_trigger: (ev.left_trigger as u16) << 8,
                        right_trigger: (ev.right_trigger as u16) << 8,
                    },
                    Instant::now() + Duration::from_millis(ev.duration_ms),
                );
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
        }
        metrics.observe(frame_start.elapsed());
        poll_ipc_rumble(shared_state, &mut mixer, &mut ipc_rumble_until);
        if let Some(cmd) = pad
            .as_mut()
            .and_then(|p| p.poll_ff().transpose())
            .transpose()?
        {
            mixer.set_ff(cmd);
        }
        mixer.set_level(engine.profile().rumble_level);
        if let Some(cmd) = mixer.poll(Instant::now()) {
            if let Err(e) = pad_in.set_evdev_rumble(cmd) {
                tracing::warn!(error = %e, "не удалось отправить вибрацию {label}");
            }
        }
        if last_metrics.elapsed() >= METRICS_INTERVAL {
            last_metrics = Instant::now();
            publish_metrics(shared_state, &mut metrics);
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn now_wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(target_os = "linux")]
fn send_release_batch(
    batch: &input_engine::engine::ReleaseBatch,
    keyboard: &mut Option<Box<dyn VirtualKeyboard>>,
    mouse: &mut Option<Box<dyn VirtualMouse>>,
    force_release: bool,
) {
    if let Some(kb) = keyboard.as_mut() {
        for ev in &batch.key_events {
            let pressed = if force_release { false } else { ev.pressed };
            if let Err(e) = kb.send_key(&ev.code, pressed) {
                tracing::warn!(error = %e, code = %ev.code, "release при смене профиля не отправлен");
            }
        }
    }
    if let Some(mouse) = mouse.as_mut() {
        for ev in &batch.mouse_events {
            let pressed = if force_release { false } else { ev.pressed };
            if let Err(e) = mouse.send_button(&ev.button, pressed) {
                tracing::warn!(error = %e, button = %ev.button, "release мыши при смене профиля не отправлен");
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn reject_pending_device_op(shared_state: &Arc<Mutex<SharedState>>, mode: &str) {
    if let Ok(mut s) = shared_state.lock() {
        if let Some(op) = s.pending_device_op.take() {
            s.pending_device_op_queued_at = None;
            s.device_op_busy = false;
            let msg = format!("операции с конфигом и LED недоступны для {mode}");
            if op.is_led() {
                s.led_op_error = Some(msg);
            } else {
                s.device_cfg_error = Some(msg);
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn record_macro_input(
    shared_state: &Arc<Mutex<SharedState>>,
    s: &flydigi_proto::state::DeviceState,
    prev_buttons: &mut flydigi_proto::state::Buttons,
    muted: bool,
    last_analog: &mut Option<Instant>,
    prev_analog: &mut Option<flystation_ipc::AnalogSample>,
) {
    const ANALOG_INTERVAL: Duration = Duration::from_millis(20);
    let changed = s.buttons ^ *prev_buttons;
    if !changed.is_empty() {
        *prev_buttons = s.buttons;
        if let Ok(mut shared) = shared_state.lock() {
            for (name, flag) in input_engine::engine::ALL_BUTTONS {
                if changed.contains(flag) {
                    crate::ipc::push_input_event(
                        &mut shared,
                        s.timestamp_ms,
                        name,
                        s.buttons.contains(flag),
                    );
                }
            }
        }
    }
    if muted {
        let now_inst = Instant::now();
        if last_analog
            .map(|t| now_inst.duration_since(t) >= ANALOG_INTERVAL)
            .unwrap_or(true)
        {
            *last_analog = Some(now_inst);
            let sample = flystation_ipc::AnalogSample {
                lx: s.lx,
                ly: s.ly,
                rx: s.rx,
                ry: s.ry,
                lt: s.lt,
                rt: s.rt,
            };
            if analog_changed(*prev_analog, sample) {
                *prev_analog = Some(sample);
                if let Ok(mut shared) = shared_state.lock() {
                    crate::ipc::push_analog_event(&mut shared, s.timestamp_ms, sample);
                }
            }
        }
    } else {
        *prev_analog = None;
        *last_analog = None;
    }
}

#[cfg(target_os = "linux")]
fn publish_live_state(
    shared_state: &Arc<Mutex<SharedState>>,
    s: &flydigi_proto::state::DeviceState,
    active_layer: &str,
    muted: bool,
    radial_menu: Option<flystation_ipc::RadialLive>,
) -> bool {
    if let Ok(mut shared) = shared_state.lock() {
        let muted = crate::ipc::mute_active(shared.output_mute_until_ms, s.timestamp_ms);
        shared.live_state = Some(flystation_ipc::LiveState {
            buttons: input_engine::engine::ALL_BUTTONS
                .iter()
                .filter(|(_, flag)| s.buttons.contains(*flag))
                .map(|(name, _)| name.to_string())
                .collect(),
            hat: s.hat.to_string(),
            lx: s.lx,
            ly: s.ly,
            rx: s.rx,
            ry: s.ry,
            lt: s.lt,
            rt: s.rt,
            gyro: s.gyro,
            accel: s.accel,
            battery: s.battery,
            active_layer: active_layer.to_string(),
            timestamp_ms: s.timestamp_ms,
            radial_menu,
        });
        muted
    } else {
        muted
    }
}

#[cfg(target_os = "linux")]
fn handle_slot_request(shared_state: &Arc<Mutex<SharedState>>, slot: usize) {
    match crate::ipc::load_slot_profile(slot) {
        Some(p) => {
            let kind = shared_state
                .lock()
                .ok()
                .map(|s| s.device_kind.clone())
                .unwrap_or_default();
            let matches = Profile::from_toml(&p.toml)
                .map(|profile| {
                    input_engine::profile::profile_matches_connected(&profile.device, &kind)
                })
                .unwrap_or(false);
            if !matches {
                tracing::warn!(
                    slot,
                    profile = %p.name,
                    kind = %kind,
                    "слот профиля создан для другого геймпада, пропуск"
                );
                return;
            }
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

#[cfg(target_os = "linux")]
fn poll_ipc_rumble(
    shared_state: &Arc<Mutex<SharedState>>,
    mixer: &mut platform::RumbleMixer,
    ipc_rumble_until: &mut Option<Instant>,
) {
    let pending_rumble = shared_state
        .lock()
        .ok()
        .and_then(|s| s.pending_rumble.clone());
    match pending_rumble {
        Some(req) if Instant::now() >= req.until => {
            if let Ok(mut s) = shared_state.lock() {
                if s.pending_rumble.as_ref().map(|r| r.until) == Some(req.until) {
                    s.pending_rumble = None;
                }
            }
            *ipc_rumble_until = None;
        }
        Some(req) => {
            if *ipc_rumble_until != Some(req.until) {
                mixer.set_ipc(
                    platform::RumbleCommand {
                        left: (req.left as u16) << 8,
                        right: (req.right as u16) << 8,
                        left_trigger: (req.left_trigger as u16) << 8,
                        right_trigger: (req.right_trigger as u16) << 8,
                    },
                    req.until,
                );
                *ipc_rumble_until = Some(req.until);
            }
        }
        None => {
            *ipc_rumble_until = None;
        }
    }
    // Rumble pattern preview: the player runs until "Stop" (looped) or
    // completion; Rumble events → the mixer's combo slot (like engine combos).
    let now_ms = now_wall_ms();
    let preview_events = match shared_state.lock() {
        Ok(mut s) => match s.rumble_preview.as_mut() {
            Some(player) => {
                let ev = player.update(now_ms);
                if !player.is_running() {
                    s.rumble_preview = None;
                }
                ev
            }
            None => Vec::new(),
        },
        Err(_) => Vec::new(),
    };
    for ev in preview_events {
        if let input_engine::combos::ComboEvent::Rumble {
            left,
            right,
            left_trigger,
            right_trigger,
            duration_ms,
        } = ev
        {
            mixer.set_combo(
                platform::RumbleCommand {
                    left: (left as u16) << 8,
                    right: (right as u16) << 8,
                    left_trigger: (left_trigger as u16) << 8,
                    right_trigger: (right_trigger as u16) << 8,
                },
                Instant::now() + Duration::from_millis(duration_ms),
            );
        }
    }
}

#[cfg(target_os = "linux")]
fn publish_metrics(
    shared_state: &Arc<Mutex<SharedState>>,
    metrics: &mut platform::linux::LatencyMetrics,
) {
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

/// Bring the virtual pad in line with the applied profile's output standard.
/// Native mode: there is no virtual pad, the physical gamepad stays
/// visible to games in its original standard, the profile only adds
/// keyboard/mouse. A virtual pad creation error (e.g. no access to
/// /dev/uhid) does not crash the session: we stay on the current
/// output and retry no more often than once every 5 seconds.
#[cfg(target_os = "linux")]
fn sync_output_pad(
    backend: &platform::linux::LinuxOutput,
    pad: &mut Option<Box<dyn platform::VirtualPad>>,
    current: &mut String,
    desired: &str,
    last_attempt: &mut Option<Instant>,
) {
    if current == desired {
        return;
    }
    if input_engine::profile::is_native_output(desired) {
        if let Some(old) = pad.as_mut() {
            let _ = old.send(&flydigi_proto::state::DeviceState::default());
        }
        *pad = None;
        *current = desired.to_string();
        tracing::info!(
            "родной режим вывода: виртуальный пад убран, физический геймпад виден играм"
        );
        return;
    }
    if last_attempt
        .map(|t| t.elapsed() < Duration::from_secs(5))
        .unwrap_or(false)
    {
        return;
    }
    *last_attempt = Some(Instant::now());
    match backend.create_pad(input_engine::profile::output_pad_model(desired)) {
        Ok(mut new_pad) => {
            if let Some(old) = pad.as_mut() {
                let _ = old.send(&flydigi_proto::state::DeviceState::default());
            }
            let _ = new_pad.send(&flydigi_proto::state::DeviceState::default());
            *pad = Some(new_pad);
            *current = desired.to_string();
            tracing::info!(output = %current, "виртуальный пад пересоздан под стандарт профиля");
        }
        Err(e) => {
            tracing::warn!(
                output = %desired,
                error = %e,
                "не удалось создать виртуальный пад стандарта профиля; остаюсь на текущем выходе"
            );
        }
    }
}

#[cfg(target_os = "linux")]
fn engine_from_shared(shared_state: &Arc<Mutex<SharedState>>) -> (Engine, Option<String>) {
    let (pending, kind) = shared_state
        .lock()
        .ok()
        .map(|s| (s.pending_profile.clone(), s.device_kind.clone()))
        .unwrap_or_default();
    if let Some(p) = pending {
        match Profile::from_toml(&p.toml) {
            Ok(profile) if profile.validate().is_ok() => {
                if input_engine::profile::profile_matches_connected(&profile.device, &kind) {
                    if let Ok(mut s) = shared_state.lock() {
                        s.active_profile_name = Some(profile.name.clone());
                    }
                    return (Engine::new(profile), Some(p.toml));
                }
                tracing::warn!(
                    profile = %p.name,
                    device = %profile.device,
                    kind = %kind,
                    "pending-профиль создан для другого геймпада, использую default для подключённого"
                );
            }
            _ => {
                tracing::warn!(profile = %p.name, "pending-профиль невалиден, использую default");
            }
        }
    }
    if let Ok(mut s) = shared_state.lock() {
        s.active_profile_name = None;
    }
    (
        Engine::new(Profile::default_for_connected_kind(&kind)),
        None,
    )
}

#[cfg(target_os = "linux")]
fn apply_pending_profile(
    engine: &mut Engine,
    applied_toml: &mut Option<String>,
    shared_state: &Arc<Mutex<SharedState>>,
) -> Option<input_engine::engine::ReleaseBatch> {
    // Clone the TOML only when it actually changed: in steady state
    // a frame makes no allocations (audit P2).
    let (pending, kind) = {
        let s = shared_state.lock().ok()?;
        if s.pending_profile.as_ref().map(|p| p.toml.as_str()) == applied_toml.as_deref() {
            return None;
        }
        (s.pending_profile.clone()?, s.device_kind.clone())
    };
    match Profile::from_toml(&pending.toml) {
        Ok(profile)
            if profile.validate().is_ok()
                && input_engine::profile::profile_matches_connected(&profile.device, &kind) =>
        {
            tracing::info!(profile = %profile.name, "горячая замена профиля в сессии");
            if let Ok(mut s) = shared_state.lock() {
                s.active_profile_name = Some(profile.name.clone());
            }
            let batch = engine.set_profile(profile);
            *applied_toml = Some(pending.toml);
            Some(batch)
        }
        _ => {
            tracing::warn!(profile = %pending.name, "pending-профиль отклонён при горячей замене");
            // Mark as handled so the rejection is not logged every frame.
            *applied_toml = Some(pending.toml);
            None
        }
    }
}

/// Interval for re-requesting device info until a response arrives.
#[cfg(target_os = "linux")]
const INFO_RETRY_INTERVAL: Duration = Duration::from_secs(2);

/// Whether it is time to repeat the device info request. A pure function —
/// testable without a device (audit 2026-12-13, P1-1).
#[cfg(target_os = "linux")]
fn info_retry_due(last_request: Instant, now: Instant, received: bool) -> bool {
    !received && now.duration_since(last_request) >= INFO_RETRY_INTERVAL
}

/// Whether it is time to refresh active V1 rumble. Vader 2/2 Pro motors
/// auto-stop: a non-zero command must be resent at least every interval,
/// otherwise the rumble cuts off as a short pulse at any strength/duration.
/// Confirmed on hardware 2026-12-15: a single 0x0F packet gives a short weak
/// pulse, refreshing every ~50 ms gives continuous strong rumble (the 6/12-byte
/// format does not matter). V4P is stable without refresh — resending the same
/// value does it no harm.
#[cfg(target_os = "linux")]
fn rumble_refresh_due(
    current: (u8, u8, u8, u8),
    last_sent: Instant,
    now: Instant,
    interval: Duration,
) -> bool {
    current != (0, 0, 0, 0) && now.saturating_duration_since(last_sent) >= interval
}

/// Apply a device info response: refine the V1 model and publish
/// DeviceInfo for IPC clients. Called regardless of whether an
/// input report is present in the same batch (audit 2026-12-13, P1-1).
#[cfg(target_os = "linux")]
fn apply_info_response(
    info: &[u8],
    v1_model: &mut flydigi_proto::v1::V1Model,
    shared_state: &Arc<Mutex<SharedState>>,
) {
    let i = flydigi_proto::v1::parse_device_info(info);
    let model = flydigi_proto::v1::V1Model::from_device_type(i.device_type);
    if model != *v1_model {
        tracing::info!(
            device_type = i.device_type,
            model = model.name(),
            "модель V1 определена; кнопки/сенсоры переключены"
        );
        *v1_model = model;
    }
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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// Pattern preview: the player in SharedState feeds the mixer via
    /// poll_ipc_rumble; clearing the player ("Stop") stops new pulses.
    #[test]
    fn rumble_preview_player_feeds_mixer() {
        use input_engine::combos::ComboPlayer;
        use input_engine::rumble::{RumblePattern, RumbleStep};
        let shared = Arc::new(Mutex::new(ipc::SharedState::default()));
        let pattern = RumblePattern {
            name: "p".into(),
            steps: vec![RumbleStep::Rumble {
                left: 200,
                right: 200,
                left_trigger: 0,
                right_trigger: 0,
                duration_ms: 100,
            }],
            looped: true,
        };
        let mut player = ComboPlayer::new(pattern.to_combo());
        player.start(now_wall_ms());
        shared.lock().unwrap().rumble_preview = Some(player);
        let mut mixer = platform::RumbleMixer::default();
        let mut until = None;
        poll_ipc_rumble(&shared, &mut mixer, &mut until);
        let cmd = mixer.poll(Instant::now()).expect("превью даёт вибрацию");
        assert_eq!(cmd.left, 200 << 8);
        assert_eq!(cmd.right, 200 << 8);
        // "Stop": the player is removed — there will be no new pulses.
        shared.lock().unwrap().rumble_preview = None;
        assert!(shared.lock().unwrap().rumble_preview.is_none());
    }

    /// Regression (2026-12-15): Vader 2/2P motors auto-stop —
    /// active rumble must be refreshed, otherwise a short weak pulse at
    /// any strength/duration. Predicate: active and the interval has elapsed.
    #[test]
    fn v1_rumble_refresh_sustains_active_only() {
        let t0 = Instant::now();
        let interval = Duration::from_millis(50);
        let active = (200u8, 120u8, 0u8, 0u8);
        // Right after sending and before the interval — no refresh.
        assert!(!rumble_refresh_due(active, t0, t0, interval));
        assert!(!rumble_refresh_due(
            active,
            t0,
            t0 + Duration::from_millis(49),
            interval
        ));
        // Interval elapsed — refresh (also for larger gaps).
        assert!(rumble_refresh_due(
            active,
            t0,
            t0 + Duration::from_millis(50),
            interval
        ));
        assert!(rumble_refresh_due(
            active,
            t0,
            t0 + Duration::from_millis(200),
            interval
        ));
        // A stop command is never refreshed.
        assert!(!rumble_refresh_due(
            (0, 0, 0, 0),
            t0,
            t0 + Duration::from_secs(5),
            interval
        ));
    }

    /// Throttled-read batch: an input report and an info response arrive together.
    /// Classification picks both, and applying info does not depend on input
    /// (regression P1-1: the old else if lost the info forever).
    #[test]
    fn info_response_applied_alongside_input_report() {
        let mut input = [0u8; 32];
        input[0] = 0x04;
        input[1] = 0xFE;
        let mut info = [0u8; 32];
        info[0] = 0x04;
        info[3] = 22; // Vader 2 Pro
        info[15] = 0xEC;
        // Both reports are classified independently within one batch.
        assert!(flydigi_proto::v1::parse_input_model(
            &input,
            flydigi_proto::v1::V1Model::Vader4Pro
        )
        .is_some());
        assert!(flydigi_proto::v1::is_info_response(&info));
        assert!(!flydigi_proto::v1::is_info_response(&input));

        let shared = Arc::new(Mutex::new(ipc::SharedState::default()));
        let mut model = flydigi_proto::v1::V1Model::Vader4Pro;
        apply_info_response(&info, &mut model, &shared);
        assert_eq!(model, flydigi_proto::v1::V1Model::Vader2Pro);
        let s = shared.lock().unwrap();
        let di = s.device_info.as_ref().expect("device_info опубликован");
        assert_eq!(di.device_type, 22);
    }

    #[test]
    fn info_request_retries_until_received() {
        let t0 = Instant::now();
        assert!(!info_retry_due(t0, t0, false));
        assert!(!info_retry_due(t0, t0 + Duration::from_millis(1999), false));
        assert!(info_retry_due(t0, t0 + Duration::from_secs(2), false));
        // Once a response is received we stop re-requesting.
        assert!(!info_retry_due(t0, t0 + Duration::from_secs(10), true));
    }

    /// Audit 2026-12-13 (P3-9): without a device the UI must not show
    /// "profile applied" — the active profile name is cleared on disconnect.
    #[test]
    fn disconnect_clears_active_profile_name() {
        let shared = Arc::new(Mutex::new(ipc::SharedState::default()));
        {
            let mut s = shared.lock().unwrap();
            s.device_connected = true;
            s.active_profile_name = Some("aim".into());
        }
        clear_session_state(&shared);
        let s = shared.lock().unwrap();
        assert!(!s.device_connected);
        assert!(s.active_profile_name.is_none());
    }
}
