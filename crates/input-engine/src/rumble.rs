//! Rumble Patterns: named sequences of "rumble (strength + duration) / pause"
//! steps, optionally looped. They are assigned ON TOP of any button mapping
//! (`Layer.rumble`) without replacing the action: e.g. trigger → LMB + a recoil
//! pattern. Execution goes through the existing
//! [`ComboPlayer`](crate::combos::ComboPlayer): the pattern is lowered to a
//! [`Combo`] with Rumble/Pause steps and `repeat` (0 — loop).
//!
//! The model stores per-motor strengths (like `ComboStep::Rumble`); the UI
//! "strength" slider writes `left = right`, the advanced mode edits all four
//! motors. Trigger motors are available only on the V4P (the daemon zeroes
//! LT/RT for other models).

use serde::{Deserialize, Serialize};

use crate::combos::{Combo, ComboStep};

/// Maximum number of steps in a single pattern.
pub const MAX_RUMBLE_PATTERN_STEPS: usize = 64;
/// Maximum number of patterns in a profile/library.
pub const MAX_RUMBLE_PATTERNS: usize = 64;
/// Rumble step duration, in ms (same as combos).
pub const MAX_RUMBLE_STEP_MS: u64 = 10_000;
/// Pause duration, in ms (same as combos).
pub const MAX_RUMBLE_PAUSE_MS: u64 = 60_000;

/// Pattern step: rumble and pause only (no buttons/keys/sticks).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RumbleStep {
    /// Rumble pulse: per-motor strengths 0..=255 + duration.
    Rumble {
        left: u8,
        right: u8,
        #[serde(default)]
        left_trigger: u8,
        #[serde(default)]
        right_trigger: u8,
        duration_ms: u64,
    },
    /// Silence between pulses.
    Pause { ms: u64 },
}

/// Named rumble pattern. `looped` — loop it (infinitely while the source is
/// active: the button is held in `while_held`, or until the next press
/// in `toggle`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RumblePattern {
    pub name: String,
    pub steps: Vec<RumbleStep>,
    #[serde(default)]
    pub looped: bool,
    /// Optional short human-readable description (user request 2026-12-19:
    /// the bundled library patterns explain what they feel like). Shown in
    /// the library panel; not used by the engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl RumblePattern {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("пустое имя паттерна вибрации".into());
        }
        if self.steps.is_empty() {
            return Err(format!("паттерн {} без шагов", self.name));
        }
        if self.steps.len() > MAX_RUMBLE_PATTERN_STEPS {
            return Err(format!(
                "паттерн {}: шагов не больше {MAX_RUMBLE_PATTERN_STEPS}",
                self.name
            ));
        }
        let mut has_rumble = false;
        for step in &self.steps {
            match step {
                RumbleStep::Rumble { duration_ms, .. } => {
                    has_rumble = true;
                    if *duration_ms == 0 || *duration_ms > MAX_RUMBLE_STEP_MS {
                        return Err(format!(
                            "паттерн {}: длительность вибрации 1..={MAX_RUMBLE_STEP_MS} мс",
                            self.name
                        ));
                    }
                }
                RumbleStep::Pause { ms } => {
                    if *ms > MAX_RUMBLE_PAUSE_MS {
                        return Err(format!(
                            "паттерн {}: пауза не больше {MAX_RUMBLE_PAUSE_MS} мс",
                            self.name
                        ));
                    }
                }
            }
        }
        if self.looped && !has_rumble {
            return Err(format!(
                "зацикленный паттерн {} должен содержать хотя бы один шаг вибрации",
                self.name
            ));
        }
        Ok(())
    }

    /// Lowering to a combo for execution by the existing `ComboPlayer`:
    /// Rumble/Pause → the corresponding combo steps, `repeat` = 0 (loop) or 1.
    pub fn to_combo(&self) -> Combo {
        let steps = self
            .steps
            .iter()
            .map(|s| match s {
                RumbleStep::Rumble {
                    left,
                    right,
                    left_trigger,
                    right_trigger,
                    duration_ms,
                } => ComboStep::Rumble {
                    left: *left,
                    right: *right,
                    left_trigger: *left_trigger,
                    right_trigger: *right_trigger,
                    duration_ms: *duration_ms,
                },
                RumbleStep::Pause { ms } => ComboStep::Pause { ms: *ms },
            })
            .collect();
        Combo {
            name: self.name.clone(),
            steps,
            repeat: if self.looped { 0 } else { 1 },
        }
    }
}

/// Mode for binding a pattern to a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RumbleMode {
    /// Play/loop while the button is held; stop on release.
    #[default]
    WhileHeld,
    /// Press — start, press again — stop (independent of holding).
    Toggle,
}

/// Binding of a pattern on top of a button mapping (in a layer, like activators).
/// The button may have no action in `map` — then the pattern is its only
/// effect; usually, though, rumble is added to an existing action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RumbleBinding {
    /// Pattern name from `Profile.rumble_patterns` (or the global library).
    pub pattern: String,
    #[serde(default)]
    pub mode: RumbleMode,
}

/// Global pattern library (daemon persistence, exchange with the UI).
/// TOML file `~/.config/flystation/rumble-patterns.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct RumblePatternLibrary {
    #[serde(default)]
    pub patterns: Vec<RumblePattern>,
    /// Names of bundled defaults already offered to this library (user
    /// request 2026-12-19). Seeding adds each bundled pattern once; a
    /// deleted or user-replaced default is never resurrected.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seeded: Vec<String>,
}

impl RumblePatternLibrary {
    /// The bundled default library shipped with the app (12 patterns:
    /// pistol, rifle, burst, shotgun, sniper, machinegun, explosion,
    /// heartbeat, engine, phone, notify, sword). Embedded at compile time
    /// from `assets/rumble-patterns.toml`; a test validates the file.
    pub fn bundled_defaults() -> Self {
        // Parsed once; the bundled file is validated by a test, so a
        // parse failure is a build-time bug, not a runtime panic.
        static BUNDLED: std::sync::OnceLock<RumblePatternLibrary> = std::sync::OnceLock::new();
        BUNDLED
            .get_or_init(|| {
                const TOML: &str = include_str!("../../../assets/rumble-patterns.toml");
                toml::from_str(TOML).unwrap_or_else(|e| {
                    // Never panic on a bad bundled asset: fall back to an
                    // empty library (a test validates the file, so this is
                    // only a last-resort guard).
                    tracing::error!(error = %e, "bundled rumble-patterns.toml failed to parse; using empty library");
                    RumblePatternLibrary::default()
                })
            })
            .clone()
    }

    /// Seed bundled defaults not present in this library yet. Each name is
    /// offered ONCE (recorded in `seeded`): user edits and deletions win.
    /// Existing user patterns with a bundled name are kept untouched.
    /// Respects MAX_RUMBLE_PATTERNS.
    pub fn merge_bundled_defaults(&mut self) {
        for p in Self::bundled_defaults().patterns {
            if self.seeded.iter().any(|n| n == &p.name) {
                continue;
            }
            self.seeded.push(p.name.clone());
            if self.patterns.iter().any(|e| e.name == p.name) {
                continue; // the user's own version wins
            }
            if self.patterns.len() >= MAX_RUMBLE_PATTERNS {
                continue;
            }
            self.patterns.push(p);
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.patterns.len() > MAX_RUMBLE_PATTERNS {
            return Err(format!("паттернов не больше {MAX_RUMBLE_PATTERNS}"));
        }
        let mut names = std::collections::HashSet::new();
        for p in &self.patterns {
            p.validate()?;
            if !names.insert(p.name.as_str()) {
                return Err(format!("паттерн повторяется: {}", p.name));
            }
        }
        Ok(())
    }

    /// Upsert by name: replaces an existing pattern or adds a new one.
    pub fn upsert(&mut self, pattern: RumblePattern) {
        if let Some(slot) = self.patterns.iter_mut().find(|p| p.name == pattern.name) {
            *slot = pattern;
        } else {
            self.patterns.push(pattern);
        }
    }

    /// Removes a pattern by name; returns true if it existed.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.patterns.len();
        self.patterns.retain(|p| p.name != name);
        self.patterns.len() != before
    }

    pub fn get(&self, name: &str) -> Option<&RumblePattern> {
        self.patterns.iter().find(|p| p.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recoil() -> RumblePattern {
        RumblePattern {
            name: "recoil".into(),
            steps: vec![
                RumbleStep::Rumble {
                    left: 220,
                    right: 220,
                    left_trigger: 0,
                    right_trigger: 0,
                    duration_ms: 60,
                },
                RumbleStep::Pause { ms: 40 },
            ],
            looped: true,
            description: None,
        }
    }

    #[test]
    fn serde_roundtrip_and_defaults() {
        let p = recoil();
        let toml = toml::to_string(&p).unwrap();
        let back: RumblePattern = toml::from_str(&toml).unwrap();
        assert_eq!(p, back);
        // looped and trigger motors are optional (backward compatibility).
        let minimal: RumblePattern = toml::from_str(
            "name = 'x'\n[[steps]]\ntype = 'rumble'\nleft = 100\nright = 100\nduration_ms = 50\n",
        )
        .unwrap();
        assert!(!minimal.looped);
        assert_eq!(
            minimal.steps[0],
            RumbleStep::Rumble {
                left: 100,
                right: 100,
                left_trigger: 0,
                right_trigger: 0,
                duration_ms: 50
            }
        );
        // mode default = while_held.
        let b: RumbleBinding = toml::from_str("pattern = 'recoil'").unwrap();
        assert_eq!(b.mode, RumbleMode::WhileHeld);
    }

    #[test]
    fn validate_limits_and_looped() {
        assert!(recoil().validate().is_ok());
        let mut empty = recoil();
        empty.steps.clear();
        assert!(empty.validate().is_err());
        let mut no_rumble = RumblePattern {
            name: "p".into(),
            steps: vec![RumbleStep::Pause { ms: 10 }],
            looped: true,
            description: None,
        };
        assert!(no_rumble.validate().is_err(), "looped без rumble");
        no_rumble.looped = false;
        assert!(no_rumble.validate().is_ok(), "не-looped пауза допустима");
        let mut long = recoil();
        long.steps[0] = RumbleStep::Rumble {
            left: 1,
            right: 1,
            left_trigger: 0,
            right_trigger: 0,
            duration_ms: MAX_RUMBLE_STEP_MS + 1,
        };
        assert!(long.validate().is_err());
        let mut zero = recoil();
        zero.steps[0] = RumbleStep::Rumble {
            left: 1,
            right: 1,
            left_trigger: 0,
            right_trigger: 0,
            duration_ms: 0,
        };
        assert!(zero.validate().is_err(), "нулевая длительность импульса");
    }

    #[test]
    fn to_combo_lowers_steps_and_repeat() {
        let combo = recoil().to_combo();
        assert_eq!(combo.repeat, 0, "looped → бесконечный цикл");
        assert_eq!(combo.steps.len(), 2);
        assert!(matches!(
            combo.steps[0],
            ComboStep::Rumble {
                left: 220,
                duration_ms: 60,
                ..
            }
        ));
        assert!(matches!(combo.steps[1], ComboStep::Pause { ms: 40 }));
        let mut once = recoil();
        once.looped = false;
        assert_eq!(once.to_combo().repeat, 1);
    }

    #[test]
    fn library_upsert_remove_get_validate() {
        let mut lib = RumblePatternLibrary::default();
        assert!(lib.validate().is_ok());
        lib.upsert(recoil());
        assert_eq!(lib.patterns.len(), 1);
        assert!(lib.get("recoil").is_some());
        // upsert by name replaces, does not duplicate.
        let mut edited = recoil();
        edited.looped = false;
        lib.upsert(edited);
        assert_eq!(lib.patterns.len(), 1);
        assert!(!lib.get("recoil").unwrap().looped);
        assert!(lib.remove("recoil"));
        assert!(!lib.remove("recoil"));
        assert!(lib.get("recoil").is_none());
        // duplicate names are forbidden.
        lib.upsert(recoil());
        lib.patterns.push(recoil());
        assert!(lib.validate().is_err());
    }

    #[test]
    fn library_serde_roundtrip() {
        let mut lib = RumblePatternLibrary::default();
        lib.upsert(recoil());
        let toml = toml::to_string(&lib).unwrap();
        let back: RumblePatternLibrary = toml::from_str(&toml).unwrap();
        assert_eq!(lib, back);
        let empty: RumblePatternLibrary = toml::from_str("").unwrap();
        assert!(empty.patterns.is_empty());
    }

    #[test]
    fn bundled_defaults_are_valid_and_complete() {
        let lib = RumblePatternLibrary::bundled_defaults();
        lib.validate().unwrap();
        assert_eq!(lib.patterns.len(), 12);
        for name in [
            "pistol",
            "rifle",
            "burst",
            "shotgun",
            "sniper",
            "machinegun",
            "explosion",
            "heartbeat",
            "engine",
            "phone",
            "notify",
            "sword",
        ] {
            let p = lib
                .get(name)
                .unwrap_or_else(|| panic!("нет паттерна {name}"));
            // Every bundled pattern carries a short description.
            assert!(
                p.description
                    .as_deref()
                    .is_some_and(|d| !d.trim().is_empty()),
                "{name}"
            );
        }
        // No collisions with profile-embedded names or UI auto-naming.
        for taken in ["shot", "recoil", "preview", "pattern1"] {
            assert!(lib.get(taken).is_none(), "{taken}");
        }
        assert!(lib.get("rifle").unwrap().looped);
        assert!(!lib.get("pistol").unwrap().looped);
    }

    #[test]
    fn merge_bundled_defaults_once_and_user_wins() {
        let mut lib = RumblePatternLibrary::default();
        lib.merge_bundled_defaults();
        assert_eq!(lib.patterns.len(), 12);
        assert_eq!(lib.seeded.len(), 12);
        // Idempotent.
        lib.merge_bundled_defaults();
        assert_eq!(lib.patterns.len(), 12);
        // A deleted default does not come back.
        assert!(lib.remove("pistol"));
        lib.merge_bundled_defaults();
        assert!(lib.get("pistol").is_none());
        assert_eq!(lib.patterns.len(), 11);
        // A user pattern with a bundled name is kept untouched.
        let mut own = recoil();
        own.name = "rifle".into();
        own.description = Some("свой".into());
        lib.upsert(own);
        lib.merge_bundled_defaults();
        assert_eq!(
            lib.get("rifle").unwrap().description.as_deref(),
            Some("свой")
        );
        assert_eq!(lib.patterns.len(), 11);
        // The 64-pattern cap is respected; names are still marked offered.
        let mut full = RumblePatternLibrary::default();
        for i in 0..MAX_RUMBLE_PATTERNS {
            let mut p = recoil();
            p.name = format!("user{i}");
            full.upsert(p);
        }
        full.merge_bundled_defaults();
        assert_eq!(full.patterns.len(), MAX_RUMBLE_PATTERNS);
        assert!(full.validate().is_ok());
        assert_eq!(full.seeded.len(), 12);
    }

    #[test]
    fn description_and_seeded_serde() {
        let mut lib = RumblePatternLibrary::default();
        lib.merge_bundled_defaults();
        let text = toml::to_string(&lib).unwrap();
        assert!(text.contains("seeded"));
        assert!(text.contains("description"));
        let back: RumblePatternLibrary = toml::from_str(&text).unwrap();
        assert_eq!(lib, back);
        // Old files without seeded/description parse with defaults.
        let old: RumblePatternLibrary = toml::from_str(
            "[[patterns]]\nname = \"x\"\nlooped = false\n[[patterns.steps]]\ntype = \"pause\"\nms = 5\n",
        )
        .unwrap();
        assert!(old.seeded.is_empty());
        assert!(old.patterns[0].description.is_none());
        // A None description is not serialized.
        assert!(!toml::to_string(&recoil()).unwrap().contains("description"));
    }
}
