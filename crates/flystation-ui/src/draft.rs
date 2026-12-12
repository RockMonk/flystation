//! Черновик профиля для редакторов GUI (этап 6.1): чистая логика без
//! iced и без I/O. `baseline` — последнее загруженное/сохранённое
//! состояние, `current` — правки пользователя.
//!
//! Аудит 2026-12-10 (этап 4): `is_dirty` — O(1) по счётчикам версий,
//! а не полное сравнение профилей на каждый кадр view. Версии
//! синхронизируются со структурным равенством при undo/redo/replace,
//! поэтому семантика «dirty ⇔ current != baseline» сохраняется точно.
//! Слайдерные перетаскивания идут через `edit_transient`: промежуточные
//! значения не попадают в undo, один коммит по отпусканию слайдера
//! (`commit_transient`) даёт ровно один шаг undo на всё перетаскивание.

use input_engine::profile::Profile;
use std::collections::VecDeque;

pub const MAX_UNDO_STEPS: usize = 50;

#[derive(Debug, Clone)]
pub struct ProfileDraft {
    baseline: Profile,
    current: Profile,
    undo: VecDeque<Profile>,
    redo: VecDeque<Profile>,
    /// Версия current: растёт при каждой мутации current.
    current_version: u64,
    /// Версия baseline: равна current_version, когда current == baseline.
    baseline_version: u64,
    /// Снимок current до начала перетаскивания слайдера (transient-серия).
    transient_base: Option<Box<Profile>>,
}

impl ProfileDraft {
    pub fn new(profile: Profile) -> Self {
        Self {
            baseline: profile.clone(),
            current: profile,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            current_version: 0,
            baseline_version: 0,
            transient_base: None,
        }
    }

    pub fn current(&self) -> &Profile {
        &self.current
    }

    /// Дешевле структурного сравнения: O(1) по версиям (аудит этап 4).
    pub fn is_dirty(&self) -> bool {
        self.current_version != self.baseline_version
    }

    /// После мутации current: если содержимое совпало с baseline
    /// (undo/redo/возврат перетаскивания), версии синхронизируются.
    fn sync_clean_version(&mut self) {
        if self.current == self.baseline {
            self.baseline_version = self.current_version;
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

    /// Применить правку к копии current; если значение не изменилось —
    /// шаг в undo не добавляется.
    pub fn edit(&mut self, change: impl FnOnce(&mut Profile)) {
        let mut next = self.current.clone();
        change(&mut next);
        self.replace(next);
    }

    /// Правка перетаскивания слайдера: применяется сразу (слайдер живой),
    /// но в undo не попадает. Первый вызов серии запоминает снимок базы;
    /// `commit_transient` по отпусканию превращает серию в один шаг undo.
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

    /// Завершить серию transient-правок одним шагом undo (если значение
    /// реально изменилось). Вызывать по `on_release` слайдера.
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
        // Дискретная правка поверх незакоммиченного перетаскивания:
        // сначала закрываем серию одним шагом undo, потом свой.
        self.commit_transient();
        if next == self.current {
            return;
        }
        // Один клон на правку (в edit), а не два: старый current
        // переезжает в undo через mem::replace без копирования (P1).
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
        // Незакоммиченное перетаскивание становится шагом undo, который
        // этот же вызов и отменяет.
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
        self.transient_base = None;
        self.baseline = self.current.clone();
        self.baseline_version = self.current_version;
        self.undo.clear();
        self.redo.clear();
    }

    /// Число различий current↔baseline для apply-bar («N изменений»):
    /// изменённые записи слоёв (добавленные/удалённые/изменённые
    /// маппинги и активаторы) + по одному за каждую изменившуюся
    /// секцию (analog/gyro/combos/radial/rumble/output/stick-mouse).
    /// Точное структурное сравнение; профиль мал, вызов на кадр
    /// при dirty допустим (view зовёт только когда dirty).
    pub fn diff_count(&self) -> usize {
        if !self.is_dirty() {
            return 0;
        }
        let (b, c) = (&self.baseline, &self.current);
        let mut n = 0usize;
        // Слои по имени.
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

    /// Полная замена черновика другим профилем (загрузка/переключение).
    pub fn reset_to(&mut self, profile: Profile) {
        self.transient_base = None;
        self.baseline = profile.clone();
        self.current = profile;
        self.undo.clear();
        self.redo.clear();
        self.current_version = self.current_version.wrapping_add(1);
        self.baseline_version = self.current_version;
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
    fn transient_drag_is_single_undo_step_after_commit() {
        // Аудит этап 4: перетаскивание слайдера — серия edit_transient,
        // один commit по отпусканию, ровно один шаг undo на серию.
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
        // Замена current значением baseline (не через undo) — тоже clean.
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
