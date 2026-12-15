//! Движок маппинга — чистая логика, без ОС и I/O.
//!
//! Тестируется детерминированно: время через [`clock::Clock`], вход — mock.

pub mod clock;
pub mod engine;
pub mod profile;
pub mod radial;

/// Модели V1-геймпадов (Apex 4, Vader 3 Pro, Vader 4 Pro): единый тип для
/// демона, UI и профилей, чтобы не дублировать разбор DeviceType.
pub use flydigi_proto::v1::V1Model;

// Реализуются в Фазах 3–4:
pub mod activators;
pub mod analog;
pub mod combos;
pub mod gyro;
pub mod layers;
pub mod rumble;
pub mod stick_mouse;
