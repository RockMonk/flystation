//! HidHide integration (Windows port, W4): hide the physical Flydigi pad from
//! games in virtual output modes so there is no double input.
//!
//! Talks to the HidHide control device (`\\.\HidHide`) via DeviceIoControl.
//! The ABI is the MIT-licensed nefarius/HidHide contract
//! (Shared/HidHideIoctlContract.h): custom device type 32769, functions
//! 2048..2057, METHOD_BUFFERED, FILE_READ_DATA. Whitelist entries are full NT
//! image names (`\Device\HarddiskVolumeX\...\app.exe`); blacklist entries are
//! device instance paths (`HID\VID_...&PID_...&MI_..\...`).
//!
//! Without the HidHide driver `open()` returns an honest `Unsupported` error
//! and the daemon keeps working (same graceful fallback as Linux hid_visibility).

use crate::PlatformError;
use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, QueryDosDeviceW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::{DeviceIoControl, OVERLAPPED};

/// User-mode name of the HidHide control device (DOS name `\DosDevices\HidHide`).
const CONTROL_DEVICE: &str = r"\\.\HidHide";

/// CTL_CODE(32769, function, METHOD_BUFFERED=0, FILE_READ_DATA=1).
const fn ctl_code(function: u32) -> u32 {
    (32769 << 16) | (1 << 14) | (function << 2)
}

const IOCTL_GET_WHITELIST: u32 = ctl_code(2048);
const IOCTL_SET_WHITELIST: u32 = ctl_code(2049);
const IOCTL_GET_BLACKLIST: u32 = ctl_code(2050);
const IOCTL_SET_BLACKLIST: u32 = ctl_code(2051);
const IOCTL_GET_ACTIVE: u32 = ctl_code(2052);
const IOCTL_SET_ACTIVE: u32 = ctl_code(2053);
const IOCTL_GET_WLINVERSE: u32 = ctl_code(2054);
const IOCTL_SET_WLINVERSE: u32 = ctl_code(2055);
const IOCTL_ADD_SESSION_BLACKLIST: u32 = ctl_code(2056);
const IOCTL_CLR_SESSION_BLACKLIST: u32 = ctl_code(2057);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Encode a REG_MULTI_SZ: each string NUL-terminated, plus a final NUL.
pub fn encode_multi_string(items: &[String]) -> Vec<u16> {
    let mut out = Vec::new();
    for s in items {
        out.extend(s.encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

/// Decode a REG_MULTI_SZ buffer into its non-empty strings.
pub fn decode_multi_string(buf: &[u16]) -> Vec<String> {
    let mut res = Vec::new();
    let mut start = 0;
    for (i, &c) in buf.iter().enumerate() {
        if c == 0 {
            if i > start {
                res.push(String::from_utf16_lossy(&buf[start..i]));
            }
            start = i + 1;
        }
    }
    res
}

/// Convert a hidapi device path (`\\?\HID#VID_..#instance#{guid}`) to the
/// device instance path HidHide expects (`HID\VID_..\instance`).
pub fn instance_path_from_hid_path(path: &str) -> Option<String> {
    let p = path.strip_prefix(r"\\?\")?;
    let no_guid = match p.rfind("#{") {
        Some(i) => &p[..i],
        None => p,
    };
    if no_guid.is_empty() {
        return None;
    }
    Some(no_guid.replace('#', "\\"))
}

/// Join an NT volume device name and the path tail into a full image name.
fn join_image_name(dos_device: &str, tail: &str) -> String {
    format!("{dos_device}{tail}")
}

/// Full NT image name of an executable on a drive-letter volume, e.g.
/// `E:\dir\app.exe` -> `\Device\HarddiskVolume5\dir\app.exe`. Returns None for
/// non-drive paths (UNC) or when QueryDosDeviceW fails.
pub fn full_image_name_from_path(exe: &Path) -> Option<String> {
    let s = exe.to_str()?;
    let drive = s.get(0..2)?;
    if !drive.ends_with(':') {
        return None;
    }
    let tail = &s[2..];
    let dos = query_dos_device(drive)?;
    Some(join_image_name(&dos, tail))
}

/// First target of QueryDosDeviceW for a drive letter (e.g. "E:").
fn query_dos_device(drive: &str) -> Option<String> {
    let name = wide(drive);
    let mut buf = vec![0u16; 1024];
    // SAFETY: standard QueryDosDeviceW call with a sized wide buffer.
    let n = unsafe { QueryDosDeviceW(name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 {
        return None;
    }
    decode_multi_string(&buf[..n as usize]).into_iter().next()
}

/// An open handle to the HidHide control device.
pub struct HidHide {
    handle: HANDLE,
}

impl HidHide {
    /// Open the control device. `Unsupported` when the driver is not installed.
    pub fn open() -> Result<Self, PlatformError> {
        let name = wide(CONTROL_DEVICE);
        // SAFETY: CreateFileW with a NUL-terminated name; the handle is closed
        // in Drop. The IOCTLs use FILE_READ_DATA access, so GENERIC_READ suffices
        // even for the SET requests (matches HidHideCLI).
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(2) {
                return Err(PlatformError::Io(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "HidHide не установлен (control-устройство \\\\.\\HidHide не найдено)",
                )));
            }
            return Err(PlatformError::Io(e));
        }
        Ok(Self { handle })
    }

    // SAFETY: all ioctl helpers pass valid buffers sized in bytes; the handle
    // is valid for the lifetime of self and never used after Drop.
    fn ioctl(
        &self,
        code: u32,
        in_buf: *const u8,
        in_len: u32,
        out_buf: *mut u8,
        out_len: u32,
    ) -> io::Result<u32> {
        let mut returned = 0u32;
        // SAFETY: DeviceIoControl with the validated handle and buffers above.
        let ok = unsafe {
            DeviceIoControl(
                self.handle,
                code,
                in_buf as *const core::ffi::c_void,
                in_len,
                out_buf as *mut core::ffi::c_void,
                out_len,
                &mut returned,
                std::ptr::null_mut::<OVERLAPPED>(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(returned)
    }

    fn get_multi(&self, code: u32) -> io::Result<Vec<String>> {
        // Two-call pattern: first query the needed byte count with a null
        // output buffer, then fill a correctly sized wide buffer.
        let needed = self.ioctl(code, std::ptr::null(), 0, std::ptr::null_mut(), 0)?;
        let mut buf = vec![0u16; (needed as usize) / 2];
        self.ioctl(
            code,
            std::ptr::null(),
            0,
            buf.as_mut_ptr() as *mut u8,
            needed,
        )?;
        Ok(decode_multi_string(&buf))
    }

    fn set_multi(&self, code: u32, items: &[String]) -> io::Result<()> {
        let buf = encode_multi_string(items);
        self.ioctl(
            code,
            buf.as_ptr() as *const u8,
            (buf.len() * 2) as u32,
            std::ptr::null_mut(),
            0,
        )?;
        Ok(())
    }

    fn get_bool(&self, code: u32) -> io::Result<bool> {
        let mut buf = [0u8; 1];
        self.ioctl(code, std::ptr::null(), 0, buf.as_mut_ptr(), 1)?;
        Ok(buf[0] != 0)
    }

    fn set_bool(&self, code: u32, value: bool) -> io::Result<()> {
        let buf = [if value { 1u8 } else { 0u8 }];
        self.ioctl(code, buf.as_ptr(), 1, std::ptr::null_mut(), 0)?;
        Ok(())
    }

    pub fn get_whitelist(&self) -> io::Result<Vec<String>> {
        self.get_multi(IOCTL_GET_WHITELIST)
    }
    pub fn set_whitelist(&self, items: &[String]) -> io::Result<()> {
        self.set_multi(IOCTL_SET_WHITELIST, items)
    }
    pub fn get_blacklist(&self) -> io::Result<Vec<String>> {
        self.get_multi(IOCTL_GET_BLACKLIST)
    }
    pub fn set_blacklist(&self, items: &[String]) -> io::Result<()> {
        self.set_multi(IOCTL_SET_BLACKLIST, items)
    }
    pub fn get_active(&self) -> io::Result<bool> {
        self.get_bool(IOCTL_GET_ACTIVE)
    }
    pub fn set_active(&self, value: bool) -> io::Result<()> {
        self.set_bool(IOCTL_SET_ACTIVE, value)
    }
    pub fn get_inverse(&self) -> io::Result<bool> {
        self.get_bool(IOCTL_GET_WLINVERSE)
    }
    pub fn set_inverse(&self, value: bool) -> io::Result<()> {
        self.set_bool(IOCTL_SET_WLINVERSE, value)
    }

    /// Process-lifetime blacklist: entries are removed automatically when the
    /// calling process exits (clean or crash) — the pad never stays hidden.
    pub fn add_session_blacklist(&self, instance_paths: &[String]) -> io::Result<()> {
        self.set_multi(IOCTL_ADD_SESSION_BLACKLIST, instance_paths)
    }
    pub fn clear_session_blacklist(&self) -> io::Result<()> {
        self.ioctl(
            IOCTL_CLR_SESSION_BLACKLIST,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
        )?;
        Ok(())
    }
}

impl Drop for HidHide {
    fn drop(&mut self) {
        // SAFETY: handle opened in open(), closed exactly once here.
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_codes_match_the_hidhide_contract() {
        // CTL_CODE(32769, fn, METHOD_BUFFERED, FILE_READ_DATA)
        assert_eq!(IOCTL_GET_WHITELIST, (32769 << 16) | (1 << 14) | (2048 << 2));
        assert_eq!(IOCTL_SET_WHITELIST, (32769 << 16) | (1 << 14) | (2049 << 2));
        assert_eq!(
            IOCTL_ADD_SESSION_BLACKLIST,
            (32769 << 16) | (1 << 14) | (2056 << 2)
        );
        assert_eq!(
            IOCTL_CLR_SESSION_BLACKLIST,
            (32769 << 16) | (1 << 14) | (2057 << 2)
        );
    }

    #[test]
    fn multi_string_roundtrip() {
        let items = vec![
            r"\Device\HarddiskVolume3\app.exe".to_string(),
            r"HID\VID_04B4&PID_2412&MI_02\8&abc&0&0000".to_string(),
        ];
        let enc = encode_multi_string(&items);
        // Each string NUL-terminated plus a final NUL.
        assert_eq!(enc.last(), Some(&0));
        assert_eq!(decode_multi_string(&enc), items);
        assert!(decode_multi_string(&encode_multi_string(&[])).is_empty());
    }

    #[test]
    fn instance_path_from_hidapi_path() {
        let p = r"\\?\HID#VID_04B4&PID_2412&MI_02#8&9a98a26&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(
            instance_path_from_hid_path(p).as_deref(),
            Some(r"HID\VID_04B4&PID_2412&MI_02\8&9a98a26&0&0000")
        );
        assert_eq!(instance_path_from_hid_path("not-a-path"), None);
    }

    #[test]
    fn full_image_name_joins_volume_and_tail() {
        assert_eq!(
            join_image_name(r"\Device\HarddiskVolume5", r"\dir\app.exe"),
            r"\Device\HarddiskVolume5\dir\app.exe"
        );
    }

    #[test]
    fn open_without_driver_is_unsupported_not_a_panic() {
        // On a machine without HidHide this must be Unsupported; with the
        // driver installed it opens fine. Either way, never a panic.
        match HidHide::open() {
            Ok(h) => {
                let _ = h.get_active();
            }
            Err(PlatformError::Io(e)) => {
                assert!(
                    e.kind() == io::ErrorKind::Unsupported || e.raw_os_error().is_some(),
                    "ожидали Unsupported или системную ошибку, получили {e:?}"
                );
            }
            Err(other) => panic!("неожиданная ошибка: {other:?}"),
        }
    }
}
