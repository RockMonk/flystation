//! Physical XInput pad input (Windows port, W7a).
//!
//! In XInput mode the Flydigi pad (or any Xbox-compatible controller) is an
//! XUSB device, NOT HID: hidapi cannot see it at all. The state is read through
//! the XInput API (xinput1_4.dll on Windows 8+, resolved at runtime like
//! ViGEmClient.dll — no import library, honest `Unsupported` without the DLL).
//!
//! `XInputGetStateEx` (ordinal 100) is preferred over `XInputGetState`: only
//! the Ex variant reports the GUIDE button bit (0x0400). The conversion
//! XINPUT_GAMEPAD → DeviceState is the pure `xusb::xusb_to_state` (unit-tested
//! on every OS).
//!
//! Limitation: HidHide hides HID devices only — an XInput pad cannot be hidden
//! from games, so in xinput→xinput mode the game sees both the physical and
//! the virtual pad (documented in docs/WINDOWS.md).
//!
//! ViGEm note (live W7a): `vigem_target_x360_get_user_index` returns the
//! bus-INTERNAL target index (0 for the first target), NOT the XInput slot
//! xusb22 assigned — with a physical pad in slot 0 the virtual pad lands in
//! slot 1 while get_user_index still says 0. The daemon therefore identifies
//! its own virtual pad by a stick-only probe report (see windows_session),
//! never by get_user_index.

use crate::xusb::{xusb_to_state, XusbReport};
use crate::{PlatformError, RumbleCommand};
use flydigi_proto::state::DeviceState;
use std::io;
use std::sync::{Arc, OnceLock};
use windows_sys::Win32::Foundation::{
    FreeLibrary, ERROR_BAD_ARGUMENTS, ERROR_DEVICE_NOT_CONNECTED, ERROR_SUCCESS, HMODULE,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

/// XUSER_MAX_COUNT: XInput supports four controller slots.
pub const XUSER_MAX_COUNT: u32 = 4;
/// XInputGetCapabilities flag: gamepad devices only.
const XINPUT_FLAG_GAMEPAD: u32 = 0x0001;
/// XINPUT_DEVSUBTYPE_GAMEPAD.
const XINPUT_DEVSUBTYPE_GAMEPAD: u8 = 0x01;

/// XINPUT_GAMEPAD is byte-for-byte XusbReport (see xusb.rs).
/// XINPUT_STATE = DWORD dwPacketNumber + XINPUT_GAMEPAD.
#[repr(C)]
#[derive(Clone, Copy)]
struct XInputState {
    packet_number: u32,
    gamepad: XusbReport,
}

/// XINPUT_VIBRATION: two u16 motor speeds (0..=65535).
#[repr(C)]
#[derive(Clone, Copy)]
struct XInputVibration {
    left_motor: u16,
    right_motor: u16,
}

/// XINPUT_CAPABILITIES (only Type/SubType/Flags are used).
#[repr(C)]
#[derive(Clone, Copy)]
struct XInputCapabilities {
    kind: u8,
    subtype: u8,
    flags: u16,
    gamepad: XusbReport,
    vibration: XInputVibration,
}

type GetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
type SetStateFn = unsafe extern "system" fn(u32, *mut XInputVibration) -> u32;
type GetCapabilitiesFn = unsafe extern "system" fn(u32, u32, *mut XInputCapabilities) -> u32;

/// Dynamically resolved XInput exports. The API is thread-safe (unlike
/// ViGEmClient), no serialization mutex is needed.
struct Api {
    module: HMODULE,
    /// XInputGetStateEx when available (GUIDE bit), else XInputGetState.
    get_state: GetStateFn,
    set_state: SetStateFn,
    get_capabilities: GetCapabilitiesFn,
}

// SAFETY: the module handle and function pointers are process-wide XInput
// entry points; XInput itself is thread-safe.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

impl Drop for Api {
    fn drop(&mut self) {
        // SAFETY: module is owned by this Api and loaded exactly once.
        unsafe {
            FreeLibrary(self.module);
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn load_api() -> Result<Arc<Api>, PlatformError> {
    static API: OnceLock<Result<Arc<Api>, String>> = OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: plain LoadLibraryExW/GetProcAddress sequence; every resolved
        // pointer is transmuted to the exact XInput ABI signature and the
        // module stays alive inside Api (freed only in its Drop).
        unsafe {
            let mut module: HMODULE = std::ptr::null_mut();
            for name in ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"] {
                // SYSTEM32-only search (audit 2026-12-18, P2-6): a planted
                // xinput DLL in CWD/PATH must never load into the daemon.
                module = LoadLibraryExW(
                    wide(name).as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                );
                if !module.is_null() {
                    break;
                }
            }
            if module.is_null() {
                return Err("xinput1_4.dll не найдена (XInput API недоступен)".to_string());
            }
            let resolve = |name: &[u8]| -> Option<unsafe extern "system" fn() -> isize> {
                // SAFETY: module is live; name is NUL-terminated (the closure
                // inherits the enclosing unsafe context).
                GetProcAddress(module, name.as_ptr())
            };
            let named_state = resolve(b"XInputGetState\0");
            // XInputGetStateEx is exported by ordinal 100 only (undocumented
            // but stable since Vista): GetProcAddress treats a value with a
            // zero high word as MAKEINTRESOURCE ordinal. It reports GUIDE.
            let ex_state = GetProcAddress(module, 100 as *const u8);
            let get_state_proc = ex_state.or(named_state);
            let set_state_proc = resolve(b"XInputSetState\0");
            let caps_proc = resolve(b"XInputGetCapabilities\0");
            let (Some(get_state_proc), Some(set_state_proc), Some(caps_proc)) =
                (get_state_proc, set_state_proc, caps_proc)
            else {
                FreeLibrary(module);
                return Err(
                    "в xinput DLL нет нужных экспортов (GetState/SetState/GetCapabilities)"
                        .to_string(),
                );
            };
            Ok(Arc::new(Api {
                module,
                get_state: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetStateFn>(
                    get_state_proc,
                ),
                set_state: std::mem::transmute::<unsafe extern "system" fn() -> isize, SetStateFn>(
                    set_state_proc,
                ),
                get_capabilities: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    GetCapabilitiesFn,
                >(caps_proc),
            }))
        }
    })
    .clone()
    .map_err(|msg| PlatformError::Io(io::Error::new(io::ErrorKind::Unsupported, msg)))
}

fn not_connected(slot: u32) -> PlatformError {
    PlatformError::Io(io::Error::new(
        io::ErrorKind::NotConnected,
        format!("XInput-пад в слоте {slot} отключён"),
    ))
}

/// Whether the error means the pad was disconnected (session must end).
pub fn is_disconnected(e: &PlatformError) -> bool {
    matches!(e, PlatformError::Io(io) if io.kind() == io::ErrorKind::NotConnected)
}

/// First connected XInput gamepad slot, skipping `exclude` (the daemon's own
/// virtual ViGEm pad is an XInput device too — reading it would loop our own
/// output back into the engine). None when no XInput pad is present.
///
/// Limitation (audit 2026-12-18, P3-12): the scan cannot tell a physical pad
/// from a FOREIGN virtual one (Steam Input, DS4Windows, …) — with no Flydigi
/// pad present the session may open on someone else's virtual gamepad. Only
/// our own virtual pad is excludable (between sessions it does not exist).
/// Documented in docs/WINDOWS.md (W7a).
pub fn find_slot(exclude: Option<u32>) -> Option<u32> {
    let api = load_api().ok()?;
    for slot in 0..XUSER_MAX_COUNT {
        if Some(slot) == exclude {
            continue;
        }
        let mut caps: XInputCapabilities = unsafe { std::mem::zeroed() };
        // SAFETY: plain out-parameter struct per the XInput ABI.
        let rc = unsafe { (api.get_capabilities)(slot, XINPUT_FLAG_GAMEPAD, &mut caps) };
        if rc == ERROR_SUCCESS && caps.subtype == XINPUT_DEVSUBTYPE_GAMEPAD {
            return Some(slot);
        }
    }
    None
}

/// All connected XInput gamepad slots (Phase 2 multi-gamepad), excluding our
/// own virtual pad slot when given. Same physical-vs-foreign limitation as
/// find_slot. Order follows slot index 0..XUSER_MAX_COUNT.
pub fn list_connected_slots(exclude: Option<u32>) -> Vec<u32> {
    let Ok(api) = load_api() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for slot in 0..XUSER_MAX_COUNT {
        if Some(slot) == exclude {
            continue;
        }
        let mut caps: XInputCapabilities = unsafe { std::mem::zeroed() };
        // SAFETY: plain out-parameter struct per the XInput ABI.
        let rc = unsafe { (api.get_capabilities)(slot, XINPUT_FLAG_GAMEPAD, &mut caps) };
        if rc == ERROR_SUCCESS && caps.subtype == XINPUT_DEVSUBTYPE_GAMEPAD {
            out.push(slot);
        }
    }
    out
}

/// Raw report of a slot (None when nothing is connected there). Used by the
/// daemon's virtual-pad probe: find which slot mirrors a report we just sent.
pub fn peek_report(slot: u32) -> Option<XusbReport> {
    let api = load_api().ok()?;
    let mut st: XInputState = unsafe { std::mem::zeroed() };
    // SAFETY: plain out-parameter struct per the XInput ABI.
    let rc = unsafe { (api.get_state)(slot, &mut st) };
    if rc == ERROR_SUCCESS {
        Some(st.gamepad)
    } else {
        None
    }
}

/// One physical XInput pad in a fixed slot.
pub struct XInputPad {
    api: Arc<Api>,
    slot: u32,
    last_packet: u32,
    have_packet: bool,
}

impl XInputPad {
    /// Open a connected slot (from [`find_slot`]); errors if nothing is there.
    pub fn open(slot: u32) -> Result<Self, PlatformError> {
        let api = load_api()?;
        let mut st: XInputState = unsafe { std::mem::zeroed() };
        // SAFETY: plain out-parameter struct per the XInput ABI.
        let rc = unsafe { (api.get_state)(slot, &mut st) };
        match rc {
            ERROR_SUCCESS => Ok(Self {
                api,
                slot,
                last_packet: 0,
                have_packet: false,
            }),
            // 1167 for a disconnected pad; the Ex variant answers 160
            // (ERROR_BAD_ARGUMENTS) for an out-of-range slot — both mean
            // "no pad in this slot".
            ERROR_DEVICE_NOT_CONNECTED | ERROR_BAD_ARGUMENTS => Err(not_connected(slot)),
            other => Err(PlatformError::Other(format!(
                "XInputGetState(slot {slot}): код {other}"
            ))),
        }
    }

    pub fn slot(&self) -> u32 {
        self.slot
    }

    /// Latest state; `Ok(None)` = no new packet since the previous read
    /// (the controller is idle). `Err` with `ErrorKind::NotConnected` = the
    /// pad was unplugged / switched mode / powered off.
    ///
    /// Limitation (audit 2026-12-18, P3-12): the packet number does not
    /// change while the controller is idle, so a "hung but connected"
    /// device is indistinguishable from an idle one — there is no stall
    /// timeout here (unlike the HID sessions). Disconnect is detected only
    /// via the NotConnected error. Documented in docs/WINDOWS.md (W7a).
    pub fn read(&mut self) -> Result<Option<DeviceState>, PlatformError> {
        let mut st: XInputState = unsafe { std::mem::zeroed() };
        // SAFETY: plain out-parameter struct per the XInput ABI.
        let rc = unsafe { (self.api.get_state)(self.slot, &mut st) };
        match rc {
            ERROR_SUCCESS => {}
            ERROR_DEVICE_NOT_CONNECTED | ERROR_BAD_ARGUMENTS => {
                return Err(not_connected(self.slot))
            }
            other => {
                return Err(PlatformError::Other(format!(
                    "XInputGetState(slot {}): код {other}",
                    self.slot
                )))
            }
        }
        if self.have_packet && st.packet_number == self.last_packet {
            return Ok(None);
        }
        self.last_packet = st.packet_number;
        self.have_packet = true;
        Ok(Some(xusb_to_state(&st.gamepad)))
    }

    /// Rumble: two motor speeds, 0..=65535. XInput rumble persists until
    /// changed (no auto-stop like Flydigi V1 — no refresh needed).
    pub fn set_rumble(&mut self, left: u16, right: u16) -> Result<(), PlatformError> {
        let mut vib = XInputVibration {
            left_motor: left,
            right_motor: right,
        };
        // SAFETY: plain in-parameter struct per the XInput ABI.
        let rc = unsafe { (self.api.set_state)(self.slot, &mut vib) };
        match rc {
            ERROR_SUCCESS => Ok(()),
            ERROR_DEVICE_NOT_CONNECTED | ERROR_BAD_ARGUMENTS => Err(not_connected(self.slot)),
            other => Err(PlatformError::Other(format!(
                "XInputSetState(slot {}): код {other}",
                self.slot
            ))),
        }
    }
}

impl Drop for XInputPad {
    fn drop(&mut self) {
        // Best effort: silence the motors when the session ends.
        let _ = self.set_rumble(0, 0);
    }
}

/// XInput has two motors (grips) and no trigger motors: the trigger channels
/// fold into the main ones, like the Linux Switch session.
pub fn rumble_motors(cmd: RumbleCommand) -> (u16, u16) {
    (
        cmd.left.max(cmd.left_trigger),
        cmd.right.max(cmd.right_trigger),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layouts_match_the_xinput_abi() {
        // XINPUT_STATE: DWORD + XINPUT_GAMEPAD(12) = 16; VIBRATION: 2×u16 = 4;
        // CAPABILITIES: u8+u8+u16 + GAMEPAD(12) + VIBRATION(4) = 20.
        assert_eq!(std::mem::size_of::<XInputState>(), 16);
        assert_eq!(std::mem::size_of::<XInputVibration>(), 4);
        assert_eq!(std::mem::size_of::<XInputCapabilities>(), 20);
    }

    #[test]
    fn xinput_dll_loads_on_windows() {
        // xinput1_4.dll ships with Windows 8+; CI windows runners have it.
        assert!(load_api().is_ok());
    }

    #[test]
    fn find_slot_returns_a_valid_slot_or_none() {
        // Hardware-dependent: a pad (or another app's virtual pad) may be
        // present. Only the range is guaranteed.
        if let Some(slot) = find_slot(None) {
            assert!(slot < XUSER_MAX_COUNT);
        }
        assert_eq!(find_slot(Some(0)).filter(|s| *s == 0), None);
    }

    #[test]
    fn open_of_an_invalid_slot_is_not_connected() {
        // Slots >= XUSER_MAX_COUNT never exist, on any machine.
        let err = XInputPad::open(XUSER_MAX_COUNT + 1)
            .err()
            .expect("слот вне диапазона не открывается");
        assert!(
            is_disconnected(&err),
            "ожидали NotConnected, получили: {err:?}"
        );
        assert!(!is_disconnected(&PlatformError::Other("x".into())));
    }

    #[test]
    fn rumble_motors_fold_triggers_into_grips() {
        let cmd = RumbleCommand {
            left: 0x1000,
            right: 0x2000,
            left_trigger: 0x8000,
            right_trigger: 0x0800,
        };
        assert_eq!(rumble_motors(cmd), (0x8000, 0x2000));
        assert_eq!(rumble_motors(RumbleCommand::STOP), (0, 0));
    }
}
