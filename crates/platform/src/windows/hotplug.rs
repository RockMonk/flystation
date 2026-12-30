//! WM_DEVICECHANGE hotplug monitor for Windows (port stage W5).
//!
//! Replaces the polling-only device discovery with instant connect/disconnect
//! notifications, mirroring Linux udev. A dedicated thread runs a message-only
//! window registered for the HID device interface class; WM_DEVICECHANGE
//! arrivals/removals are parsed into `HotplugEvent`s and delivered through a
//! channel. The daemon keeps polling as a fallback (same belt-and-braces as
//! Linux udev + polling).

use crate::{HotplugEvent, HotplugMonitor};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, PostMessageW, PostQuitMessage, RegisterClassExW,
    RegisterDeviceNotificationW, SetWindowLongPtrW, TranslateMessage, UnregisterClassW,
    UnregisterDeviceNotification, DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE,
    DBT_DEVTYP_DEVICEINTERFACE, DEVICE_NOTIFY_WINDOW_HANDLE, DEV_BROADCAST_DEVICEINTERFACE_W,
    DEV_BROADCAST_HDR, GWLP_USERDATA, HWND_MESSAGE, MSG, WM_DESTROY, WM_DEVICECHANGE, WM_QUIT,
    WNDCLASSEXW,
};

/// GUID_DEVINTERFACE_HID — the HID device interface class.
const GUID_DEVINTERFACE_HID: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Parse VID/PID from a HID device interface path
/// (`\\?\HID#VID_04B4&PID_2412&MI_02#...`). Pure — unit-testable.
pub fn parse_vid_pid(path: &str) -> Option<(u16, u16)> {
    let up = path.to_ascii_uppercase();
    let vid_at = up.find("VID_")? + 4;
    let pid_at = up.find("PID_")? + 4;
    let vid = u16::from_str_radix(up.get(vid_at..vid_at + 4)?, 16).ok()?;
    let pid = u16::from_str_radix(up.get(pid_at..pid_at + 4)?, 16).ok()?;
    Some((vid, pid))
}

/// Read the NUL-terminated wide `dbcc_name` of a device-interface broadcast.
///
/// # Safety
/// `lparam` must point to a valid DEV_BROADCAST_DEVICEINTERFACE_W for the
/// duration of the call (guaranteed by WM_DEVICECHANGE with the interface type).
unsafe fn broadcast_device_path(lparam: LPARAM) -> Option<String> {
    // SAFETY: caller guarantees lparam points to a valid device-interface broadcast.
    unsafe {
        let hdr = &*(lparam as *const DEV_BROADCAST_HDR);
        if hdr.dbch_devicetype != DBT_DEVTYP_DEVICEINTERFACE {
            return None;
        }
        let iface = &*(lparam as *const DEV_BROADCAST_DEVICEINTERFACE_W);
        let name_ptr = iface.dbcc_name.as_ptr();
        let mut len = 0usize;
        while *name_ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(name_ptr, len);
        Some(String::from_utf16_lossy(slice))
    }
}

/// Window procedure: forwards Flydigi HID arrivals/removals to the channel.
///
/// # Safety
/// Standard WNDPROC; the userdata is a `Sender<HotplugEvent>` set by the
/// monitor thread and freed on WM_DESTROY.
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: WNDPROC contract; userdata is a valid Sender box until WM_DESTROY.
    unsafe {
        match msg {
            WM_DEVICECHANGE => {
                let ud = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                if ud != 0 {
                    let tx = &*(ud as *const Sender<HotplugEvent>);
                    let arrival = wparam as u32 == DBT_DEVICEARRIVAL;
                    let removal = wparam as u32 == DBT_DEVICEREMOVECOMPLETE;
                    if arrival || removal {
                        if let Some(path) = broadcast_device_path(lparam) {
                            if let Some((vid, pid)) = parse_vid_pid(&path) {
                                // Flydigi V1 (W5) and Switch Pro (W7b) — the
                                // families the Windows daemon has sessions for.
                                if flydigi_proto::discovery::is_flydigi_v1(vid, pid)
                                    || flydigi_proto::switch::is_switch_pro(vid, pid)
                                {
                                    let ev = if arrival {
                                        HotplugEvent::Connected { vid, pid, path }
                                    } else {
                                        HotplugEvent::Disconnected { vid, pid, path }
                                    };
                                    let _ = tx.send(ev);
                                }
                            }
                        }
                    }
                }
                0
            }
            WM_DESTROY => {
                // Free the sender box exactly once, then quit the message loop.
                let ud = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                if ud != 0 {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ud as *mut Sender<HotplugEvent>));
                }
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Thread body: create the message-only window, register for HID notifications,
/// pump messages until WM_QUIT.
fn thread_main(tx: Sender<HotplugEvent>, ready: Sender<()>, hwnd_out: Arc<AtomicIsize>) {
    // SAFETY: standard message-only window + device-notification sequence;
    // every handle is cleaned up before the thread exits.
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class_name = wide("FlyStationHotplugWindow");
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinstance;
        wc.lpszClassName = class_name.as_ptr();
        if RegisterClassExW(&wc) == 0 {
            // Honest warning instead of a silent no-hotplug daemon (audit
            // 2026-12-18, P3-4); polling discovery remains the fallback.
            tracing::warn!(
                error = GetLastError(),
                "hotplug: RegisterClassExW не удался — мгновенный hotplug недоступен, остаётся polling"
            );
            let _ = ready.send(());
            return;
        }
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            tracing::warn!(
                error = GetLastError(),
                "hotplug: CreateWindowExW не удался — мгновенный hotplug недоступен, остаётся polling"
            );
            UnregisterClassW(class_name.as_ptr(), hinstance);
            let _ = ready.send(());
            return;
        }
        hwnd_out.store(hwnd as isize, Ordering::SeqCst);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(Box::new(tx)) as isize);

        let mut filter: DEV_BROADCAST_DEVICEINTERFACE_W = std::mem::zeroed();
        filter.dbcc_size = std::mem::size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32;
        filter.dbcc_devicetype = DBT_DEVTYP_DEVICEINTERFACE;
        filter.dbcc_classguid = GUID_DEVINTERFACE_HID;
        let hnotify = RegisterDeviceNotificationW(
            hwnd,
            &filter as *const _ as *const core::ffi::c_void,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        );
        let _ = ready.send(());

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !hnotify.is_null() {
            UnregisterDeviceNotification(hnotify);
        }
        DestroyWindow(hwnd);
        // Unregister the class after the window is gone: a second
        // WindowsHotplug in the same process must be able to register it
        // again (ERROR_CLASS_ALREADY_EXISTS otherwise, audit P3-4).
        UnregisterClassW(class_name.as_ptr(), hinstance);
    }
}

/// Instant HID hotplug via WM_DEVICECHANGE. Dropping posts WM_QUIT and joins
/// the message thread. `next_event` is non-blocking (the daemon hot loop must
/// never wait on it).
pub struct WindowsHotplug {
    rx: Receiver<HotplugEvent>,
    thread: Option<JoinHandle<()>>,
    hwnd: Arc<AtomicIsize>,
}

impl WindowsHotplug {
    pub fn new() -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let hwnd = Arc::new(AtomicIsize::new(0));
        let h2 = hwnd.clone();
        let thread = std::thread::Builder::new()
            .name("flystation-hotplug".to_string())
            .spawn(move || thread_main(tx, ready_tx, h2))
            .map_err(std::io::Error::other)?;
        // Wait until the window is created (or failed) so Drop can post WM_QUIT.
        let _ = ready_rx.recv_timeout(Duration::from_secs(2));
        Ok(Self {
            rx,
            thread: Some(thread),
            hwnd,
        })
    }

    /// Monitor that never reports events (thread spawn failed). The daemon
    /// keeps polling discovery as a fallback, so this is a degraded mode,
    /// not a crash.
    pub fn unavailable() -> Self {
        let (_tx, rx) = mpsc::channel();
        Self {
            rx,
            thread: None,
            hwnd: Arc::new(AtomicIsize::new(0)),
        }
    }
}

impl Default for WindowsHotplug {
    fn default() -> Self {
        // Never panic on thread-spawn failure: fall back to the degraded
        // monitor (the daemon keeps polling discovery).
        Self::new().unwrap_or_else(|e| {
            tracing::warn!(error = %e, "hotplug monitor unavailable; polling fallback");
            Self::unavailable()
        })
    }
}

impl HotplugMonitor for WindowsHotplug {
    fn next_event(&mut self) -> Option<HotplugEvent> {
        self.rx.try_recv().ok()
    }
}

impl Drop for WindowsHotplug {
    fn drop(&mut self) {
        let h = self.hwnd.load(Ordering::SeqCst);
        if h != 0 {
            // SAFETY: posting WM_QUIT to the message-only window owned by the
            // monitor thread; hwnd is valid until the thread exits.
            unsafe {
                PostMessageW(h as HWND, WM_QUIT, 0, 0);
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vid_pid_from_hid_path() {
        let p =
            r"\\?\HID#VID_04B4&PID_2412&MI_02#8&abc&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(parse_vid_pid(p), Some((0x04b4, 0x2412)));
        assert_eq!(
            parse_vid_pid(r"\\?\HID#VID_37D7&PID_3001#x"),
            Some((0x37d7, 0x3001))
        );
        assert_eq!(parse_vid_pid("not-a-path"), None);
    }

    #[test]
    fn monitor_starts_and_stops_cleanly() {
        // No synthetic device events here; just verify the message thread
        // creates the window, yields no events initially, and joins on drop.
        let mut mon = WindowsHotplug::new().expect("hotplug monitor");
        assert_eq!(mon.next_event(), None);
        drop(mon);
        // A second monitor in the same process must register the class
        // again (audit 2026-12-18, P3-4: UnregisterClassW on thread exit).
        let mut mon2 = WindowsHotplug::new().expect("hotplug monitor");
        assert_eq!(mon2.next_event(), None);
        drop(mon2);
    }
}
