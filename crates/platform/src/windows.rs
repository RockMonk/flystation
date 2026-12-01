//! Windows-бэкенд PAL: ViGEmBus/SendInput/HidHide/WM_DEVICECHANGE. Реализация — Фаза 9.

use crate::{OutputBackend, PlatformError, VirtualPad};

pub struct WindowsOutput;

impl OutputBackend for WindowsOutput {
    fn create_pad(&self, _model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError> {
        // TODO(Фаза 9): ViGEmBus (vigem-client).
        todo!("Windows virtual pad — Фаза 9")
    }
}
