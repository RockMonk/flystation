//! Profile draft for the GUI editors (stage 6.1): pure logic without
//! iced and without I/O. `baseline` is the last loaded/saved
//! state, `current` holds the user's edits.
//!
//! Audit 2026-12-10 (stage 4): `is_dirty` is O(1) via version counters
//! instead of a full profile comparison on every view frame. Versions
//! are synchronized with structural equality on undo/redo/replace,
//! so the semantics "dirty ⇔ current != baseline" are preserved exactly.
//! Slider drags go through `edit_transient`: intermediate
//! values do not enter undo, a single commit on slider release
//! (`commit_transient`) yields exactly one undo step for the whole drag.

use input_engine::profile::Profile;
use std::collections::VecDeque;

pub const MAX_UNDO_STEPS: usize = 50;

#[derive(Debug, Clone)]
pub struct ProfileDraft {
    baseline: Profile,
    current: Profile,
    /// What the daemon is actually running on the gamepad (the applied
    /// baseline). Independent of `baseline` (the saved/on-disk state):
    /// applying does not save, saving does not apply (user request 2026-12-20).
    applied: Profile,
    undo: VecDeque<Profile>,
    redo: VecDeque<Profile>,
    /// Version of current: incremented on every mutation of current.
    current_version: u64,
    /// Version of baseline: equals current_version when current == baseline.
    baseline_version: u64,
    /// Version of applied: equals current_version when current == applied.
    applied_version: u64,
    /// Snapshot of current before a slider drag started (transient series).
    transient_base: Option<Box<Profile>>,
}

impl ProfileDraft {
    pub fn new(profile: Profile) -> Self {
        Self {
            baseline: profile.clone(),
            applied: profile.clone(),
            current: profile,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            current_version: 0,
            baseline_version: 0,
            applied_version: 0,
            transient_base: None,
        }
    }

    pub fn current(&self) -> &Profile {
        &self.current
    }

    /// Cheaper than structural comparison: O(1) via versions (audit stage 4).
    /// True when there are unsaved changes (current != saved baseline).
    pub fn is_dirty(&self) -> bool {
        self.current_version != self.baseline_version
    }

    /// True when the current draft differs from what the daemon runs — i.e.
    /// there are changes that still need to be applied to the gamepad.
    /// Independent of `is_dirty`: a profile can be saved but not applied, or
    /// applied but not saved (user request 2026-12-20).
    pub fn needs_apply(&self) -> bool {
        self.current_version != self.applied_version
    }

    /// After a mutation of current: if the content matches the baseline
    /// (undo/redo/drag returning to the start), the versions are synchronized.
    fn sync_clean_version(&mut self) {
        if self.current == self.baseline {
            self.baseline_version = self.current_version;
        }
        if self.current == self.applied {
            self.applied_version = self.current_version;
        }
    }

    fn bump_version(&mut self) {
        self.current_version = self.current_version.wrapping_add(1);
        self.sync_clean_version();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Apply an edit to a copy of current; if the value did not change,
    /// no step is added to undo.
    pub fn edit(&mut self, change: impl FnOnce(&mut Profile)) {
        let mut next = self.current.clone();
        change(&mut next);
        self.replace(next);
    }

    /// Slider drag edit: applied immediately (the slider is live),
    /// but does not enter undo. The first call of a series remembers the base snapshot;
    /// `commit_transient` on release turns the series into a single undo step.
    pub fn edit_transient(&mut self, change: impl FnOnce(&mut Profile)) {
        let mut next = self.current.clone();
        change(&mut next);
        if next == self.current {
            return;
        }
        if self.transient_base.is_none() {
            self.transient_base = Some(Box::new(self.current.clone()));
        }
        self.current = next;
        self.bump_version();
    }

    /// Finish a series of transient edits with a single undo step (if the value
    /// actually changed). Call from the slider's `on_release`.
    pub fn commit_transient(&mut self) {
        let Some(base) = self.transient_base.take() else {
            return;
        };
        if self.current != *base {
            self.push_undo(*base);
            self.redo.clear();
        }
        self.sync_clean_version();
    }

    pub fn replace(&mut self, next: Profile) {
        // A discrete edit on top of an uncommitted drag:
        // first close the series with a single undo step, then add our own.
        self.commit_transient();
        if next == self.current {
            return;
        }
        // One clone per edit (in edit), not two: the old current
        // moves into undo via mem::replace without copying (P1).
        let old = std::mem::replace(&mut self.current, next);
        self.push_undo(old);
        self.redo.clear();
        self.bump_version();
    }

    fn push_undo(&mut self, snapshot: Profile) {
        self.undo.push_back(snapshot);
        if self.undo.len() > MAX_UNDO_STEPS {
            self.undo.pop_front();
        }
    }

    pub fn undo(&mut self) -> bool {
        // An uncommitted drag becomes an undo step, which
        // this same call then undoes.
        self.commit_transient();
        let Some(prev) = self.undo.pop_back() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.current, prev);
        self.redo.push_back(cur);
        self.bump_version();
        true
    }

    pub fn redo(&mut self) -> bool {
        self.commit_transient();
        let Some(next) = self.redo.pop_back() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.current, next);
        self.push_undo(cur);
        self.bump_version();
        true
    }

    /// Roll back to baseline. The rollback is a regular edit and can be undone.
    pub fn revert(&mut self) {
        if !self.is_dirty() {
            return;
        }
        let baseline = self.baseline.clone();
        self.replace(baseline);
    }

    /// The current value was successfully saved/applied: it becomes the baseline.
    pub fn mark_saved(&mut self) {
        self.transient_base = None;
        self.baseline = self.current.clone();
        self.baseline_version = self.current_version;
        self.undo.clear();
        self.redo.clear();
    }

    /// The current value was successfully applied to the gamepad: it becomes
    /// the applied baseline. Does NOT touch the saved baseline (apply ≠ save)
    /// and keeps undo/redo, so edits can still be reverted after applying
    /// (user request 2026-12-20).
    pub fn mark_applied(&mut self) {
        self.transient_base = None;
        self.applied = self.current.clone();
        self.applied_version = self.current_version;
    }

    /// What the daemon is currently running (the applied baseline).
    pub fn applied_baseline(&self) -> &Profile {
        &self.applied
    }

    /// Set the applied baseline independently of the saved baseline — used when
    /// a profile is loaded for editing without being applied, so `needs_apply`
    /// keeps reflecting what the daemon actually runs.
    pub fn set_applied_baseline(&mut self, profile: Profile) {
        self.applied = profile;
        if self.current == self.applied {
            self.applied_version = self.current_version;
        } else {
            // Force "needs apply" until current matches the applied baseline
            // again (sync_clean_version restores equality on undo/redo/edit).
            self.applied_version = self.current_version.wrapping_sub(1);
        }
    }

    /// Number of differences current↔baseline for the apply bar ("N changes"):
    /// changed layer entries (added/removed/modified
    /// mappings and activators) + one for each changed
    /// section (analog/gyro/combos/radial/rumble/output/stick-mouse).
    /// Exact structural comparison; the profile is small, so a per-frame call
    /// while dirty is acceptable (view only calls it when dirty).
    pub fn diff_count(&self) -> usize {
        if !self.is_dirty() {
            return 0;
        }
        let (b, c) = (&self.baseline, &self.current);
        let mut n = 0usize;
        // Layers by name.
        for layer in &c.layers {
            match b.layers.iter().find(|l| l.name == layer.name) {
                None => n += layer.map.len() + layer.activators.len().max(1),
                Some(bl) => {
                    for (name, action) in &layer.map {
                        if bl.map.get(name) != Some(action) {
                            n += 1;
                        }
                    }
                    for name in bl.map.keys() {
                        if !layer.map.contains_key(name) {
                            n += 1;
                        }
                    }
                    for (name, act) in &layer.activators {
                        if bl.activators.get(name) != Some(act) {
                            n += 1;
                        }
                    }
                }
            }
        }
        for layer in &b.layers {
            if !c.layers.iter().any(|l| l.name == layer.name) {
                n += layer.map.len().max(1);
            }
        }
        if b.analog != c.analog {
            n += 1;
        }
        if b.gyro != c.gyro {
            n += 1;
        }
        if b.combos != c.combos {
            n += 1;
        }
        if b.radial_menus != c.radial_menus {
            n += 1;
        }
        if b.stick_to_mouse != c.stick_to_mouse || b.mouse_to_stick != c.mouse_to_stick {
            n += 1;
        }
        if b.shortcuts != c.shortcuts || b.slot_hotkeys != c.slot_hotkeys {
            n += 1;
        }
        if b.rumble_level != c.rumble_level || b.output_device != c.output_device {
            n += 1;
        }
        n.max(1)
    }

    /// Full replacement of the draft with another profile (load/switch).
    /// Used for the daemon's active profile, which is both saved and applied.
    pub fn reset_to(&mut self, profile: Profile) {
        self.transient_base = None;
        self.baseline = profile.clone();
        self.applied = profile.clone();
        self.current = profile;
        self.undo.clear();
        self.redo.clear();
        self.current_version = self.current_version.wrapping_add(1);
        self.baseline_version = self.current_version;
        self.applied_version = self.current_version;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Profile {
        let text = include_str!("../../../profiles/default.toml");
        Profile::from_toml(text).unwrap()
    }

    #[test]
    fn new_draft_is_clean() {
        let draft = ProfileDraft::new(sample());
        assert!(!draft.is_dirty());
        assert!(!draft.can_undo());
        assert!(!draft.can_redo());
    }

    #[test]
    fn edit_marks_dirty_and_undo_redo_work() {
        let mut draft = ProfileDraft::new(sample());
        let original = draft.current().gyro.sensitivity_x;
        draft.edit(|p| p.gyro.sensitivity_x = original + 3.0);
        assert!(draft.is_dirty());
        assert!(draft.can_undo());
        assert!(draft.undo());
        assert!(!draft.is_dirty());
        assert_eq!(draft.current().gyro.sensitivity_x, original);
        assert!(draft.can_redo());
        assert!(draft.redo());
        assert!(draft.is_dirty());
        assert_eq!(draft.current().gyro.sensitivity_x, original + 3.0);
    }

    #[test]
    fn replace_with_same_value_is_noop() {
        let mut draft = ProfileDraft::new(sample());
        let same = draft.current().clone();
        draft.replace(same);
        assert!(!draft.is_dirty());
        assert!(!draft.can_undo());
    }

    #[test]
    fn revert_returns_to_baseline_and_is_undoable() {
        let mut draft = ProfileDraft::new(sample());
        draft.edit(|p| p.gyro.sensitivity_x = 9.0);
        assert!(draft.is_dirty());
        draft.revert();
        assert!(!draft.is_dirty());
        assert!(draft.undo());
        assert!(draft.is_dirty());
    }

    #[test]
    fn mark_saved_makes_current_the_baseline() {
        let mut draft = ProfileDraft::new(sample());
        draft.edit(|p| p.gyro.sensitivity_x = 9.0);
        draft.mark_saved();
        assert!(!draft.is_dirty());
        assert!(!draft.can_undo());
        assert_eq!(draft.current().gyro.sensitivity_x, 9.0);
    }

    #[test]
    fn apply_and_save_are_independent() {
        // User request 2026-12-20: applying does not save, saving does not apply.
        let mut draft = ProfileDraft::new(sample());
        assert!(!draft.is_dirty());
        assert!(!draft.needs_apply());
        draft.edit(|p| p.gyro.sensitivity_x = 9.0);
        assert!(draft.is_dirty());
        assert!(draft.needs_apply());
        // Apply: clears needs_apply, keeps unsaved flag and undo.
        draft.mark_applied();
        assert!(!draft.needs_apply());
        assert!(draft.is_dirty());
        assert!(draft.can_undo());
        // Save: clears unsaved flag; both clean now.
        draft.mark_saved();
        assert!(!draft.is_dirty());
        assert!(!draft.needs_apply());
    }

    #[test]
    fn save_keeps_needs_apply() {
        let mut draft = ProfileDraft::new(sample());
        draft.edit(|p| p.gyro.sensitivity_x = 9.0);
        draft.mark_saved();
        assert!(!draft.is_dirty());
        assert!(draft.needs_apply(), "save не применяет к геймпаду");
        draft.mark_applied();
        assert!(!draft.needs_apply());
    }

    #[test]
    fn undo_back_to_applied_clears_needs_apply() {
        let mut draft = ProfileDraft::new(sample());
        draft.edit(|p| p.gyro.sensitivity_x = 9.0);
        draft.mark_applied(); // applied = 9.0
        draft.edit(|p| p.gyro.sensitivity_x = 10.0);
        assert!(draft.needs_apply());
        draft.undo(); // back to 9.0 == applied
        assert!(!draft.needs_apply());
    }

    #[test]
    fn set_applied_baseline_flags_needs_apply_when_different() {
        let mut draft = ProfileDraft::new(sample());
        let other = {
            let mut p = sample();
            p.gyro.sensitivity_x = 42.0;
            p
        };
        // Loading a profile for editing without applying it: the daemon runs
        // `other`, so the current draft needs apply.
        draft.set_applied_baseline(other);
        assert!(draft.needs_apply());
        assert!(!draft.is_dirty(), "saved baseline не тронут");
        // Editing back to the applied content clears needs_apply.
        draft.edit(|p| p.gyro.sensitivity_x = 42.0);
        assert!(!draft.needs_apply());
    }

    #[test]
    fn revert_after_apply_returns_to_saved_and_needs_apply() {
        let mut draft = ProfileDraft::new(sample());
        let original = draft.current().gyro.sensitivity_x;
        draft.edit(|p| p.gyro.sensitivity_x = 9.0);
        draft.mark_applied();
        draft.revert(); // back to saved baseline (original)
        assert_eq!(draft.current().gyro.sensitivity_x, original);
        assert!(!draft.is_dirty());
        assert!(draft.needs_apply(), "saved != applied после сброса");
    }

    #[test]
    fn transient_drag_is_single_undo_step_after_commit() {
        // Audit stage 4: a slider drag is a series of edit_transient calls,
        // one commit on release, exactly one undo step per series.
        let mut draft = ProfileDraft::new(sample());
        let original = draft.current().gyro.sensitivity_x;
        for v in [original + 1.0, original + 2.0, original + 3.0] {
            draft.edit_transient(|p| p.gyro.sensitivity_x = v);
        }
        assert!(draft.is_dirty());
        assert!(!draft.can_undo(), "серия ещё не закоммичена в undo");
        draft.commit_transient();
        assert!(draft.can_undo());
        assert!(draft.undo());
        assert!(!draft.is_dirty(), "undo вернул baseline — версии синхронны");
        assert_eq!(draft.current().gyro.sensitivity_x, original);
        assert!(!draft.can_undo(), "вся серия была одним шагом");
    }

    #[test]
    fn transient_return_to_start_needs_no_commit_step() {
        let mut draft = ProfileDraft::new(sample());
        let original = draft.current().gyro.sensitivity_x;
        draft.edit_transient(|p| p.gyro.sensitivity_x = original + 5.0);
        draft.edit_transient(|p| p.gyro.sensitivity_x = original);
        draft.commit_transient();
        assert!(!draft.is_dirty());
        assert!(!draft.can_undo());
    }

    #[test]
    fn versions_track_clean_state_across_replace_to_baseline() {
        // Replacing current with the baseline value (not via undo) is also clean.
        let mut draft = ProfileDraft::new(sample());
        let original = draft.current().clone();
        draft.edit(|p| p.gyro.sensitivity_x = 42.0);
        assert!(draft.is_dirty());
        draft.replace(original);
        assert!(!draft.is_dirty());
    }

    #[test]
    fn undo_stack_is_capped() {
        let mut draft = ProfileDraft::new(sample());
        for i in 0..MAX_UNDO_STEPS + 10 {
            draft.edit(|p| p.gyro.sensitivity_x = i as f32 + 0.5);
        }
        let mut undone = 0;
        while draft.undo() {
            undone += 1;
        }
        assert_eq!(undone, MAX_UNDO_STEPS);
    }
    #[test]
    fn diff_count_matches_dirtiness() {
        let mut draft = ProfileDraft::new(sample());
        assert_eq!(draft.diff_count(), 0);
        let x = draft.current().gyro.sensitivity_x;
        draft.edit(|p| p.gyro.sensitivity_x = x + 1.0);
        assert!(draft.is_dirty());
        assert!(draft.diff_count() >= 1);
        draft.revert();
        assert_eq!(draft.diff_count(), 0);
    }
}
