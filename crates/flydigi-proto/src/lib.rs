//! Flydigi protocol layer (cross-platform).
//!
//! No OS-specific dependencies: HID access via `hidapi` (Linux/macOS/Windows).
//! Each supported protocol is a separate module ([`v1`], [`switch`], [`xinput`]);
//! a new pad is added as a protocol module plus a daemon session, with no shared registry.

pub mod config;
pub mod discovery;
pub mod error;
pub mod sleep;
pub mod sony;
pub mod state;
pub mod switch;
pub mod v1;
pub mod xinput;

pub use error::Error;
pub use state::{remap_stick, Buttons, DeviceState, Hat};
