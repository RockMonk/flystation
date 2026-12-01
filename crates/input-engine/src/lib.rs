//! Движок маппинга — чистая логика, без ОС и I/O.
//!
//! Тестируется детерминированно: время через [`clock::Clock`], вход — mock.

pub mod clock;
pub mod profile;

// Реализуются в Фазах 3–4:
pub mod activators;
pub mod analog;
pub mod combos;
pub mod gyro;
pub mod layers;
