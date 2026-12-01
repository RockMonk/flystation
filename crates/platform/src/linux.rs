//! Linux-бэкенд PAL: evdev/uinput/uhid/udev. Реализация — Фазы 2–4.

use crate::{OutputBackend, PlatformError, VirtualPad};

pub struct LinuxOutput;

impl OutputBackend for LinuxOutput {
    fn create_pad(&self, _model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError> {
        // TODO(Фаза 2): uinput (evdev crate) / uhid (DS4/Switch).
        todo!("Linux virtual pad — Фаза 2")
    }
}
