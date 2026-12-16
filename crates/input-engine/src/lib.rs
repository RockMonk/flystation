//! Mapping engine — pure logic, no OS or I/O.
//!
//! Tested deterministically: time via [`clock::Clock`], input is mocked.

pub mod clock;
pub mod engine;
pub mod profile;
pub mod radial;

/// V1 gamepad models (Apex 4, Vader 3 Pro, Vader 4 Pro): a single type for
/// the daemon, UI, and profiles so DeviceType parsing is not duplicated.
pub use flydigi_proto::v1::V1Model;

// Implemented in Phases 3–4:
pub mod activators;
pub mod analog;
pub mod combos;
pub mod gyro;
pub mod layers;
pub mod rumble;
pub mod stick_mouse;
