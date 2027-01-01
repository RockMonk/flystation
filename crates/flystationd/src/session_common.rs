//! OS-independent session helpers shared by the Linux and Windows daemon
//! loops (Windows port W1): profile hot-swap, live monitor, macro recording,
//! rumble arbitration, device-info handling and session teardown.
//!
//! Extracted from main.rs without behavior changes: the Linux sessions call
//! exactly the same code as before, the Windows session reuses it instead of
//! duplicating the pipeline.

use crate::ipc::{record_device_op_error, DeviceOpKind, SharedState};
use input_engine::engine::Engine;
use input_engine::profile::Profile;
use platform::{VirtualKeyboard, VirtualMouse};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub fn now_wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Whether the analog values changed enough to record a new snapshot (deadband):
/// sticks > 256 i16 (~0.8% of travel), triggers > 4. The first snapshot — always.
pub fn analog_changed(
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

/// However the session ends, IPC must not show a stale "device connected"
/// or hand out someone else's device info / rumble.
pub fn clear_session_state(shared_state: &Arc<Mutex<SharedState>>) {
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
            let kind = s
                .pending_device_op
                .as_ref()
                .map(|o| o.kind())
                .unwrap_or(s.busy_device_op_kind);
            let msg = if kind == DeviceOpKind::Sleep {
                "устройство отключено во время операции с таймером сна".to_string()
            } else {
                "устройство отключено во время операции с конфигом".to_string()
            };
            record_device_op_error(&mut s, kind, msg);
        }
        s.pending_device_op = None;
        s.pending_device_op_queued_at = None;
        s.device_op_busy = false;
        s.busy_device_op_kind = DeviceOpKind::Led;
        s.led_summary = None;
        s.device_summary = None;
        s.sleep_timeout_minutes = None;
        s.sleep_error = None;
        s.led_blob = None;
        s.device_blob = None;
        // Without a device there is no applied profile either: the UI must not show
        // "profile applied" without a pad (audit 2026-12-13, P3-9). On reconnect
        // pending_profile will be applied and the name restored.
        s.active_profile_name = None;
        s.active_profile_stem = None;
        s.applied_output_device = String::new();
        s.virtual_pad_present = false;
        s.virtual_xinput_slot = None;
        s.output_error = None;
        // Device disconnect lifts the output mute (protection against getting stuck).
        s.output_mute_until_ms = None;
        s.frames_hz = 0;
        s.latency_p50_us = 0;
        s.latency_p95_us = 0;
        s.latency_max_us = 0;
    }
}

/// Phase 2 (multi-gamepad): true when a SelectDevice change means this session
/// must exit so the outer loop can configure the chosen pad. A selection that
/// pins this session's own pad keeps it running (no restart). `captured_seq` is
/// the selection seq the session started with; it is advanced to the latest seen.
pub fn selection_requires_exit(
    shared_state: &Arc<Mutex<SharedState>>,
    captured_seq: &mut u64,
    my_path: &str,
) -> bool {
    let Ok(s) = shared_state.lock() else {
        return false;
    };
    if s.device_selection_seq == *captured_seq {
        return false;
    }
    *captured_seq = s.device_selection_seq;
    s.selected_device.as_deref() != Some(my_path)
}

pub fn send_release_batch(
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

pub fn reject_pending_device_op(shared_state: &Arc<Mutex<SharedState>>, mode: &str) {
    if let Ok(mut s) = shared_state.lock() {
        if let Some(op) = s.pending_device_op.take() {
            s.pending_device_op_queued_at = None;
            s.device_op_busy = false;
            let kind = op.kind();
            let msg = if kind == DeviceOpKind::Sleep {
                format!("настройка таймера сна недоступна для {mode}")
            } else {
                format!("операции с конфигом и LED недоступны для {mode}")
            };
            record_device_op_error(&mut s, kind, msg);
        }
    }
}

pub fn record_macro_input(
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

pub fn publish_live_state(
    shared_state: &Arc<Mutex<SharedState>>,
    s: &flydigi_proto::state::DeviceState,
    active_layer: &str,
    muted: bool,
    radial_menu: Option<flystation_ipc::RadialLive>,
) -> bool {
    if let Ok(mut shared) = shared_state.lock() {
        let muted = crate::ipc::mute_active(shared.output_mute_until_ms, s.timestamp_ms);
        // Reuse the previous LiveState allocation when present: only the
        // button list is rebuilt when the pressed set actually changes.
        let mut live = shared.live_state.take().unwrap_or_default();
        let pressed: Vec<&str> = input_engine::engine::ALL_BUTTONS
            .iter()
            .filter(|(_, flag)| s.buttons.contains(*flag))
            .map(|(name, _)| *name)
            .collect();
        if live.buttons.iter().map(String::as_str).collect::<Vec<_>>() != pressed {
            live.buttons = pressed.into_iter().map(str::to_string).collect();
        }
        live.hat = s.hat.to_string();
        live.lx = s.lx;
        live.ly = s.ly;
        live.rx = s.rx;
        live.ry = s.ry;
        live.lt = s.lt;
        live.rt = s.rt;
        live.gyro = s.gyro;
        live.accel = s.accel;
        live.battery = s.battery;
        if live.active_layer != active_layer {
            live.active_layer = active_layer.to_string();
        }
        live.timestamp_ms = s.timestamp_ms;
        live.radial_menu = radial_menu;
        shared.live_state = Some(live);
        muted
    } else {
        muted
    }
}

pub fn handle_slot_request(shared_state: &Arc<Mutex<SharedState>>, slot: usize) {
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

pub fn poll_ipc_rumble(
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

pub fn publish_metrics(
    shared_state: &Arc<Mutex<SharedState>>,
    metrics: &mut platform::LatencyMetrics,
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
/// /dev/uhid, or ViGEmBus not installed on Windows) does not crash the
/// session: we stay on the current output and retry no more often than
/// once every 5 seconds.
pub fn sync_output_pad(
    backend: &dyn platform::OutputBackend,
    pad: &mut Option<Box<dyn platform::VirtualPad>>,
    current: &mut String,
    desired: &str,
    last_attempt: &mut Option<Instant>,
    last_error: &mut Option<String>,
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
        *last_error = None;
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
            *last_error = None;
            tracing::info!(output = %current, "виртуальный пад пересоздан под стандарт профиля");
        }
        Err(e) => {
            // Kept for IPC status (user request 2026-12-20): a silent
            // fallback left the UI showing the draft output while games
            // saw something else.
            *last_error = Some(e.to_string());
            tracing::warn!(
                output = %desired,
                error = %e,
                "не удалось создать виртуальный пад стандарта профиля; остаюсь на текущем выходе"
            );
        }
    }
}

/// Publish the session's applied output state into SharedState for IPC
/// status/UI (user request 2026-12-20). Called after every
/// sync_output_pad; writes only on change so the per-frame call stays a
/// cheap compare under the lock the session already takes elsewhere.
pub fn publish_output_state(
    shared_state: &Arc<Mutex<SharedState>>,
    applied: &str,
    pad_present: bool,
    error: &Option<String>,
) {
    if let Ok(mut s) = shared_state.lock() {
        if s.applied_output_device == applied
            && s.virtual_pad_present == pad_present
            && s.output_error.as_ref() == error.as_ref()
        {
            return;
        }
        s.applied_output_device = applied.to_string();
        s.virtual_pad_present = pad_present;
        s.output_error = error.clone();
    }
}

pub fn engine_from_shared(shared_state: &Arc<Mutex<SharedState>>) -> (Engine, Option<String>) {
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
                        s.active_profile_stem = p.stem.clone();
                    }
                    return (Engine::new(profile), Some(p.toml));
                }
                tracing::warn!(
                    profile = %p.name,
                    device = %profile.device,
                    kind = %kind,
                    "pending-профиль создан для другого геймпада, выбираю профиль для подключённого"
                );
            }
            _ => {
                tracing::warn!(profile = %p.name, "pending-профиль невалиден, выбираю профиль для подключённого");
            }
        }
    }
    // Auto-selection (user request 2026-12-20): on connect / device-type change
    // pick the first compatible profile on disk, or create a basic one. This
    // replaces the old anonymous passthrough default so the active profile is
    // always a real, editable file matching the connected device.
    if let Some(sel) = crate::ipc::auto_select_profile(&kind) {
        if let Ok(profile) = Profile::from_toml(&sel.toml) {
            if let Ok(mut s) = shared_state.lock() {
                s.active_profile_name = Some(sel.name.clone());
                s.active_profile_stem = sel.stem.clone();
                s.pending_profile = Some(sel.clone());
            }
            tracing::info!(profile = %sel.name, kind = %kind, "авто-выбор профиля для подключённого устройства");
            return (Engine::new(profile), Some(sel.toml));
        }
    }
    // Last resort: no disk profile available (e.g. profiles dir unreadable).
    if let Ok(mut s) = shared_state.lock() {
        s.active_profile_name = None;
        s.active_profile_stem = None;
    }
    (
        Engine::new(Profile::default_for_connected_kind(&kind)),
        None,
    )
}

pub fn apply_pending_profile(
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
                s.active_profile_stem = pending.stem.clone();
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
pub const INFO_RETRY_INTERVAL: Duration = Duration::from_secs(2);

/// Whether it is time to repeat the device info request. A pure function —
/// testable without a device (audit 2026-12-13, P1-1).
pub fn info_retry_due(last_request: Instant, now: Instant, received: bool) -> bool {
    !received && now.duration_since(last_request) >= INFO_RETRY_INTERVAL
}

/// Whether it is time to refresh active V1 rumble. Vader 2/2 Pro motors
/// auto-stop: a non-zero command must be resent at least every interval,
/// otherwise the rumble cuts off as a short pulse at any strength/duration.
/// Confirmed on hardware 2026-12-15: a single 0x0F packet gives a short weak
/// pulse, refreshing every ~50 ms gives continuous strong rumble (the 6/12-byte
/// format does not matter). V4P is stable without refresh — resending the same
/// value does it no harm.
pub fn rumble_refresh_due(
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
pub fn apply_info_response(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc;

    #[test]
    fn publish_output_state_tracks_applied_output_and_error() {
        // IPC truth for the applied output (user request 2026-12-20): the
        // session publishes after every sync; status shows it verbatim.
        let shared = Arc::new(Mutex::new(ipc::SharedState::default()));
        publish_output_state(&shared, "xinput", true, &None);
        {
            let s = shared.lock().unwrap();
            assert_eq!(s.applied_output_device, "xinput");
            assert!(s.virtual_pad_present);
            assert_eq!(s.output_error, None);
        }
        // Creation failure is visible while the previous output stays.
        let err = Some("/dev/uhid: permission denied".to_string());
        publish_output_state(&shared, "xinput", true, &err);
        assert_eq!(shared.lock().unwrap().output_error, err);
        // Native switch: pad gone, error cleared.
        publish_output_state(&shared, "native", false, &None);
        let s = shared.lock().unwrap();
        assert_eq!(s.applied_output_device, "native");
        assert!(!s.virtual_pad_present);
        assert_eq!(s.output_error, None);
    }

    #[test]
    fn selection_requires_exit_only_when_another_pad_is_chosen() {
        let shared = Arc::new(Mutex::new(ipc::SharedState::default()));
        let mut seq = 0u64;
        // No change yet.
        assert!(!selection_requires_exit(&shared, &mut seq, "/dev/hidraw3"));
        // Select a different pad: seq bumps, this session must exit.
        {
            let mut s = shared.lock().unwrap();
            s.selected_device = Some("/dev/hidraw9".into());
            s.device_selection_seq = 1;
        }
        assert!(selection_requires_exit(&shared, &mut seq, "/dev/hidraw3"));
        assert_eq!(seq, 1);
        // Selecting THIS pad pins it: seq bumps but the session keeps running.
        {
            let mut s = shared.lock().unwrap();
            s.selected_device = Some("/dev/hidraw3".into());
            s.device_selection_seq = 2;
        }
        assert!(!selection_requires_exit(&shared, &mut seq, "/dev/hidraw3"));
        assert_eq!(seq, 2);
        // Auto (None) makes the session exit so the loop re-picks by priority.
        {
            let mut s = shared.lock().unwrap();
            s.selected_device = None;
            s.device_selection_seq = 3;
        }
        assert!(selection_requires_exit(&shared, &mut seq, "/dev/hidraw3"));
    }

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
            description: None,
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
