//! Radial menu (phase 4b): pure logic for selecting a sector by stick angle.
//! Sector 0 is up, then clockwise. Selection lasts while the source
//! button is held; the sector's action fires when it is released.
//!
//! Sector selection is computed from the RAW right stick: the profile's
//! deadzone, inversion, and curves are not applied to it (audit 2026-12-13,
//! P3-3 — a deliberate decision: the menu must open predictably regardless
//! of aiming settings). The only threshold is RADIAL_DEADZONE.

/// Stick deadzone for sector selection (based on deflection magnitude).
/// Applied to the raw stick, independent of the profile deadzone.
pub const RADIAL_DEADZONE: f32 = 0.5;
/// Duration of the selected sector's action pulse, in ms.
pub const RADIAL_PULSE_MS: u64 = 80;

/// Snapshot of the open menu for the overlay (engine → daemon → UI):
/// menu name, sector labels, and the selected sector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadialSnapshot {
    pub name: String,
    pub labels: Vec<String>,
    pub selected: Option<usize>,
}

/// Sector index for a stick deflection (x, y normalized to -1..=1,
/// positive y is down, as in evdev). None — the stick is in the deadzone
/// or there are no sectors.
pub fn sector_from_stick(x: f32, y: f32, sectors: usize) -> Option<usize> {
    if sectors == 0 {
        return None;
    }
    let mag = (x * x + y * y).sqrt();
    if !(RADIAL_DEADZONE..).contains(&mag) {
        return None;
    }
    // Angle from the "up" direction, clockwise.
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
