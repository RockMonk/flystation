//! Windows daemon session (port stages W1–W2).
//!
//! Reads the Flydigi V1 vendor interface (usage page 0xFFA0) through hidapi
//! (pure-Rust windows-native backend), reuses the flydigi-proto parsers and
//! the input engine, and outputs through the Windows PAL: ViGEmBus Xbox 360
//! pad + SendInput keyboard/mouse. IPC is the cross-platform server from
//! ipc.rs over a named pipe.
//!
//! Deliberate W1–W2 limitations (see docs/WINDOWS.md):
//! - config/LED operations are rejected by the IPC gate until verified on
//!   hardware on Windows (no DeviceOpRunner here at all);
//! - no device hiding yet (HidHide is W4): in virtual modes games may see
//!   both the physical DInput pad and the virtual Xbox pad;
//! - no physical mouse (Raw Input) — mouse->stick is skipped;
//! - Switch Pro / XInput / Sony sessions are Linux-only for now.

use crate::ipc::{IpcServer, SharedState};
use crate::session_common::{
    apply_info_response, apply_pending_profile, clear_session_state, engine_from_shared,
    handle_slot_request, info_retry_due, poll_ipc_rumble, publish_live_state, publish_metrics,
    record_macro_input, reject_pending_device_op, rumble_refresh_due, send_release_batch,
    sync_output_pad,
};
use platform::{OutputBackend, VirtualKeyboard, VirtualMouse};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub fn run_daemon() -> anyhow::Result<()> {
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        "flystationd starting (Windows)"
    );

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

    // Hotplug is W5 (WM_DEVICECHANGE); discovery polling only, like Linux
    // without udev. Only the Flydigi V1 vendor session exists on Windows.
    while !shutdown.load(Ordering::SeqCst) {
        if let Some(p) = find_vendor_path() {
            if let Err(e) = run_session(&p, &shutdown, &shared_state) {
                tracing::warn!(error = %e, "сессия завершена, переподключение...");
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

/// Path of the first Flydigi V1 vendor interface: hidapi discovery is
/// cross-platform and selects by usage page 0xFFA0, not interface number.
fn find_vendor_path() -> Option<String> {
    let devices = flydigi_proto::discovery::list().ok()?;
    flydigi_proto::discovery::vendor_path(&devices)
}

fn run_session(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    let result = run_session_inner(path, shutdown, shared_state);
    clear_session_state(shared_state);
    result
}

fn run_session_inner(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
) -> anyhow::Result<()> {
    let api = hidapi::HidApi::new()?;
    let cpath = std::ffi::CString::new(path)
        .map_err(|_| anyhow::anyhow!("путь устройства содержит NUL: {path}"))?;
    let hid = api
        .open_path(&cpath)
        .map_err(|e| anyhow::anyhow!("open {path}: {e}"))?;
    let backend = platform::windows::WindowsOutput;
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
    // Physical mouse (mouse->stick) needs Raw Input — not ported yet; the
    // engine simply receives no mouse deltas.
    tracing::info!("физическая мышь на Windows не читается (Raw Input — следующие этапы): mouse->stick пропущен");
    // W4 (HidHide) is not implemented: warn once per session so double input
    // in virtual modes is not a mystery during live tests.
    tracing::warn!("HidHide ещё не интегрирован (W4): в виртуальных режимах игры могут видеть и физический пад");

    if let Ok(mut s) = shared_state.lock() {
        s.device_connected = true;
        s.device_path = Some(path.to_string());
        s.device_kind = "flydigi-v1".to_string();
    }
    let (mut engine, mut applied_profile_toml) = engine_from_shared(shared_state);
    tracing::info!(profile = %engine.profile().name, "passthrough активен (hidapi + ViGEm/SendInput)");

    // Device info: the 0xEC response is caught by the main loop; the request
    // repeats until answered (the dongle loses packets, audit 2026-12-13 P1-1).
    hid.write(&flydigi_proto::v1::device_info_request())?;
    let mut info_received = false;
    let mut last_info_request = Instant::now();

    // Same timings as the Linux V1 session.
    const STALL_TIMEOUT: Duration = Duration::from_secs(3);
    const METRICS_INTERVAL: Duration = Duration::from_secs(1);
    const RUMBLE_REFRESH: Duration = Duration::from_millis(50);
    const LIVE_INTERVAL: Duration = Duration::from_millis(33);
    let mut metrics = platform::LatencyMetrics::new();
    let mut last_input = Instant::now();
    let mut last_metrics = Instant::now();
    let mut last_live: Option<Instant> = None;
    let mut last_frame: Option<Instant> = None;
    let mut ipc_rumble_until: Option<Instant> = None;
    // Host polling (SetPollingRate): same decimation as Linux.
    let mut poll_rate_hz: u16 = 0;
    let mut poll_last_cfg: Option<Instant> = None;
    let mut next_poll_at: Option<Instant> = None;
    let mut prev_buttons = flydigi_proto::state::Buttons::empty();
    let mut muted = false;
    let mut was_muted = false;
    let mut last_analog: Option<Instant> = None;
    let mut prev_analog: Option<flystation_ipc::AnalogSample> = None;
    let mut mixer = platform::RumbleMixer::default();
    let mut current_rumble: (u8, u8, u8, u8) = (0, 0, 0, 0);
    let mut last_rumble_sent = Instant::now();
    // Until the 0xEC response we behave as with a Vader 4 Pro (Linux parity).
    let mut v1_model = flydigi_proto::v1::V1Model::Vader4Pro;
    let mut buf = [0u8; 64];

    while !shutdown.load(Ordering::SeqCst) {
        if let Some(batch) =
            apply_pending_profile(&mut engine, &mut applied_profile_toml, shared_state)
        {
            // A hot swap must release everything the old profile held.
            send_release_batch(&batch, &mut keyboard, &mut mouse, false);
        }
        sync_output_pad(
            &backend,
            &mut pad,
            &mut output_device,
            &engine.profile().output_device,
            &mut output_attempt,
        );
        // Config/LED operations are disabled on Windows until hardware
        // verification: drain anything queued with an explicit error.
        reject_pending_device_op(shared_state, "Windows (до проверки на железе)");

        if info_retry_due(last_info_request, Instant::now(), info_received) {
            hid.write(&flydigi_proto::v1::device_info_request())?;
            last_info_request = Instant::now();
        }

        // Host polling pacing (same as Linux): re-read the rate every 100 ms.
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

        // Read: auto — one report; throttled — drain the period and keep the
        // last input report (+ the info response), like the Linux session.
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
                s.timestamp_ms = crate::session_common::now_wall_ms();
                record_macro_input(
                    shared_state,
                    &s,
                    &mut prev_buttons,
                    muted,
                    &mut last_analog,
                    &mut prev_analog,
                );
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
                    // Mute start (macro recording): release everything held.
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
            // Info is processed independently of an input report in the same
            // batch (audit 2026-12-13, P1-1).
            if let Some((info_buf, info_len)) = info_report {
                apply_info_response(&info_buf[..info_len], &mut v1_model, shared_state);
                info_received = true;
            }
        } else if !got_any && last_input.elapsed() > STALL_TIMEOUT {
            anyhow::bail!("поток ввода завис: нет входных репортов дольше {STALL_TIMEOUT:?}");
        }

        // IPC rumble + game FF from the virtual pad + combo mixing.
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
                "rumble → устройство (V1, Windows)"
            );
            hid.write(&flydigi_proto::v1::rumble_packet(l, r, lt, rt))?;
            last_rumble_sent = rumble_now;
        } else if rumble_refresh_due(current_rumble, last_rumble_sent, rumble_now, RUMBLE_REFRESH) {
            // Vader 2/2P motors auto-stop: refresh active rumble (2026-12-15).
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
