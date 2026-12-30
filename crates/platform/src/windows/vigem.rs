//! Xbox 360 virtual pad via ViGEmBus (Windows port, W2).
//!
//! ViGEmClient.dll is loaded at runtime with libloading: no import library
//! is needed at build time, and a machine without ViGEmBus gets an honest
//! `ErrorKind::Unsupported` instead of a link failure. The DLL is MIT-licensed
//! (nefarius/ViGEmClient) and is loaded by absolute path next to flystationd.exe
//! first (DLL-planting protection), with a bare-name fallback to the default
//! search order — see docs/WINDOWS.md and packaging/windows.
//!
//! ViGEmClient is NOT thread-safe: every call is serialized by the client
//! mutex. The rumble notification callback runs on a ViGEm worker thread and
//! only touches its own `Arc<Mutex<..>>` slot.

use crate::xusb::{state_to_xusb, XusbReport};
use crate::{PlatformError, RumbleCommand, VirtualPad};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

type ClientHandle = *mut c_void;
type TargetHandle = *mut c_void;

const VIGEM_ERROR_NONE: u32 = 0x2000_0000;
const VIGEM_ERROR_BUS_NOT_FOUND: u32 = 0xE000_0001;

/// EVT_VIGEM_X360_NOTIFICATION (CALLBACK = stdcall; on x64 one convention).
type NotificationFn =
    unsafe extern "system" fn(ClientHandle, TargetHandle, u8, u8, u8, *mut c_void);

/// Dynamically resolved ViGEmClient exports (cdecl on x64).
struct Api {
    // Keep the library alive for as long as any function pointer is used.
    _lib: libloading::Library,
    alloc: unsafe extern "system" fn() -> ClientHandle,
    free: unsafe extern "system" fn(ClientHandle),
    connect: unsafe extern "system" fn(ClientHandle) -> u32,
    disconnect: unsafe extern "system" fn(ClientHandle),
    target_x360_alloc: unsafe extern "system" fn() -> TargetHandle,
    target_free: unsafe extern "system" fn(TargetHandle),
    target_add: unsafe extern "system" fn(ClientHandle, TargetHandle) -> u32,
    target_remove: unsafe extern "system" fn(ClientHandle, TargetHandle) -> u32,
    x360_update: unsafe extern "system" fn(ClientHandle, TargetHandle, XusbReport) -> u32,
    x360_register_notification:
        unsafe extern "system" fn(ClientHandle, TargetHandle, NotificationFn, *mut c_void) -> u32,
    x360_unregister_notification: unsafe extern "system" fn(TargetHandle),
}

// SAFETY: the raw handles inside Api are only used through the serialized
// VigemClient calls; the Library itself is thread-safe.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

/// Load ViGEmClient.dll: first the absolute path next to the executable,
/// then the bare name (default search order, application directory first).
/// The absolute path prevents DLL planting: a ViGEmClient.dll dropped into
/// CWD/PATH must not win over the one shipped with the daemon
/// (audit 2026-12-18, P2-6).
fn load_vigem_library() -> Result<libloading::Library, String> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let path = dir.join("ViGEmClient.dll");
            if path.exists() {
                // SAFETY: loading a DLL runs its DllMain; this is the
                // MIT-licensed ViGEmClient SDK shipped next to the daemon.
                return unsafe { libloading::Library::new(&path) }
                    .map_err(|e| format!("{}: {e}", path.display()));
            }
        }
    }
    // SAFETY: same contract; the default DLL search order applies.
    unsafe { libloading::Library::new("ViGEmClient.dll") }.map_err(|e| e.to_string())
}

fn load_api() -> Result<Arc<Api>, PlatformError> {
    static API: OnceLock<Result<Arc<Api>, String>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let lib = load_vigem_library().map_err(|e| {
            format!(
                "ViGEmClient.dll не найдена ({e}): установите драйвер ViGEmBus и положите \
                 ViGEmClient.dll рядом с flystationd.exe (см. docs/WINDOWS.md)"
            )
        })?;
        // SAFETY: each symbol is resolved with the exact signature declared
        // in ViGEm/Client.h; the library stays alive inside Api.
        let api = Api {
            alloc: *lib.get(b"vigem_alloc\0").map_err(|e| e.to_string())?,
            free: *lib.get(b"vigem_free\0").map_err(|e| e.to_string())?,
            connect: *lib.get(b"vigem_connect\0").map_err(|e| e.to_string())?,
            disconnect: *lib.get(b"vigem_disconnect\0").map_err(|e| e.to_string())?,
            target_x360_alloc: *lib
                .get(b"vigem_target_x360_alloc\0")
                .map_err(|e| e.to_string())?,
            target_free: *lib.get(b"vigem_target_free\0").map_err(|e| e.to_string())?,
            target_add: *lib.get(b"vigem_target_add\0").map_err(|e| e.to_string())?,
            target_remove: *lib
                .get(b"vigem_target_remove\0")
                .map_err(|e| e.to_string())?,
            x360_update: *lib
                .get(b"vigem_target_x360_update\0")
                .map_err(|e| e.to_string())?,
            x360_register_notification: *lib
                .get(b"vigem_target_x360_register_notification\0")
                .map_err(|e| e.to_string())?,
            x360_unregister_notification: *lib
                .get(b"vigem_target_x360_unregister_notification\0")
                .map_err(|e| e.to_string())?,
            _lib: lib,
        };
        Ok(Arc::new(api))
    })
    .clone()
    .map_err(|msg| PlatformError::Io(std::io::Error::new(std::io::ErrorKind::Unsupported, msg)))
}

fn vigem_err(op: &str, code: u32) -> PlatformError {
    let hint = if code == VIGEM_ERROR_BUS_NOT_FOUND {
        " (драйвер ViGEmBus не установлен или не запущен)"
    } else {
        ""
    };
    PlatformError::Other(format!("{op}: ViGEm error 0x{code:08X}{hint}"))
}

/// One connection to the bus driver. All calls go through `lock`.
struct VigemClient {
    api: Arc<Api>,
    handle: ClientHandle,
    lock: Mutex<()>,
}

// SAFETY: the handle is a process-wide driver connection used only under
// `lock`; ViGEmClient itself is not thread-safe, hence the serialization.
unsafe impl Send for VigemClient {}
unsafe impl Sync for VigemClient {}

impl VigemClient {
    fn new() -> Result<Self, PlatformError> {
        let api = load_api()?;
        // SAFETY: plain C API calls with valid arguments; results checked.
        unsafe {
            let handle = (api.alloc)();
            if handle.is_null() {
                return Err(PlatformError::Other("vigem_alloc вернул NULL".into()));
            }
            let rc = (api.connect)(handle);
            if rc != VIGEM_ERROR_NONE {
                (api.free)(handle);
                return Err(vigem_err("vigem_connect", rc));
            }
            Ok(Self {
                api,
                handle,
                lock: Mutex::new(()),
            })
        }
    }
}

impl Drop for VigemClient {
    fn drop(&mut self) {
        let _g = self.lock.lock();
        // SAFETY: handle is a connected client owned by this struct.
        unsafe {
            (self.api.disconnect)(self.handle);
            (self.api.free)(self.handle);
        }
    }
}

/// Rumble notification slot shared with the ViGEm worker thread.
type FfSlot = Arc<Mutex<Option<RumbleCommand>>>;

/// Retired FF slots kept alive for the process lifetime. ViGEmClient
/// (pinned b66d02d) NEVER joins the detached notification thread:
/// `vigem_target_x360_unregister_notification` only nulls the callback
/// fields, so a late callback may still run with the registered userData
/// after the pad is dropped. Reclaiming the leaked Arc in Drop would free
/// the mutex under that callback (use-after-free). Instead the leaked
/// reference is retired here: a late callback still finds live memory.
/// Bounded by the number of pad creations (tens of bytes each).
static RETIRED_FF: Mutex<Vec<FfSlot>> = Mutex::new(Vec::new());

fn retire_ff_slot(slot: FfSlot) {
    if let Ok(mut g) = RETIRED_FF.lock() {
        g.push(slot);
    } else {
        // Poisoned retire list: leak the slot rather than free it under a
        // possibly running callback (same safety argument as above).
        std::mem::forget(slot);
    }
}

/// SAFETY (callback contract): `user` is the FfSlot leaked via Arc::into_raw
/// at registration. It is never freed: after unregister + target_remove the
/// leaked reference moves to RETIRED_FF, so even a late callback (the SDK
/// does not join its notification thread) dereferences live memory.
unsafe extern "system" fn on_x360_notification(
    _client: ClientHandle,
    _target: TargetHandle,
    large: u8,
    small: u8,
    _led: u8,
    user: *mut c_void,
) {
    if user.is_null() {
        return;
    }
    // SAFETY: `user` is the `Arc::into_raw` pointer leaked at registration
    // and retired (never freed) on drop, so it stays live for any late
    // callback; null was checked above.
    let slot = unsafe { &*(user as *const Mutex<Option<RumbleCommand>>) };
    if let Ok(mut g) = slot.lock() {
        *g = Some(RumbleCommand {
            left: (large as u16) << 8,
            right: (small as u16) << 8,
            left_trigger: 0,
            right_trigger: 0,
        });
    }
}

pub struct X360Pad {
    client: Arc<VigemClient>,
    target: TargetHandle,
    ff: FfSlot,
    /// Last successfully sent report: identical frames are skipped, so a
    /// 1000 Hz input stream does not ioctl the bus driver without changes.
    last: XusbReport,
}

// SAFETY: the target handle is used only from the session thread (VirtualPad
// is Send but not Sync); the callback side is guarded by the FfSlot mutex.
unsafe impl Send for X360Pad {}

impl X360Pad {
    pub fn new() -> Result<Self, PlatformError> {
        let client = Arc::new(VigemClient::new()?);
        let api = client.api.clone();
        let ff: FfSlot = Arc::new(Mutex::new(None));
        // SAFETY: allocation/registration sequence with checked results; on
        // every error path the already-acquired resources are released.
        unsafe {
            let target = (api.target_x360_alloc)();
            if target.is_null() {
                return Err(PlatformError::Other(
                    "vigem_target_x360_alloc вернул NULL".into(),
                ));
            }
            // Plug the device in BEFORE registering the notification: the bus
            // assigns target->SerialNo only in vigem_target_add, and
            // register_notification rejects a target with SerialNo == 0 via
            // VIGEM_ERROR_INVALID_TARGET (0xE0000003).
            let rc = {
                let _g = client.lock.lock();
                (api.target_add)(client.handle, target)
            };
            if rc != VIGEM_ERROR_NONE {
                (api.target_free)(target);
                return Err(vigem_err("vigem_target_add", rc));
            }
            let raw = Arc::into_raw(ff.clone());
            let rc = (api.x360_register_notification)(
                client.handle,
                target,
                on_x360_notification,
                raw as *mut c_void,
            );
            if rc != VIGEM_ERROR_NONE {
                drop(Arc::from_raw(raw));
                let _g = client.lock.lock();
                (api.target_remove)(client.handle, target);
                (api.target_free)(target);
                return Err(vigem_err("register_notification", rc));
            }
            tracing::info!("виртуальный пад Xbox 360 создан (ViGEmBus)");
            Ok(Self {
                client,
                target,
                ff,
                last: XusbReport::default(),
            })
        }
    }
}

impl VirtualPad for X360Pad {
    fn send(&mut self, state: &flydigi_proto::state::DeviceState) -> Result<(), PlatformError> {
        let report = state_to_xusb(state);
        if report == self.last {
            return Ok(());
        }
        let api = &self.client.api;
        let _g = self.client.lock.lock();
        // SAFETY: client/target are live handles owned by self; report is a
        // plain 12-byte repr(C) value passed per the x64 ABI.
        let rc = unsafe { (api.x360_update)(self.client.handle, self.target, report) };
        if rc != VIGEM_ERROR_NONE {
            // `last` is updated only on success: the next frame resends the
            // same diff instead of losing the transition (LinuxPad semantics).
            return Err(vigem_err("vigem_target_x360_update", rc));
        }
        self.last = report;
        Ok(())
    }

    fn poll_ff(&mut self) -> Result<Option<RumbleCommand>, PlatformError> {
        Ok(self.ff.lock().ok().and_then(|mut g| g.take()))
    }
}

impl Drop for X360Pad {
    fn drop(&mut self) {
        let api = &self.client.api;
        {
            let _g = self.client.lock.lock();
            // SAFETY: unregister nulls the callback fields; target_remove
            // unplugs the device and aborts the pending notification IOCTL
            // (the worker thread exits on ERROR_OPERATION_ABORTED).
            unsafe {
                (api.x360_unregister_notification)(self.target);
                (api.target_remove)(self.client.handle, self.target);
            }
        }
        // ViGEmClient (b66d02d) does NOT join the detached notification
        // thread: it may have read target->Notification just before the
        // unregister and still be dispatching a callback. A bounded grace
        // period lets it finish before the target struct is freed (the
        // thread dereferences it). The upstream race cannot be fully closed
        // without patching the EOL SDK; the grace period plus the retired
        // FF slot make it practically unreachable and memory-safe for us.
        std::thread::sleep(Duration::from_millis(100));
        {
            let _g = self.client.lock.lock();
            // SAFETY: after the grace period no callback dispatch is in
            // flight; the target is unplugged and owned by self.
            unsafe {
                (api.target_free)(self.target);
            }
        }
        // Reclaim the LEAKED reference (from Arc::into_raw at registration)
        // into the retired list — never free it: a late callback must still
        // find a live mutex. self.ff keeps its own reference until drop.
        // SAFETY: reclaims exactly the reference leaked via `Arc::into_raw`
        // at registration; `self.ff` still holds its own reference.
        let leaked = unsafe { Arc::from_raw(Arc::as_ptr(&self.ff)) };
        retire_ff_slot(leaked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_ff_slot_stays_alive_and_usable() {
        // Regression (audit 2026-12-18, P1-1): the SDK does not join its
        // detached notification thread, so the leaked Arc must never be
        // freed in Drop. Simulate registration (into_raw) + retirement and
        // invoke the callback through the raw pointer afterwards: the
        // memory must still be live and writable.
        let slot: FfSlot = Arc::new(Mutex::new(None));
        let raw = Arc::into_raw(slot.clone());
        let leaked = unsafe { Arc::from_raw(raw) };
        retire_ff_slot(leaked);
        // The retired list holds a reference: the slot is alive.
        assert!(Arc::strong_count(&slot) >= 2);
        unsafe {
            on_x360_notification(
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                200,
                100,
                0,
                raw as *mut c_void,
            );
        }
        let g = slot.lock().unwrap();
        let cmd = g.expect("callback записал команду");
        assert_eq!((cmd.left, cmd.right), (200 << 8, 100 << 8));
    }

    #[test]
    fn without_vigem_the_error_is_unsupported_not_a_panic() {
        // CI runners have no ViGEmClient.dll. On a machine with the DLL the
        // pad may legitimately create — skip instead of failing.
        if load_api().is_ok() {
            return;
        }
        let err = X360Pad::new().err().expect("без ViGEm пад не создаётся");
        match err {
            PlatformError::Io(e) => assert_eq!(e.kind(), std::io::ErrorKind::Unsupported),
            other => panic!("ожидали Io(Unsupported), получили {other:?}"),
        }
    }

    #[test]
    fn x360_pad_creates_updates_and_drops_when_bus_available() {
        // Regression: register_notification must run AFTER target_add, else
        // ViGEm rejects the unattached target with INVALID_TARGET (0xE0000003).
        // Needs the ViGEmBus driver; skip where the DLL or the driver is absent
        // (CI runners), but exercise the full create/update/drop path on hardware.
        if load_api().is_err() {
            return;
        }
        let mut pad = match X360Pad::new() {
            Ok(p) => p,
            Err(e) => {
                let msg = format!("{e:?}");
                assert!(
                    msg.contains("0xE0000001") || msg.contains("Unsupported"),
                    "ожидали отсутствие драйвера ViGEmBus, получили {msg}"
                );
                return;
            }
        };
        let state = flydigi_proto::state::DeviceState::default();
        pad.send(&state).expect("обновление виртуального пада");
        let _ = pad.poll_ff();
        drop(pad);
    }
}
