//! Shift layers, shortcuts (2–4 buttons), config slots. Implementation — Phase 4.
//!
//! Pure logic without I/O. On every frame the engine determines the active layer,
//! checks shortcuts on the rising edge of a simultaneous press, and switches slots
//! via hotkeys. The base layer cannot be turned off; a Shift layer is active
//! only while the corresponding button is held.

use crate::engine::parse_button;
use flydigi_proto::Buttons;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

pub const MAX_LAYERS: usize = 10;
pub const MAX_SLOTS: usize = 4;
pub const MIN_SHORTCUT_BUTTONS: usize = 2;
pub const MAX_SHORTCUT_BUTTONS: usize = 4;

/// Layer stack: the base layer plus at most one active Shift layer.
/// If the profile contains several Shift buttons, the last one activated
/// takes priority; releasing an inactive Shift layer changes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerStack {
    base: Arc<str>,
    shifted: Option<Arc<str>>,
}

impl LayerStack {
    pub fn new(base: impl Into<Arc<str>>) -> Self {
        Self {
            base: base.into(),
            shifted: None,
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn current(&self) -> &str {
        self.shifted.as_deref().unwrap_or(&self.base)
    }

    pub fn shifted(&self) -> Option<&str> {
        self.shifted.as_deref()
    }

    pub fn activate_shift(&mut self, layer: Arc<str>) {
        if layer.as_ref() != self.base.as_ref() {
            self.shifted = Some(layer);
        }
    }

    pub fn release_shift(&mut self, layer: &str) {
        if self.shifted.as_deref() == Some(layer) {
            self.shifted = None;
        }
    }

    pub fn clear(&mut self) {
        self.shifted = None;
    }
}

fn validate_button_chord(buttons: &[String]) -> Result<Buttons, String> {
    if !(MIN_SHORTCUT_BUTTONS..=MAX_SHORTCUT_BUTTONS).contains(&buttons.len()) {
        return Err(format!(
            "шорткат должен содержать {MIN_SHORTCUT_BUTTONS}..={MAX_SHORTCUT_BUTTONS} кнопки"
        ));
    }
    let mut seen = HashSet::new();
    let mut mask = Buttons::empty();
    for name in buttons {
        if !seen.insert(name.as_str()) {
            return Err(format!("кнопка повторяется в шорткате: {name}"));
        }
        let flag =
            parse_button(name).ok_or_else(|| format!("неизвестная кнопка в шорткате: {name}"))?;
        mask.insert(flag);
    }
    Ok(mask)
}

/// Shortcut: pressing 2–4 buttons simultaneously invokes a named action.
/// In the engine the action can be, for example, switching the profile slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shortcut {
    pub buttons: Vec<String>,
    pub action: String,
}

impl Shortcut {
    pub fn validate(&self) -> Result<(), String> {
        validate_button_chord(&self.buttons)?;
        if self.action.trim().is_empty() {
            return Err("пустое действие шортката".into());
        }
        // Audit 2026-12-10: `slot:N` outside 1..=4 used to pass validation
        // and the engine emitted slot_request=Some(99) going nowhere.
        if let Some(n) = self.action.strip_prefix("slot:") {
            let slot: usize = n.parse().map_err(|_| {
                format!("неверный номер слота в действии шортката: {}", self.action)
            })?;
            if !(1..=MAX_SLOTS).contains(&slot) {
                return Err(format!(
                    "слот в действии шортката должен быть 1..={MAX_SLOTS}: {}",
                    self.action
                ));
            }
        }
        Ok(())
    }

    fn mask(&self) -> Result<Buttons, String> {
        self.validate()?;
        validate_button_chord(&self.buttons)
    }
}

#[derive(Debug, Clone)]
struct ResolvedShortcut {
    mask: Buttons,
    action: String,
    len: usize,
}

/// Shortcut detector: fires once when the whole combination is first
/// found pressed. On overlap the longest combination wins.
#[derive(Debug, Clone)]
pub struct ShortcutDetector {
    shortcuts: Vec<ResolvedShortcut>,
    prev: Buttons,
}

impl ShortcutDetector {
    /// Detector with no entries; cannot fail (empty input has no masks).
    pub fn empty() -> Self {
        Self {
            shortcuts: Vec::new(),
            prev: Buttons::empty(),
        }
    }

    pub fn new(shortcuts: Vec<Shortcut>) -> Result<Self, String> {
        let mut resolved = Vec::with_capacity(shortcuts.len());
        for shortcut in shortcuts {
            resolved.push(ResolvedShortcut {
                mask: shortcut.mask()?,
                action: shortcut.action,
                len: shortcut.buttons.len(),
            });
        }
        resolved.sort_by_key(|s| std::cmp::Reverse(s.len));
        Ok(Self {
            shortcuts: resolved,
            prev: Buttons::empty(),
        })
    }

    pub fn update(&mut self, pressed: Buttons) -> Option<String> {
        let found = self
            .shortcuts
            .iter()
            .find(|s| pressed.contains(s.mask) && !self.prev.contains(s.mask))
            .map(|s| s.action.clone());
        self.prev = pressed;
        found
    }

    pub fn reset(&mut self) {
        self.prev = Buttons::empty();
    }

    /// Seed the detector with the current physical state: an already-held chord
    /// will not fire again (profile switch while buttons are held).
    pub fn seed(&mut self, pressed: Buttons) {
        self.prev = pressed;
    }
}

/// Hotkey for one of the four profile slots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotHotkey {
    /// Slot number: 1..=4.
    pub slot: usize,
    pub buttons: Vec<String>,
}

impl SlotHotkey {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=MAX_SLOTS).contains(&self.slot) {
            return Err(format!("слот должен быть 1..={MAX_SLOTS}"));
        }
        validate_button_chord(&self.buttons)?;
        Ok(())
    }

    fn mask(&self) -> Result<Buttons, String> {
        self.validate()?;
        validate_button_chord(&self.buttons)
    }
}

#[derive(Debug, Clone)]
struct ResolvedSlotHotkey {
    mask: Buttons,
    slot: usize,
    len: usize,
}

/// Slot hotkey detector: returns the slot number on the combination's rising edge.
#[derive(Debug, Clone)]
pub struct SlotHotkeyDetector {
    hotkeys: Vec<ResolvedSlotHotkey>,
    prev: Buttons,
}

impl SlotHotkeyDetector {
    /// Detector with no entries; cannot fail (empty input has no masks).
    pub fn empty() -> Self {
        Self {
            hotkeys: Vec::new(),
            prev: Buttons::empty(),
        }
    }

    pub fn new(hotkeys: Vec<SlotHotkey>) -> Result<Self, String> {
        let mut slots = HashSet::new();
        let mut resolved = Vec::with_capacity(hotkeys.len());
        for hotkey in hotkeys {
            if !slots.insert(hotkey.slot) {
                return Err(format!("хоткей слота {} задан дважды", hotkey.slot));
            }
            resolved.push(ResolvedSlotHotkey {
                mask: hotkey.mask()?,
                slot: hotkey.slot,
                len: hotkey.buttons.len(),
            });
        }
        resolved.sort_by_key(|s| std::cmp::Reverse(s.len));
        Ok(Self {
            hotkeys: resolved,
            prev: Buttons::empty(),
        })
    }

    pub fn update(&mut self, pressed: Buttons) -> Option<usize> {
        let found = self
            .hotkeys
            .iter()
            .find(|s| pressed.contains(s.mask) && !self.prev.contains(s.mask))
            .map(|s| s.slot);
        self.prev = pressed;
        found
    }

    pub fn reset(&mut self) {
        self.prev = Buttons::empty();
    }

    /// Seed the detector with the current physical state (see ShortcutDetector::seed).
    pub fn seed(&mut self, pressed: Buttons) {
        self.prev = pressed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shortcut(buttons: &[&str], action: &str) -> Shortcut {
        Shortcut {
            buttons: buttons.iter().map(|s| s.to_string()).collect(),
            action: action.into(),
        }
    }

    #[test]
    fn layer_stack_switches_and_releases() {
        let mut stack = LayerStack::new("base");
        assert_eq!(stack.current(), "base");
        stack.activate_shift(Arc::from("aim"));
        assert_eq!(stack.current(), "aim");
        stack.release_shift("other");
        assert_eq!(stack.current(), "aim");
        stack.release_shift("aim");
        assert_eq!(stack.current(), "base");
        stack.activate_shift(Arc::from("base"));
        assert_eq!(stack.shifted(), None);
    }

    #[test]
    fn shortcut_fires_once_when_chord_completes() {
        let mut d = ShortcutDetector::new(vec![shortcut(&["LB", "RB"], "slot:2")]).unwrap();
        assert_eq!(d.update(Buttons::LB), None);
        assert_eq!(d.update(Buttons::LB | Buttons::RB), Some("slot:2".into()));
        assert_eq!(d.update(Buttons::LB | Buttons::RB), None);
        assert_eq!(d.update(Buttons::empty()), None);
        assert_eq!(d.update(Buttons::LB | Buttons::RB), Some("slot:2".into()));
    }

    #[test]
    fn shortcut_longest_match_wins() {
        let mut d = ShortcutDetector::new(vec![
            shortcut(&["LB", "RB"], "two"),
            shortcut(&["LB", "RB", "A"], "three"),
        ])
        .unwrap();
        assert_eq!(
            d.update(Buttons::LB | Buttons::RB | Buttons::A),
            Some("three".into())
        );
    }

    #[test]
    fn shortcut_validation_rejects_bad_chords() {
        assert!(shortcut(&["LB"], "x").validate().is_err());
        assert!(shortcut(&["LB", "LB"], "x").validate().is_err());
        assert!(shortcut(&["LB", "NOPE"], "x").validate().is_err());
        assert!(shortcut(&["LB", "RB", "A", "B", "X"], "x")
            .validate()
            .is_err());
    }

    #[test]
    fn shortcut_validation_rejects_bad_slot_actions() {
        // Audit 2026-12-10: slot:99 / slot:abc used to pass.
        for bad in ["slot:0", "slot:5", "slot:99", "slot:abc", "slot:"] {
            assert!(
                shortcut(&["LB", "RB"], bad).validate().is_err(),
                "{bad} должно отклоняться"
            );
        }
        for ok in ["slot:1", "slot:4", "some_other_action"] {
            assert!(
                shortcut(&["LB", "RB"], ok).validate().is_ok(),
                "{ok} должно приниматься"
            );
        }
    }

    #[test]
    fn seeded_detectors_do_not_fire_on_held_chord() {
        // Audit 2026-12-10: switching profiles while a chord was held made the
        // shortcut/slot fire again every frame.
        let mut d = ShortcutDetector::new(vec![shortcut(&["LB", "RB"], "slot:2")]).unwrap();
        d.seed(Buttons::LB | Buttons::RB);
        assert_eq!(d.update(Buttons::LB | Buttons::RB), None);
        let mut s = SlotHotkeyDetector::new(vec![SlotHotkey {
            slot: 2,
            buttons: vec!["LB".into(), "RB".into()],
        }])
        .unwrap();
        s.seed(Buttons::LB | Buttons::RB);
        assert_eq!(s.update(Buttons::LB | Buttons::RB), None);
    }

    #[test]
    fn slot_hotkey_fires_and_validates() {
        let hotkey = SlotHotkey {
            slot: 3,
            buttons: vec!["START".into(), "BACK".into()],
        };
        let mut d = SlotHotkeyDetector::new(vec![hotkey]).unwrap();
        assert_eq!(d.update(Buttons::START), None);
        assert_eq!(d.update(Buttons::START | Buttons::BACK), Some(3));
        assert_eq!(d.update(Buttons::START | Buttons::BACK), None);
        assert!(SlotHotkey {
            slot: 5,
            buttons: vec!["START".into(), "BACK".into()],
        }
        .validate()
        .is_err());
    }
}
