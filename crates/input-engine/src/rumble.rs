//! Паттерны вибрации (Rumble Patterns): именованные последовательности
//! шагов «вибрация (сила + длительность) / пауза», optionally зацикленные.
//! Назначаются ПОВЕРХ любого маппинга кнопки (`Layer.rumble`), не заменяя
//! действие: например, триггер → ЛКМ + паттерн отдачи. Исполнение — через
//! существующий [`ComboPlayer`](crate::combos::ComboPlayer): паттерн
//! понижается до [`Combo`] с шагами Rumble/Pause и `repeat` (0 — цикл).
//!
//! Модель хранит per-motor силы (как `ComboStep::Rumble`); UI-ползунок
//! «сила» пишет `left = right`, расширенный режим редактирует все четыре
//! мотора. Моторы триггеров доступны только у V4P (демон зануляет LT/RT
//! для остальных моделей).

use serde::{Deserialize, Serialize};

use crate::combos::{Combo, ComboStep};

/// Максимум шагов в одном паттерне.
pub const MAX_RUMBLE_PATTERN_STEPS: usize = 64;
/// Максимум паттернов в профиле/библиотеке.
pub const MAX_RUMBLE_PATTERNS: usize = 64;
/// Длительность шага вибрации, мс (как у комбо).
pub const MAX_RUMBLE_STEP_MS: u64 = 10_000;
/// Длительность паузы, мс (как у комбо).
pub const MAX_RUMBLE_PAUSE_MS: u64 = 60_000;

/// Шаг паттерна: только вибрация и пауза (без кнопок/клавиш/стиков).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RumbleStep {
    /// Импульс вибрации: per-motor силы 0..=255 + длительность.
    Rumble {
        left: u8,
        right: u8,
        #[serde(default)]
        left_trigger: u8,
        #[serde(default)]
        right_trigger: u8,
        duration_ms: u64,
    },
    /// Тишина между импульсами.
    Pause { ms: u64 },
}

/// Именованный паттерн вибрации. `looped` — зациклить (бесконечно, пока
/// активен источник: кнопка зажата в `while_held` или до повторного нажатия
/// в `toggle`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RumblePattern {
    pub name: String,
    pub steps: Vec<RumbleStep>,
    #[serde(default)]
    pub looped: bool,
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

    /// Понижение до комбо для исполнения существующим `ComboPlayer`:
    /// Rumble/Pause → одноимённые шаги комбо, `repeat` = 0 (цикл) или 1.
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

/// Режим привязки паттерна к кнопке.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RumbleMode {
    /// Играть/циклить пока кнопка зажата; стоп по отпусканию.
    #[default]
    WhileHeld,
    /// Нажал — старт, нажал ещё раз — стоп (не зависит от удержания).
    Toggle,
}

/// Привязка паттерна поверх маппинга кнопки (в слое, как активаторы).
/// Кнопка может не иметь действия в `map` — тогда паттерн единственный
/// её эффект; обычно же вибрация добавляется к существующему действию.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RumbleBinding {
    /// Имя паттерна из `Profile.rumble_patterns` (или глобальной библиотеки).
    pub pattern: String,
    #[serde(default)]
    pub mode: RumbleMode,
}

/// Глобальная библиотека паттернов (персистентность демона, обмен с UI).
/// TOML-файл `~/.config/flystation/rumble-patterns.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct RumblePatternLibrary {
    #[serde(default)]
    pub patterns: Vec<RumblePattern>,
}

impl RumblePatternLibrary {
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

    /// Upsert по имени: заменяет существующий или добавляет новый.
    pub fn upsert(&mut self, pattern: RumblePattern) {
        if let Some(slot) = self.patterns.iter_mut().find(|p| p.name == pattern.name) {
            *slot = pattern;
        } else {
            self.patterns.push(pattern);
        }
    }

    /// Удаляет паттерн по имени; возвращает true, если он был.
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
        }
    }

    #[test]
    fn serde_roundtrip_and_defaults() {
        let p = recoil();
        let toml = toml::to_string(&p).unwrap();
        let back: RumblePattern = toml::from_str(&toml).unwrap();
        assert_eq!(p, back);
        // looped и trigger-моторы optional (обратная совместимость).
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
        // upsert по имени заменяет, не дублирует.
        let mut edited = recoil();
        edited.looped = false;
        lib.upsert(edited);
        assert_eq!(lib.patterns.len(), 1);
        assert!(!lib.get("recoil").unwrap().looped);
        assert!(lib.remove("recoil"));
        assert!(!lib.remove("recoil"));
        assert!(lib.get("recoil").is_none());
        // дубли имён запрещены.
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
}
