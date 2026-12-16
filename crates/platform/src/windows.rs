//! Windows PAL backend: ViGEmBus/SendInput/HidHide/WM_DEVICECHANGE. Implementation is Phase 9.
//!
//! For now this is an honest stub (audit 2026-12-10, stage 6): the workspace
//! builds on Windows but cannot run standalone — every operation returns
//! `PlatformError::Io` with `ErrorKind::Unsupported` so the caller can tell
//! "not implemented" apart from real io errors (WouldBlock/ENODEV/EACCES).

use crate::{
    HotplugEvent, HotplugMonitor, OutputBackend, PhysicalMouse, PlatformError, VirtualKeyboard,
    VirtualMouse, VirtualPad,
};
use std::io;

fn unsupported(what: &str) -> PlatformError {
    PlatformError::Io(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{what} на Windows пока не реализовано (Фаза 9)"),
    ))
}

pub struct WindowsOutput;

impl OutputBackend for WindowsOutput {
    fn create_pad(&self, _model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError> {
        Err(unsupported("виртуальный пад"))
    }

    fn create_keyboard(&self) -> Result<Box<dyn VirtualKeyboard>, PlatformError> {
        Err(unsupported("виртуальная клавиатура"))
    }

    fn create_mouse(&self) -> Result<Box<dyn VirtualMouse>, PlatformError> {
        Err(unsupported("виртуальная мышь"))
    }

    fn create_physical_mouse(&self) -> Result<Box<dyn PhysicalMouse>, PlatformError> {
        Err(unsupported("физическая мышь"))
    }
}

/// Hotplug via WM_DEVICECHANGE — Phase 9; for now there are never any events,
/// the daemon relies on polling discovery (same as Linux without udev).
pub struct WindowsHotplug;

impl HotplugMonitor for WindowsHotplug {
    fn next_event(&mut self) -> Option<HotplugEvent> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_stub_is_unsupported_not_other() {
        let backend = WindowsOutput;
        let err = backend
            .create_pad(vdev::PadModel::Xbox360)
            .err()
            .expect("заглушка обязана ошибаться");
        match err {
            PlatformError::Io(e) => assert_eq!(e.kind(), io::ErrorKind::Unsupported),
            other => panic!("ожидали Io(Unsupported), получили {other:?}"),
        }
        assert!(matches!(
            backend.create_keyboard(),
            Err(PlatformError::Io(ref e)) if e.kind() == io::ErrorKind::Unsupported
        ));
        assert!(matches!(
            backend.create_mouse(),
            Err(PlatformError::Io(ref e)) if e.kind() == io::ErrorKind::Unsupported
        ));
        assert!(matches!(
            backend.create_physical_mouse(),
            Err(PlatformError::Io(ref e)) if e.kind() == io::ErrorKind::Unsupported
        ));
    }

    #[test]
    fn hotplug_stub_never_fires() {
        let mut hotplug = WindowsHotplug;
        assert_eq!(hotplug.next_event(), None);
    }
}
