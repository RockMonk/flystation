//! Windows PAL backend (port stages W0–W4).
//!
//! Implemented: virtual Xbox 360 pad via ViGEmBus (`vigem`), virtual
//! keyboard/mouse via SendInput (`sendinput`), physical-pad hiding via HidHide
//! (`hidhide`, W4). Still honest stubs returning `ErrorKind::Unsupported`: the
//! physical mouse (Raw Input) and WM_DEVICECHANGE hotplug (W5) — see docs/WINDOWS.md.
//!
//! Config-blob writes to Flydigi pads stay DISABLED on Windows until verified
//! on hardware (the daemon gates them in ipc.rs); this backend never writes
//! device configuration.

pub mod hidhide;
mod sendinput;
mod vigem;

use crate::{
    HotplugEvent, HotplugMonitor, OutputBackend, PhysicalMouse, PlatformError, VirtualKeyboard,
    VirtualMouse, VirtualPad,
};
use std::io;

fn unsupported(what: &str) -> PlatformError {
    PlatformError::Io(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{what} на Windows пока не реализовано (см. docs/WINDOWS.md)"),
    ))
}

pub struct WindowsOutput;

impl OutputBackend for WindowsOutput {
    fn create_pad(&self, model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError> {
        match model {
            vdev::PadModel::Xbox360 => Ok(Box::new(vigem::X360Pad::new()?)),
            // DS4 via ViGEm and Switch Pro need separate report layouts;
            // an unimplemented model is an error, never a silent Xbox360
            // substitution (audit P2, stage 3).
            other => Err(unsupported(&format!("виртуальный пад {other:?}"))),
        }
    }

    fn create_keyboard(&self) -> Result<Box<dyn VirtualKeyboard>, PlatformError> {
        Ok(Box::new(sendinput::SendInputKeyboard))
    }

    fn create_mouse(&self) -> Result<Box<dyn VirtualMouse>, PlatformError> {
        Ok(Box::new(sendinput::SendInputMouse))
    }

    fn create_physical_mouse(&self) -> Result<Box<dyn PhysicalMouse>, PlatformError> {
        Err(unsupported("физическая мышь (Raw Input)"))
    }
}

/// Hotplug via WM_DEVICECHANGE — W5; for now there are never any events,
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
    fn unimplemented_pad_models_are_unsupported_not_other() {
        let backend = WindowsOutput;
        for model in [
            vdev::PadModel::XboxOne,
            vdev::PadModel::DualShock4,
            vdev::PadModel::SwitchPro,
        ] {
            let err = backend
                .create_pad(model)
                .err()
                .expect("модель без бэкенда обязана ошибаться");
            match err {
                PlatformError::Io(e) => assert_eq!(e.kind(), io::ErrorKind::Unsupported),
                other => panic!("ожидали Io(Unsupported), получили {other:?}"),
            }
        }
    }

    #[test]
    fn physical_mouse_is_unsupported_until_raw_input() {
        let backend = WindowsOutput;
        assert!(matches!(
            backend.create_physical_mouse(),
            Err(PlatformError::Io(ref e)) if e.kind() == io::ErrorKind::Unsupported
        ));
    }

    #[test]
    fn keyboard_and_mouse_backends_create_without_hardware() {
        let backend = WindowsOutput;
        assert!(backend.create_keyboard().is_ok());
        assert!(backend.create_mouse().is_ok());
    }

    #[test]
    fn hotplug_stub_never_fires() {
        let mut hotplug = WindowsHotplug;
        assert_eq!(hotplug.next_event(), None);
    }
}
