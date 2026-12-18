//! Automatic hiding/restoring of the Flydigi V1 game interface.
//!
//! On kernel 7.x HIDIOCGRAB was removed, so in virtual modes the game
//! interface (iface 0) is unbound from hid-generic by a udev rule when
//! the dongle is connected. In native output mode it must be returned
//! to the system, and when leaving native it must be unbound again.
//! Only root can write to sysfs bind/unbind, so the daemon invokes the
//! helper /usr/local/bin/flystation-hid-switch via sudo -n
//! (rule: contrib/sudoers.d/flystation-hid). If the helper is not
//! installed, the daemon logs a warning and keeps working:
//! the native mode keyboard/mouse still work regardless.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

const HELPER: &str = "/usr/local/bin/flystation-hid-switch";
const RETRY_INTERVAL: Duration = Duration::from_secs(5);
/// Upper bound on waiting for the helper in the background thread: a stuck
/// `sudo` must not hang forever, but it no longer blocks the daemon session (audit 2026-12-10).
const HELPER_TIMEOUT: Duration = Duration::from_secs(5);

/// HID_PHYS from the device's uevent, e.g.
/// "usb-0000:0a:00.3-2.1/input0".
pub fn hid_phys(uevent: &str) -> Option<&str> {
    uevent
        .lines()
        .find_map(|line| line.strip_prefix("HID_PHYS="))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// The game interface is iface 0 only (HID_PHYS .../input0).
/// Vendor (.../input2) and mouse (.../input1) are never touched.
pub fn is_game_interface(uevent: &str) -> bool {
    hid_phys(uevent)
        .map(|phys| phys.ends_with("/input0"))
        .unwrap_or(false)
}

/// Flydigi V1 device by directory name in /sys/bus/hid/devices:
/// 0003:04B4:2412.XXXX (Vader) or 0003:37D7:XXXX.* (other Flydigi).
pub fn is_flydigi_v1_device(dir_name: &str) -> bool {
    dir_name.starts_with("0003:04B4:2412.") || dir_name.starts_with("0003:37D7:")
}

/// In native mode the game interface is bound to hid-generic,
/// in virtual modes it is unbound.
pub fn desired_bound(output_device: &str) -> bool {
    input_engine::profile::is_native_output(output_device)
}

/// Whether the VID/PID is in the `SDL_GAMECONTROLLER_IGNORE_DEVICES` list
/// (comma-separated `0xVID/0xPID` entries, case-insensitive hex).
/// Pure function — testable without the environment.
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

/// In native mode a static SDL-ignore entry cancels out the interface restore:
/// SDL/Steam read the list from the environment at startup, and the game will
/// not see the physical gamepad even after a restart (audit 2026-12-13, P1-2).
/// The daemon warns once per session; the fix is to remove the entry
/// from ~/.config/environment.d/flystation.conf and log in again.
/// `sdl_ignore_env` is read by the caller once per session (the process
/// environment does not change) — no allocations in the hot loop.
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

/// (whether there is at least one game interface, whether all are bound).
/// The second is None when the interfaces are in a mixed state.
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

/// Ceiling for the backoff between helper attempts after consecutive errors.
const BACKOFF_MAX: Duration = Duration::from_secs(60);

/// Interval until the next attempt: RETRY_INTERVAL, doubling for each
/// consecutive helper error, capped at BACKOFF_MAX (audit P3-4:
/// previously the warn repeated every 5 s without backoff).
fn backoff_interval(failures: u32) -> Duration {
    let mult = 1u64.checked_shl(failures.min(16)).unwrap_or(u64::MAX);
    RETRY_INTERVAL
        .checked_mul(mult.min(u32::MAX as u64) as u32)
        .unwrap_or(BACKOFF_MAX)
        .min(BACKOFF_MAX)
}

/// Whether at least `interval` has passed since the last sysfs scan.
/// Pure function — testable without real sysfs or the helper.
fn retry_due(last_scan: Option<Instant>, now: Instant, interval: Duration) -> bool {
    last_scan
        .and_then(|t| now.checked_duration_since(t))
        .map(|d| d >= interval)
        .unwrap_or(true)
}

/// Result of a background helper run.
struct HelperOutcome {
    want_bound: bool,
    result: std::io::Result<std::process::Output>,
}

/// `sudo -n HELPER action` with a timeout ceiling. Runs in a separate
/// thread; the helper's output is small (a few lines), so polling without
/// reading the pipes until completion does not risk a deadlock on a full pipe buffer.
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
    /// When sysfs was last scanned (throttling until the next scan).
    last_scan: Option<Instant>,
    /// Last achieved state (bound), to avoid calling the helper
    /// and spamming the log on every frame.
    applied: Option<bool>,
    warned_missing_helper: bool,
    /// Consecutive helper errors — grow the backoff up to BACKOFF_MAX.
    failures: u32,
    /// Last desired state: a profile mode change resets the backoff —
    /// switching must not wait out a pause accumulated by errors
    /// of another mode.
    last_want: Option<bool>,
    /// A background helper run is in progress; the result is picked up by the next sync.
    pending: Option<Receiver<HelperOutcome>>,
}

impl HidVisibility {
    /// Bring the game interface visibility in line with the profile's output
    /// mode AND the virtual pad's existence: unbind (hide) only while a
    /// virtual pad actually exists (audit 2026-12-18, P2-3 — if pad creation
    /// failed, e.g. no access to /dev/uhid, the physical pad must stay
    /// visible, otherwise the game sees nothing at all).
    /// Called from the V1 session hot loop and must be non-blocking:
    /// sysfs scans no more often than `RETRY_INTERVAL`, `sudo` runs in a separate thread.
    pub fn sync(&mut self, output_device: &str, pad_present: bool) {
        let want_bound = desired_bound(output_device) || !pad_present;
        if self.last_want != Some(want_bound) {
            self.last_want = Some(want_bound);
            self.failures = 0;
        }

        // Pick up the background helper's result if it has already arrived.
        // While the helper is running, just return — the session does not wait.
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
        // Audit 2026-12-10 (P1): throttling goes BEFORE the sysfs scan. The scan
        // used to come first, and with the helper missing `applied` was never
        // set — sysfs was walked on every frame (~1000 Hz).
        let now = Instant::now();
        if !retry_due(self.last_scan, now, backoff_interval(self.failures)) {
            return;
        }
        self.last_scan = Some(now);
        let (any, current) = game_interfaces_state();
        if !any {
            return; // dongle not connected — nothing to switch
        }
        if current == Some(want_bound) {
            self.applied = Some(want_bound);
            return;
        }
        // current != want (or a mixed state) — the helper is needed.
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
        // Run in a separate thread with a timeout: the hot loop is blocked
        // neither for the duration of sudo nor if it hangs.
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
        // Hex case and whitespace don't matter; malformed entries are skipped.
        assert!(sdl_ignore_contains(
            " 0X04B4 / 0X2412 ,junk",
            0x04b4,
            0x2412
        ));
        assert!(!sdl_ignore_contains("", 0x04b4, 0x2412));
        assert!(!sdl_ignore_contains("0x04b4", 0x04b4, 0x2412));
        // New config (audit 2026-12-13): Flydigi removed, Switch kept.
        let new_list = "0x057e/0x2009";
        assert!(!sdl_ignore_contains(new_list, 0x04b4, 0x2412));
        assert!(sdl_ignore_contains(new_list, 0x057e, 0x2009));
    }

    #[test]
    fn retry_due_gates_sysfs_scan() {
        // Audit 2026-12-10 (P1): the sysfs scan runs at most once per RETRY_INTERVAL,
        // otherwise with the helper missing it repeats every frame.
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
        // Audit 2026-12-13 (P3-4): the interval grows with errors up to the ceiling,
        // a profile mode change resets the accumulated backoff.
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
        // After two errors the pause is 20 s: a scan after 6 s must not pass yet.
        let now = Instant::now();
        assert!(!retry_due(
            Some(now - Duration::from_secs(6)),
            now,
            backoff_interval(vis.failures)
        ));
        vis.apply_outcome(outcome(ok));
        assert_eq!(vis.failures, 0);
        assert_eq!(vis.applied, Some(true));

        // Changing the desired mode resets the backoff to the regular interval.
        vis.failures = 5;
        vis.last_want = Some(true);
        vis.last_scan = Some(Instant::now());
        vis.applied = None;
        vis.sync("xinput", true); // want_bound=false != last_want → failures=0
        assert_eq!(vis.failures, 0);
        assert_eq!(vis.last_want, Some(false));
    }

    #[test]
    fn sync_processes_pending_helper_outcome_without_blocking() {
        // A ready helper result is applied by the next sync without
        // waiting: applied is set from the outcome, no spawn is needed.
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
        vis.sync("native", true);
        assert_eq!(vis.applied, Some(true));
        assert!(vis.pending.is_none());
    }

    #[test]
    fn sync_throttles_before_scan() {
        // Fresh last_scan: sync must return before the sysfs scan —
        // last_scan is not overwritten and the helper is not spawned.
        let t = Instant::now();
        let mut vis = HidVisibility {
            last_scan: Some(t),
            ..HidVisibility::default()
        };
        vis.sync("xinput", true);
        assert_eq!(vis.last_scan, Some(t));
        assert!(vis.pending.is_none());
        assert!(!vis.warned_missing_helper);
    }

    #[test]
    fn sync_without_a_virtual_pad_keeps_the_pad_visible() {
        // Regression (audit 2026-12-18, P2-3, Linux analogue of the Windows
        // HidHide fix): a virtual-mode profile with no virtual pad (creation
        // failed) must keep the game interface bound — the physical pad
        // stays visible, otherwise the game sees nothing at all.
        let mut vis = HidVisibility::default();
        vis.sync("xinput", false);
        assert_eq!(
            vis.last_want,
            Some(true),
            "без пада интерфейс остаётся bound"
        );
        vis.sync("switch-pro", false);
        assert_eq!(vis.last_want, Some(true));
        // With a live virtual pad the virtual mode hides as before.
        vis.sync("xinput", true);
        assert_eq!(vis.last_want, Some(false));
    }
}
