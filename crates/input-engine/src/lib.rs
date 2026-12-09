//! Движок маппинга — чистая логика, без ОС и I/O.
//!
//! Тестируется детерминированно: время через [`clock::Clock`], вход — mock.

pub mod clock;
pub mod engine;
pub mod profile;
pub mod radial;

// Реализуются в Фазах 3–4:
pub mod activators;
pub mod analog;
pub mod combos;
pub mod gyro;
pub mod layers;
pub mod stick_mouse;
