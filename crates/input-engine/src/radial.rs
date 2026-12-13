//! Radial menu (фаза 4b): чистая логика выбора сектора по углу стика.
//! Сектор 0 — вверх, далее по часовой стрелке. Выбор — пока кнопка-
//! источник зажата; действие сектора срабатывает при её отпускании.
//!
//! Выбор сектора считается по СЫРОМУ правому стику: deadzone, инверсия
//! и кривые профиля к нему не применяются (аудит 2026-12-13, P3-3 —
//! осознанное решение: меню должно открываться предсказуемо независимо
//! от настроек прицеливания). Единственный порог — RADIAL_DEADZONE.

/// Мёртвая зона стика для выбора сектора (по модулю отклонения).
/// Применяется к сырому стику, независимо от deadzone профиля.
pub const RADIAL_DEADZONE: f32 = 0.5;
/// Длительность импульса действия выбранного сектора, мс.
pub const RADIAL_PULSE_MS: u64 = 80;

/// Снимок открытого меню для оверлея (движок → демон → UI):
/// имя меню, подписи секторов и выбранный сектор.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadialSnapshot {
    pub name: String,
    pub labels: Vec<String>,
    pub selected: Option<usize>,
}

/// Индекс сектора для отклонения стика (x, y нормированы к -1..=1,
/// y вниз положителен, как в evdev). None — стик в мёртвой зоне
/// или секторов нет.
pub fn sector_from_stick(x: f32, y: f32, sectors: usize) -> Option<usize> {
    if sectors == 0 {
        return None;
    }
    let mag = (x * x + y * y).sqrt();
    if !(RADIAL_DEADZONE..).contains(&mag) {
        return None;
    }
    // Угол от направления «вверх», по часовой стрелке.
    let mut angle = x.atan2(-y);
    if angle < 0.0 {
        angle += std::f32::consts::TAU;
    }
    let width = std::f32::consts::TAU / sectors as f32;
    Some(((angle + width / 2.0) / width) as usize % sectors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_sectors_cardinal_and_diagonal() {
        assert_eq!(sector_from_stick(0.0, -1.0, 8), Some(0));
        assert_eq!(sector_from_stick(1.0, -1.0, 8), Some(1));
        assert_eq!(sector_from_stick(1.0, 0.0, 8), Some(2));
        assert_eq!(sector_from_stick(1.0, 1.0, 8), Some(3));
        assert_eq!(sector_from_stick(0.0, 1.0, 8), Some(4));
        assert_eq!(sector_from_stick(-1.0, 1.0, 8), Some(5));
        assert_eq!(sector_from_stick(-1.0, 0.0, 8), Some(6));
        assert_eq!(sector_from_stick(-1.0, -1.0, 8), Some(7));
    }

    #[test]
    fn deadzone_and_sector_counts() {
        assert_eq!(sector_from_stick(0.0, 0.0, 8), None);
        assert_eq!(sector_from_stick(0.2, -0.2, 8), None);
        assert_eq!(sector_from_stick(1.0, 0.0, 0), None);
        assert_eq!(sector_from_stick(1.0, 0.0, 4), Some(1));
        assert_eq!(sector_from_stick(0.0, 1.0, 4), Some(2));
        assert_eq!(sector_from_stick(0.0, -1.0, 2), Some(0));
        assert_eq!(sector_from_stick(0.0, 1.0, 2), Some(1));
    }
}
