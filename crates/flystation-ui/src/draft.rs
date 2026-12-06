//! Черновик профиля для редакторов GUI (этап 6.1): чистая логика без
//! iced и без I/O. `baseline` — последнее загруженное/сохранённое
//! состояние, `current` — правки пользователя. dirty = current != baseline.
//! Undo/redo — снапшотами Profile, не меньше 20 шагов.

use input_engine::profile::Profile;
use std::collections::VecDeque;

pub const MAX_UNDO_STEPS: usize = 50;

#[derive(Debug, Clone)]
pub struct ProfileDraft {
    baseline: Profile,
    current: Profile,
    undo: VecDeque<Profile>,
    redo: VecDeque<Profile>,
}

impl ProfileDraft {
    pub fn new(profile: Profile) -> Self {
        Self {
            baseline: profile.clone(),
            current: profile,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
        }
    }

    pub fn current(&self) -> &Profile {
        &self.current
    }

    pub fn is_dirty(&self) -> bool {
        self.current != self.baseline
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Применить правку к копии current; если значение не изменилось —
    /// шаг в undo не добавляется.
    pub fn edit(&mut self, change: impl FnOnce(&mut Profile)) {
        let mut next = self.current.clone();
        change(&mut next);
        self.replace(next);
    }

    pub fn replace(&mut self, next: Profile) {
        if next == self.current {
            return;
        }
        // Один клон на правку (в edit), а не два: старый current
        // переезжает в undo через mem::replace без копирования (P1).
        let old = std::mem::replace(&mut self.current, next);
        self.push_undo(old);
        self.redo.clear();
    }

    fn push_undo(&mut self, snapshot: Profile) {
        self.undo.push_back(snapshot);
        if self.undo.len() > MAX_UNDO_STEPS {
            self.undo.pop_front();
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop_back() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.current, prev);
        self.redo.push_back(cur);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop_back() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.current, next);
        self.push_undo(cur);
        true
    }

    /// Откат к baseline. Откат — обычная правка, его можно отменить undo.
    pub fn revert(&mut self) {
        if !self.is_dirty() {
            return;
        }
        let baseline = self.baseline.clone();
        self.replace(baseline);
    }

    /// Текущий current успешно сохранён/применён: он становится baseline.
    pub fn mark_saved(&mut self) {
        self.baseline = self.current.clone();
        self.undo.clear();
        self.redo.clear();
    }

    /// Полная замена черновика другим профилем (загрузка/переключение).
    pub fn reset_to(&mut self, profile: Profile) {
        self.baseline = profile.clone();
        self.current = profile;
        self.undo.clear();
        self.redo.clear();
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
}
