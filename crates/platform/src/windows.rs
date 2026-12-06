//! Windows-бэкенд PAL: ViGEmBus/SendInput/HidHide/WM_DEVICECHANGE. Реализация — Фаза 9.

use crate::{OutputBackend, PlatformError, VirtualPad};

pub struct WindowsOutput;

impl OutputBackend for WindowsOutput {
    fn create_pad(&self, _model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError> {
        Err(PlatformError::Other(
            "виртуальный пад Windows пока не реализован (Фаза 9)".into(),
        ))
    }
}
