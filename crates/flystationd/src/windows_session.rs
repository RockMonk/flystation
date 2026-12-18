//! Windows daemon session (port stages W1–W7).
//!
//! Reads the Flydigi V1 vendor interface (usage page 0xFFA0) through hidapi
//! (pure-Rust windows-native backend), a Switch Pro Controller (057e:2009,
//! W7b — the Vader 4 Pro in Switch mode emulates it) through hidapi, or a
//! physical XInput pad through the XInput API (W7a — in XInput mode the pad
//! is XUSB, not HID), reuses the flydigi-proto parsers and the input engine,
//! and outputs through the Windows PAL: ViGEmBus Xbox 360 pad + SendInput
//! keyboard/mouse. IPC is the cross-platform server from ipc.rs over a named
//! pipe. Physical-pad hiding via HidHide (W4) is managed by HidHideManager
//! below (XInput pads cannot be hidden — they are not HID).
//!
//! Deliberate limitations (see docs/WINDOWS.md):
//! - config/LED operations are rejected by the IPC gate until verified on
//!   hardware on Windows (no DeviceOpRunner here at all);
//! - no physical mouse (Raw Input) — mouse->stick is skipped;
//! - Sony sessions are Linux-only for now.

use crate::ipc::{IpcServer, SharedState};
use crate::session_common::{
    apply_info_response, apply_pending_profile, clear_session_state, engine_from_shared,
    handle_slot_request, info_retry_due, poll_ipc_rumble, publish_live_state, publish_metrics,
    record_macro_input, reject_pending_device_op, rumble_refresh_due, send_release_batch,
    sync_output_pad,
};
use platform::windows::hidhide::{full_image_name_from_path, instance_path_from_hid_path, HidHide};
use platform::windows::WindowsHotplug;
use platform::{HotplugEvent, HotplugMonitor, OutputBackend, VirtualKeyboard, VirtualMouse};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Which physical pad family a session hides via HidHide.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum PadFamily {
    #[default]
    FlydigiV1,
    SwitchPro,
}

/// Device instance paths of the family's HID interfaces currently present
/// (the physical pad exposes several; games read the gamepad ones, the daemon
/// reads its own). HidHide blacklists instance paths, not hidapi paths.
fn family_instance_paths(family: PadFamily) -> Vec<String> {
    let Ok(devices) = flydigi_proto::discovery::list() else {
        return Vec::new();
    };
    devices
        .iter()
        .filter(|d| match family {
            PadFamily::FlydigiV1 => flydigi_proto::discovery::is_flydigi_v1(d.vid, d.pid),
            PadFamily::SwitchPro => flydigi_proto::switch::is_switch_pro(d.vid, d.pid),
        })
        .filter_map(|d| instance_path_from_hid_path(&d.path))
        .collect()
}

/// Full NT image names of the daemon and the CLI (so both can still open the
/// hidden pad: the daemon for its session, the CLI for direct `buttons`/`rumble`).
fn whitelist_image_names() -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(n) = full_image_name_from_path(&exe) {
            names.push(n);
        }
        if let Some(dir) = exe.parent() {
            if let Some(n) = full_image_name_from_path(&dir.join("flystation-cli.exe")) {
                names.push(n);
            }
        }
    }
    names
}

/// Whether a device instance path belongs to the given pad family.
fn is_family_instance_path(family: PadFamily, path: &str) -> bool {
    let up = path.to_ascii_uppercase();
    match family {
        PadFamily::FlydigiV1 => {
            up.starts_with(r"HID\VID_04B4&PID_2412") || up.starts_with(r"HID\VID_37D7&")
        }
        PadFamily::SwitchPro => up.starts_with(r"HID\VID_057E&PID_2009"),
    }
}

/// Any pad family the daemon may hide — crash-leftover cleanup covers both.
fn is_managed_instance_path(path: &str) -> bool {
    is_family_instance_path(PadFamily::FlydigiV1, path)
        || is_family_instance_path(PadFamily::SwitchPro, path)
}

/// Whether a hotplug disconnect refers to the session's own device (audit
/// 2026-12-18, P2-8): unplugging a SECOND pad of a managed family (e.g. the
/// V1 dongle during a Switch session) must not tear down the active session.
/// The device-interface path is compared case-insensitively; the stall
/// timeout remains a fallback if the path formats ever differ.
fn disconnect_is_session_device(event_path: &str, session_path: &str) -> bool {
    event_path.eq_ignore_ascii_case(session_path)
}

/// Manages HidHide hiding of the physical pad according to the output mode:
/// hidden in virtual modes (xinput/switch-pro) ONLY while a virtual pad
/// actually exists, visible in native or when pad creation failed.
///
/// Uses the PERSISTENT blacklist (SET_BLACKLIST): the process-lifetime
/// session-blacklist IOCTLs exist only in HidHide master, not in the released
/// 1.5.230 driver (they return ERROR_INVALID_PARAMETER). To stay crash-safe the
/// manager saves the previous blacklist/active/inverse and restores them on
/// native/drop, and strips stale Flydigi/Switch entries a previous crashed run
/// may have left. Errors back off instead of spamming the hot loop. Without the
/// HidHide driver it warns once and keeps the session working.
#[derive(Default)]
struct HidHideManager {
    family: PadFamily,
    hh: Option<HidHide>,
    hidden: bool,
    prev_active: Option<bool>,
    prev_inverse: Option<bool>,
    prev_blacklist: Option<Vec<String>>,
    unavailable: bool,
    cleaned: bool,
    failures: u32,
    next_retry: Option<Instant>,
}

impl HidHideManager {
    fn sync(&mut self, output_device: &str, pad_present: bool) {
        // Hide only when a virtual pad actually exists (audit 2026-12-18,
        // P2-3): a profile with an unsupported output standard (e.g.
        // switch-pro carried over from Linux) or a persistent pad-creation
        // failure (no ViGEmBus) must not hide the physical pad — otherwise
        // the game sees nothing at all.
        let want_hidden = pad_present && !input_engine::profile::is_native_output(output_device);
        if self.hidden == want_hidden || self.unavailable {
            return;
        }
        if let Some(t) = self.next_retry {
            if Instant::now() < t {
                return;
            }
        }
        if self.hh.is_none() {
            match HidHide::open() {
                Ok(h) => self.hh = Some(h),
                Err(e) => {
                    self.unavailable = true;
                    tracing::warn!(
                        error = %e,
                        "HidHide недоступен (W4): в виртуальных режимах игры могут видеть и физический пад; установите драйвер HidHide"
                    );
                    return;
                }
            }
        }
        // One-time cleanup of Flydigi entries a previous crashed run may have
        // left in the persistent blacklist, so the pad is visible again.
        if !self.cleaned {
            self.cleaned = true;
            if let Err(e) = Self::cleanup_stale(self.hh.as_ref().unwrap()) {
                return self.fail(e);
            }
        }
        if want_hidden {
            let paths = family_instance_paths(self.family);
            if paths.is_empty() {
                // Pad not present yet — retry shortly, not every frame.
                self.next_retry = Some(Instant::now() + Duration::from_secs(1));
                return;
            }
            if let Err(e) = self.ensure_whitelist() {
                return self.fail(e);
            }
            if self.prev_inverse.is_none() {
                self.prev_inverse = Some(self.hh.as_ref().unwrap().get_inverse().unwrap_or(false));
            }
            let _ = self.hh.as_ref().unwrap().set_inverse(false);
            if self.prev_active.is_none() {
                self.prev_active = Some(self.hh.as_ref().unwrap().get_active().unwrap_or(false));
            }
            if self.prev_blacklist.is_none() {
                let cur = self
                    .hh
                    .as_ref()
                    .unwrap()
                    .get_blacklist()
                    .unwrap_or_default();
                self.prev_blacklist = Some(
                    cur.into_iter()
                        .filter(|p| !is_family_instance_path(self.family, p))
                        .collect(),
                );
            }
            let mut new = self.prev_blacklist.clone().unwrap_or_default();
            for p in &paths {
                if !new.iter().any(|x| x.eq_ignore_ascii_case(p)) {
                    new.push(p.clone());
                }
            }
            if let Err(e) = self.hh.as_ref().unwrap().set_blacklist(&new) {
                return self.fail(e);
            }
            if let Err(e) = self.hh.as_ref().unwrap().set_active(true) {
                let _ = self
                    .hh
                    .as_ref()
                    .unwrap()
                    .set_blacklist(&self.prev_blacklist.clone().unwrap_or_default());
                return self.fail(e);
            }
            self.hidden = true;
            self.failures = 0;
            self.next_retry = None;
            tracing::info!(
                interfaces = paths.len(),
                "HidHide: физический пад скрыт от игр (виртуальный режим)"
            );
        } else {
            let hh = self.hh.as_ref().unwrap();
            if let Some(b) = self.prev_blacklist.take() {
                let _ = hh.set_blacklist(&b);
            }
            if let Some(a) = self.prev_active.take() {
                let _ = hh.set_active(a);
            }
            if let Some(i) = self.prev_inverse.take() {
                let _ = hh.set_inverse(i);
            }
            self.hidden = false;
            self.failures = 0;
            self.next_retry = None;
            tracing::info!("HidHide: физический пад снова виден (native-режим)");
        }
    }

    fn fail(&mut self, e: std::io::Error) {
        self.failures = self.failures.saturating_add(1);
        let secs = 5u64
            .saturating_mul(2u64.saturating_pow(self.failures.min(6)))
            .min(60);
        self.next_retry = Some(Instant::now() + Duration::from_secs(secs));
        if self.failures == 1 {
            tracing::warn!(error = %e, "HidHide: операция не удалась, повтор с паузой");
        }
    }

    fn cleanup_stale(hh: &HidHide) -> std::io::Result<()> {
        let list = hh.get_blacklist()?;
        let clean: Vec<String> = list
            .iter()
            .filter(|p| !is_managed_instance_path(p))
            .cloned()
            .collect();
        if clean.len() != list.len() {
            hh.set_blacklist(&clean)?;
        }
        Ok(())
    }

    fn ensure_whitelist(&self) -> std::io::Result<()> {
        let hh = self.hh.as_ref().unwrap();
        let mut list = hh.get_whitelist()?;
        let mut changed = false;
        for name in whitelist_image_names() {
            if !list.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                list.push(name);
                changed = true;
            }
        }
        if changed {
            hh.set_whitelist(&list)?;
        }
        Ok(())
    }
}

impl Drop for HidHideManager {
    fn drop(&mut self) {
        if self.hidden {
            if let Some(hh) = &self.hh {
                if let Some(b) = &self.prev_blacklist {
                    let _ = hh.set_blacklist(b);
                }
                if let Some(a) = self.prev_active {
                    let _ = hh.set_active(a);
                }
                if let Some(i) = self.prev_inverse {
                    let _ = hh.set_inverse(i);
                }
            }
        }
    }
}

pub fn run_daemon() -> anyhow::Result<()> {
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        "flystationd starting (Windows)"
    );

    let _instance = flystation_ipc::SingleInstance::acquire()?;
    let shared_state = Arc::new(Mutex::new(SharedState::default()));
    // The shutdown flag exists before bind: Request::Shutdown (audit
    // 2026-12-18, P2-7) is the graceful stop path for a console-less
    // daemon (UI button / CLI stop); Ctrl+C shares the flag when present.
    let shutdown = Arc::new(AtomicBool::new(false));
    IpcServer::bind(shared_state.clone(), shutdown.clone())?.spawn();

    {
        let s = shutdown.clone();
        ctrlc::set_handler(move || {
            s.store(true, Ordering::SeqCst);
        })?;
    }

    // W5: WM_DEVICECHANGE hotplug gives instant connect/disconnect; polling
    // discovery stays as a fallback (same belt-and-braces as Linux udev).
    let hotplug = Arc::new(Mutex::new(WindowsHotplug::new()));
    while !shutdown.load(Ordering::SeqCst) {
        if let Ok(mut hp) = hotplug.lock() {
            while let Some(ev) = hp.next_event() {
                match &ev {
                    HotplugEvent::Connected { vid, pid, .. } => tracing::info!(
                        vid = format_args!("{vid:04x}"),
                        pid = format_args!("{pid:04x}"),
                        "устройство подключено (WM_DEVICECHANGE)"
                    ),
                    HotplugEvent::Disconnected { vid, pid, .. } => tracing::info!(
                        vid = format_args!("{vid:04x}"),
                        pid = format_args!("{pid:04x}"),
                        "устройство отключено (WM_DEVICECHANGE)"
                    ),
                }
            }
        }
        if let Some(p) = find_vendor_path() {
            if let Err(e) = run_session(&p, &shutdown, &shared_state, &hotplug) {
                tracing::warn!(error = %e, "сессия завершена, переподключение...");
            }
        } else if let Some(p) = find_switch_path() {
            // W7b: Switch Pro mode (057e:2009 HID), same priority as Linux.
            if let Err(e) = run_switch_session(&p, &shutdown, &shared_state, &hotplug) {
                tracing::warn!(error = %e, "сессия Switch Pro завершена, переподключение...");
            }
        } else if let Some(slot) = platform::windows::xinput::find_slot(None) {
            // W7a: XInput mode — the pad is an XUSB device, hidapi cannot see
            // it. No session is running here, so our own virtual pad is gone
            // and cannot be picked up by the scan.
            if let Err(e) = run_xinput_session(slot, &shutdown, &shared_state, &hotplug) {
                tracing::warn!(error = %e, "сессия XInput завершена, переподключение...");
            }
        } else {
            tracing::debug!("устройство не найдено, ожидание...");
            // Short idle tick so arrivals are picked up promptly; discovery
            // polling remains the fallback.
            std::thread::sleep(Duration::from_millis(100));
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

/// Path of the first Switch Pro Controller HID interface (057e:2009), W7b.
fn find_switch_path() -> Option<String> {
    let devices = flydigi_proto::discovery::list().ok()?;
    flydigi_proto::discovery::switch_path(&devices)
}

fn run_session(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
    hotplug: &Arc<Mutex<WindowsHotplug>>,
) -> anyhow::Result<()> {
    let result = run_session_inner(path, shutdown, shared_state, hotplug);
    clear_session_state(shared_state);
    result
}

fn run_session_inner(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
    hotplug: &Arc<Mutex<WindowsHotplug>>,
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
    // W4: HidHide hides the physical pad from games in virtual modes; the
    // manager warns once and keeps working if the driver is absent.
    let mut hidhide = HidHideManager::default();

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
        // W5: instant disconnect via WM_DEVICECHANGE — don't wait for the 3 s
        // stall timeout when the pad is physically unplugged. Only the
        // session's OWN device ends it (audit P2-8); a second pad of the
        // family disconnecting is ignored, the stall timeout is the fallback.
        if let Ok(mut hp) = hotplug.lock() {
            while let Some(ev) = hp.next_event() {
                if let HotplugEvent::Disconnected { path: ev_path, .. } = ev {
                    if disconnect_is_session_device(&ev_path, path) {
                        tracing::info!("устройство отключено (WM_DEVICECHANGE), завершение сессии");
                        return Ok(());
                    }
                }
            }
        }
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
        hidhide.sync(&engine.profile().output_device, pad.is_some());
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
        // read_start: the metrics semantics are shared with the Switch/XInput
        // sessions — read→send latency of this iteration (audit P3-6).
        let read_start = Instant::now();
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
                metrics.observe(read_start.elapsed());
            }
            // Info is processed independently of an input report in the same
            // batch (audit 2026-12-13, P1-1).
            if let Some((info_buf, info_len)) = info_report {
                apply_info_response(&info_buf[..info_len], &mut v1_model, shared_state);
                info_received = true;
            }
        } else if last_input.elapsed() > STALL_TIMEOUT {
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

/// Waiting for a Switch Pro reply (W7b, hidapi mirror of the Linux helper):
/// a `report_id` report, for a subcommand — with the command echoed in byte 14.
/// Input reports during initialization are skipped; a missing reply is not
/// fatal, the session still tries to read the standard stream.
fn switch_wait_for_reply(
    hid: &hidapi::HidDevice,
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

/// Reading stick calibration from SPI (W7b). User calibration starts with the
/// magic B2 A1, followed by the same 9 bytes as the factory one.
fn switch_read_calibration(
    hid: &hidapi::HidDevice,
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

/// Switch Pro initialization (W7b, hidapi mirror of the Linux sequence):
/// USB handshake/baud/no-timeout (skipped on Bluetooth — there is no 0x81
/// reply there), vibration and IMU enabled, player LED, stick calibrations
/// from SPI (user over factory), report mode 0x30 — last.
fn switch_init(
    hid: &hidapi::HidDevice,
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

fn run_switch_session(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
    hotplug: &Arc<Mutex<WindowsHotplug>>,
) -> anyhow::Result<()> {
    let result = run_switch_session_inner(path, shutdown, shared_state, hotplug);
    clear_session_state(shared_state);
    result
}

/// W7b: Switch Pro Controller (057e:2009) over hidapi — the Vader 4 Pro in
/// Switch mode emulates it. Same engine/output path as the V1 session; input
/// is the calibrated 0x30 report (sticks + IMU), rumble is HD-rumble report
/// 0x10 with the 50 ms refresh (the motors auto-stop, Linux parity).
fn run_switch_session_inner(
    path: &str,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
    hotplug: &Arc<Mutex<WindowsHotplug>>,
) -> anyhow::Result<()> {
    use flydigi_proto::switch;
    let api = hidapi::HidApi::new()?;
    let cpath = std::ffi::CString::new(path)
        .map_err(|_| anyhow::anyhow!("путь устройства содержит NUL: {path}"))?;
    let hid = api
        .open_path(&cpath)
        .map_err(|e| anyhow::anyhow!("open {path}: {e}"))?;
    let backend = platform::windows::WindowsOutput;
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
    tracing::info!("физическая мышь на Windows не читается (Raw Input — следующие этапы): mouse->stick пропущен");
    // W4/W7b: HidHide hides the Switch Pro HID interfaces in virtual modes.
    let mut hidhide = HidHideManager::default();
    hidhide.family = PadFamily::SwitchPro;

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
    let (left_cal, right_cal, mut counter) = switch_init(&hid);
    tracing::info!(profile = %engine.profile().name, path, "Switch Pro passthrough активен (hidapi + ViGEm/SendInput)");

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
    let mut prev_buttons = flydigi_proto::state::Buttons::empty();
    let mut muted = false;
    let mut was_muted = false;
    let mut last_analog: Option<Instant> = None;
    let mut prev_analog: Option<flystation_ipc::AnalogSample> = None;
    let mut mixer = platform::RumbleMixer::default();
    let mut current_rumble = (0u16, 0u16);
    let mut last_rumble_sent = Instant::now();
    let mut buf = [0u8; 64];

    while !shutdown.load(Ordering::SeqCst) {
        // Instant disconnect via WM_DEVICECHANGE (the W7b hotplug filter
        // accepts 057e:2009); only the session's OWN device ends it (audit
        // P2-8), the stall timeout remains a fallback.
        if let Ok(mut hp) = hotplug.lock() {
            while let Some(ev) = hp.next_event() {
                if let HotplugEvent::Disconnected { path: ev_path, .. } = ev {
                    if disconnect_is_session_device(&ev_path, path) {
                        tracing::info!("устройство отключено (WM_DEVICECHANGE), завершение сессии");
                        return Ok(());
                    }
                }
            }
        }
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
        hidhide.sync(&engine.profile().output_device, pad.is_some());
        reject_pending_device_op(shared_state, "Switch Pro");

        let read_start = Instant::now();
        let n = hid.read_timeout(&mut buf, 5)?;
        if n > 0 {
            if let Some(mut s) = switch::parse_input_calibrated(&buf[..n], &left_cal, &right_cal) {
                last_input = Instant::now();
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
                if let Some(slot_req) = out.slot_request {
                    handle_slot_request(shared_state, slot_req);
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
                metrics.observe(read_start.elapsed());
            }
        } else if last_input.elapsed() > STALL_TIMEOUT {
            anyhow::bail!("поток Switch Pro завис: нет репортов 0x30 дольше {STALL_TIMEOUT:?}");
        }

        // IPC rumble + game FF + combo mixing; HD-rumble report 0x10 with the
        // packet counter, refreshed every 50 ms while active (auto-stop motors).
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
            last_rumble_sent = rumble_now;
        } else if current_rumble != (0, 0) && last_rumble_sent.elapsed() >= RUMBLE_REFRESH {
            hid.write(&switch::rumble_packet(
                counter,
                current_rumble.0,
                current_rumble.1,
            ))?;
            counter = (counter + 1) & 0x0f;
            last_rumble_sent = rumble_now;
        }
        if last_metrics.elapsed() >= METRICS_INTERVAL {
            last_metrics = Instant::now();
            publish_metrics(shared_state, &mut metrics);
        }
    }
    let _ = hid.write(&switch::rumble_packet(counter, 0, 0));
    Ok(())
}

/// Identify the XInput slot of our own virtual pad: send a distinctive
/// stick-only probe (no buttons — nothing gets "pressed" in games), find the
/// slot that mirrors it, restore the neutral state. ViGEm's get_user_index
/// cannot be used: it returns the bus-internal index, which collides with a
/// physical pad's slot (live W7a: physical slot 0, virtual slot 1, index 0).
/// Runs once per virtual-pad creation; None if the probe was not seen yet
/// (the session loop retries with backoff — the probe moves the sticks,
/// retrying every frame would jitter them in games, audit P3-5).
fn probe_virtual_slot(pad: &mut dyn platform::VirtualPad) -> Option<u32> {
    use platform::windows::xinput;
    let probe = flydigi_proto::state::DeviceState {
        lx: 31337,
        ly: -31337,
        rx: -31337,
        ry: 31337,
        ..Default::default()
    };
    let want = platform::xusb::state_to_xusb(&probe);
    pad.send(&probe).ok()?;
    let mut found = None;
    for _ in 0..10 {
        for s in 0..xinput::XUSER_MAX_COUNT {
            if xinput::peek_report(s) == Some(want) {
                found = Some(s);
                break;
            }
        }
        if found.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = pad.send(&flydigi_proto::state::DeviceState::default());
    found
}

fn run_xinput_session(
    slot: u32,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
    hotplug: &Arc<Mutex<WindowsHotplug>>,
) -> anyhow::Result<()> {
    let result = run_xinput_session_inner(slot, shutdown, shared_state, hotplug);
    clear_session_state(shared_state);
    result
}

/// W7a: physical pad in XInput mode (XUSB, not HID). Same engine/output path
/// as the V1 session; input comes from XInputGetState, rumble goes to
/// XInputSetState. No device info/config (XInput carries none), no HidHide
/// (XInput devices cannot be hidden), no host-polling decimation.
fn run_xinput_session_inner(
    slot: u32,
    shutdown: &AtomicBool,
    shared_state: &Arc<Mutex<SharedState>>,
    hotplug: &Arc<Mutex<WindowsHotplug>>,
) -> anyhow::Result<()> {
    use platform::windows::xinput;
    let mut pad_in = xinput::XInputPad::open(slot)
        .map_err(|e| anyhow::anyhow!("open XInput slot {slot}: {e}"))?;
    let backend = platform::windows::WindowsOutput;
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
    tracing::info!("физическая мышь на Windows не читается (Raw Input — следующие этапы): mouse->stick пропущен");
    tracing::info!("XInput-пад не скрывается HidHide (не HID): в режиме xinput→xinput игра видит и физический пад");

    if let Ok(mut s) = shared_state.lock() {
        s.device_connected = true;
        s.device_path = Some(format!("xinput:{slot}"));
        s.device_kind = "xinput".to_string();
        s.device_info = None;
        s.led_summary = None;
        s.device_summary = None;
        s.led_blob = None;
        s.device_blob = None;
        s.led_op_error = None;
        s.device_cfg_error = None;
    }
    let (mut engine, mut applied_profile_toml) = engine_from_shared(shared_state);
    tracing::info!(profile = %engine.profile().name, slot, "XInput passthrough активен (XInput API + ViGEm/SendInput)");

    const METRICS_INTERVAL: Duration = Duration::from_secs(1);
    const LIVE_INTERVAL: Duration = Duration::from_millis(33);
    // Idle pacing: XInputGetState is cheap; the packet number deduplicates,
    // so a short sleep loses no reports and keeps the CPU quiet.
    const IDLE_SLEEP: Duration = Duration::from_millis(2);
    let mut metrics = platform::LatencyMetrics::new();
    let mut last_metrics = Instant::now();
    let mut last_live: Option<Instant> = None;
    let mut last_frame: Option<Instant> = None;
    // XInput slot of our own virtual pad, discovered by a probe right after
    // creation (ViGEm get_user_index is unreliable — see xinput.rs docs).
    let mut virtual_slot: Option<u32> = None;
    // Probe backoff (audit 2026-12-18, P3-5): 100 ms → 1 s between attempts,
    // give up after 10 (the collision guard stays off, warned once).
    let mut probe_attempts: u32 = 0;
    let mut next_probe_at: Option<Instant> = None;
    let mut ipc_rumble_until: Option<Instant> = None;
    let mut prev_buttons = flydigi_proto::state::Buttons::empty();
    let mut muted = false;
    let mut was_muted = false;
    let mut last_analog: Option<Instant> = None;
    let mut prev_analog: Option<flystation_ipc::AnalogSample> = None;
    let mut mixer = platform::RumbleMixer::default();

    while !shutdown.load(Ordering::SeqCst) {
        // Keep the hotplug queue fresh; XInput disconnect is detected by
        // XInputGetState (ERROR_DEVICE_NOT_CONNECTED), not WM_DEVICECHANGE
        // (the monitor watches the HID interface class only).
        if let Ok(mut hp) = hotplug.lock() {
            while hp.next_event().is_some() {}
        }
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
        reject_pending_device_op(shared_state, "XInput");
        // Guard: discover which slot our own virtual pad occupies (once per
        // creation). If it ever lands on the slot we read (physical reconnect
        // race), end the session instead of reading our own output.
        if let Some(p) = pad.as_mut() {
            if virtual_slot.is_none()
                && probe_attempts < 10
                && next_probe_at.map(|t| Instant::now() >= t).unwrap_or(true)
            {
                virtual_slot = probe_virtual_slot(p.as_mut());
                if virtual_slot == Some(slot) {
                    tracing::warn!(
                        slot,
                        "слот XInput занят собственным виртуальным падом, перезапуск сессии"
                    );
                    return Ok(());
                }
                if virtual_slot.is_none() {
                    probe_attempts += 1;
                    if probe_attempts >= 10 {
                        tracing::warn!(
                            slot,
                            "слот собственного виртуального пада не определён за 10 проб: \
                             защита от чтения своего выхода отключена"
                        );
                    } else {
                        let delay = Duration::from_millis(100)
                            .saturating_mul(1 << probe_attempts.min(3))
                            .min(Duration::from_secs(1));
                        next_probe_at = Some(Instant::now() + delay);
                    }
                }
            }
        } else {
            virtual_slot = None;
            probe_attempts = 0;
            next_probe_at = None;
        }
        let read_start = Instant::now();
        match pad_in.read() {
            Ok(Some(mut s)) => {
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
                if let Some(slot_req) = out.slot_request {
                    handle_slot_request(shared_state, slot_req);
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
                metrics.observe(read_start.elapsed());
            }
            Ok(None) => std::thread::sleep(IDLE_SLEEP),
            Err(e) if xinput::is_disconnected(&e) => {
                tracing::info!(slot, "XInput-пад отключён, завершение сессии");
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        }

        // IPC rumble + game FF from the virtual pad + combo mixing. XInput
        // rumble persists until changed — no periodic refresh like V1.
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
            let (l, r) = xinput::rumble_motors(cmd);
            match pad_in.set_rumble(l, r) {
                Ok(()) => {}
                Err(e) if xinput::is_disconnected(&e) => return Ok(()),
                Err(e) => return Err(e.into()),
            }
        }
        if last_metrics.elapsed() >= METRICS_INTERVAL {
            last_metrics = Instant::now();
            publish_metrics(shared_state, &mut metrics);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnect_filter_matches_only_the_session_device() {
        // Regression (audit 2026-12-18, P2-8): unplugging a second pad of a
        // managed family must not end the active session — only the
        // session's own device path does (case-insensitive).
        let session =
            r"\\?\hid#vid_04b4&pid_2412&mi_02#8&abc&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let same_upper =
            r"\\?\HID#VID_04B4&PID_2412&MI_02#8&ABC&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let other_instance =
            r"\\?\HID#VID_04B4&PID_2412&MI_02#9&def&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let switch_pad =
            r"\\?\HID#VID_057E&PID_2009#6&xyz&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert!(disconnect_is_session_device(session, session));
        assert!(disconnect_is_session_device(same_upper, session));
        assert!(!disconnect_is_session_device(other_instance, session));
        assert!(!disconnect_is_session_device(switch_pad, session));
    }

    #[test]
    fn hidhide_manager_native_never_hides() {
        let mut m = HidHideManager::default();
        m.sync("native", true);
        assert!(!m.hidden);
        assert!(m.hh.is_none());
    }

    #[test]
    fn hidhide_manager_without_a_virtual_pad_never_hides() {
        // Regression (audit 2026-12-18, P2-3): an unsupported output standard
        // (switch-pro on Windows) or a failed pad creation leaves no virtual
        // pad — the physical pad must stay visible, the driver untouched.
        let mut m = HidHideManager::default();
        m.sync("switch-pro", false);
        assert!(!m.hidden);
        assert!(m.hh.is_none(), "без виртуального пада драйвер не трогаем");
        m.sync("xinput", false);
        assert!(!m.hidden);
        assert!(m.hh.is_none());
    }

    #[test]
    fn whitelist_includes_the_current_executable() {
        let names = whitelist_image_names();
        assert!(!names.is_empty(), "current_exe должен давать NT image name");
        assert!(names[0].starts_with(r"\Device\"));
    }

    #[test]
    fn flydigi_instance_paths_recognized() {
        let f = PadFamily::FlydigiV1;
        assert!(is_family_instance_path(
            f,
            r"HID\VID_04B4&PID_2412&MI_02\8&abc&0&0000"
        ));
        assert!(is_family_instance_path(f, r"HID\VID_37D7&PID_3001&MI_00\x"));
        assert!(!is_family_instance_path(f, r"HID\VID_045E&PID_028E\01"));
        assert!(!is_family_instance_path(f, r"USB\VID_04B4&PID_2412\x"));
        assert!(!is_family_instance_path(f, r"HID\VID_057E&PID_2009\x"));
    }

    #[test]
    fn switch_instance_paths_recognized_and_managed_cleanup_covers_both() {
        let s = PadFamily::SwitchPro;
        assert!(is_family_instance_path(
            s,
            r"HID\VID_057E&PID_2009\6&abc&0&0000"
        ));
        assert!(!is_family_instance_path(
            s,
            r"HID\VID_04B4&PID_2412&MI_02\x"
        ));
        // Crash-leftover cleanup covers both families.
        assert!(is_managed_instance_path(r"HID\VID_057E&PID_2009\x"));
        assert!(is_managed_instance_path(r"HID\VID_04B4&PID_2412&MI_02\x"));
        assert!(!is_managed_instance_path(r"HID\VID_045E&PID_028E\01"));
    }

    #[test]
    fn hidhide_manager_switch_native_never_hides() {
        let mut m = HidHideManager::default();
        m.family = PadFamily::SwitchPro;
        m.sync("native", true);
        assert!(!m.hidden);
        assert!(m.hh.is_none());
    }
}
