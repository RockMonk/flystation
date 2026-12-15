# План реализации: паттерны вибрации на кнопки (Rumble Patterns)

Дата: 2026-12-15. Статус: **план на подтверждение владельцем**, реализация после «ок».
Основание: запрос владельца — записываемые паттерны вибрации на любые кнопки
(пример: правый триггер → ЛКМ + вибро при нажатии, имитация отдачи; зацикливание
для автоматной стрельбы), конструктор шагов «как в макросах», для всех геймпадов
и режимов с доступом к вибро.

## 0. Решения владельца (зафиксированы)

1. **Назначение:** вибрация ПОВЕРХ любого маппинга кнопки (опциональный паттерн
   в инспекторе кнопки), а не отдельное действие. Триггер→ЛКМ остаётся, вибро
   добавляется отдельно.
2. **Режимы:** оба на выбор — `while_held` (цикл пока зажато, стоп по отпусканию)
   и `toggle` (нажал — старт, нажал ещё — стоп).
3. **Сила:** один ползунок «сила» по умолчанию (оба мотора одинаково) +
   расширенный режим per-motor (левый/правый + моторы триггеров, где есть).
4. **Запись:** ручной конструктор шагов (сила+длительность → добавить → пауза →
   ещё шаг → тумблер «зациклить»). Без живого захвата из игры.
5. **Хранение:** **глобальная библиотека паттернов между профилями** (подтверждено
   владельцем 2026-12-15). Паттерны живут в глобальной библиотеке (демон,
   персистентность); профили ссылаются на них по имени. Для переносимости профиль
   может встраивать определения (`[[rumble_patterns]]`) — встроенные перекрывают
   библиотечные по имени.
6. **Имя раздела UI:** «Паттерны вибрации».
7. **Превью цикла:** играет до нажатия «Стоп» (без авто-стопа).

## 1. Что уже есть (не строим с нуля)

Движок (`input-engine`) уже поддерживает почти всю механику:
- `ComboStep::Rumble { left, right, left_trigger, right_trigger, duration_ms }`
  и `ComboStep::Pause { ms }` (`combos.rs:36–79`).
- `Combo.repeat`: `0` = бесконечный цикл, `1` = один раз, до 1000 (`combos.rs:128`).
- `ComboPlayer` проигрывает шаги на виртуальных часах; Rumble/Pause имеют
  длительность, приостанавливающую следующие шаги (`combos.rs:226–313`).
- Движок эмитит `EngineOutput.rumble_events` из комбо (`engine.rs:1421–1435`).
- Демон маршрутизирует `rumble_events` → `mixer.set_combo(until=now+duration)`
  во ВСЕХ сессиях: V1 (`main.rs:605`), Switch (`:1084`), evdev/Sony/XInput (`:1356`).
- Освежение активной вибрации: V1 — добавлено 2026-12-15 (`rumble_refresh_due`,
  50 мс), Switch — уже было (`RUMBLE_REFRESH`), evdev FF_RUMBLE — бесконечный
  эффект до STOP (`linux.rs:767–784`), длительность через дедлайн микшера.
- Назначение комбо на кнопку: `Action::Combo` + инспектор (`layout.rs:1011,1102`).
- Тест-вибро UI: 4 ползунка моторов + длительность (`rumble.rs:64–83,121–204`),
  IPC `Request::Rumble { left, right, left_trigger, right_trigger, duration_ms }`.

**Чего не хватает (строим):**
- A. Стоп зацикленного паттерна по отпусканию кнопки (сейчас `Action::Combo`
  стартует по фронту нажатия и не останавливается по отпусканию — `engine.rs:598`).
- B. Отдельная сущность «паттерн вибрации» + привязка ПОВЕРХ маппинга кнопки
  (сейчас «одна кнопка = одно действие», `Layer.map: BTreeMap<String, Action>`).
- C. UI-конструктор паттернов с редактором СИЛЫ шага (в редакторе комбо сила
  не редактируется — только длительность; `combos.rs:120–126,189–195`).
- D. Превью паттерна (проиграть из UI до применения).

## 2. Модель данных (input-engine)

Новый модуль `input-engine/src/rumble.rs` (или секция в `combos.rs`):

```rust
/// Шаг паттерна вибрации. Только вибрация и пауза (без кнопок/клавиш).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RumbleStep {
    Rumble {
        left: u8, right: u8,
        #[serde(default)] left_trigger: u8,
        #[serde(default)] right_trigger: u8,
        duration_ms: u64,
    },
    Pause { ms: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RumblePattern {
    pub name: String,
    pub steps: Vec<RumbleStep>,
    /// Зациклить (бесконечно, пока активен источник).
    #[serde(default)]
    pub looped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RumbleMode { WhileHeld, Toggle }

/// Привязка паттерна поверх маппинга кнопки (в слое, как активаторы).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RumbleBinding {
    pub pattern: String,
    #[serde(default)]
    pub mode: RumbleMode,   // default = WhileHeld
}
```

Изменения `profile.rs`:
- `Profile.rumble_patterns: Vec<RumblePattern>` (`#[serde(default)]`).
- `Layer.rumble: BTreeMap<String, RumbleBinding>` (`#[serde(default)]`) — карта
  «кнопка → привязка», параллельная `map` и `activators` (не ломает TOML).
- `validate()`: имя паттерна существует; шаги непусты; `duration_ms ≤ 10_000`,
  `Pause.ms ≤ 60_000`, сила 0..=255; у `looped` ≥ 1 Rumble-шага; ссылки
  `Layer.rumble` на существующие паттерны; переименование/удаление паттерна
  обновляет/запрещает ссылки (как комбо).
- Лимиты: `MAX_RUMBLE_PATTERN_STEPS` (напр. 64), `MAX_RUMBLE_PATTERNS` (напр. 64).

**Сила «одна + per-motor»: модель хранит per-motor поля (как ComboStep::Rumble).**
UI-ползунок «сила» пишет `left = right = strength`, `left_trigger = right_trigger = 0`;
расширенный режим редактирует все четыре. Отдельного поля `strength` не нужно.

### Пример TOML (обратно совместимо — новые поля optional)

```toml
[[rumble_patterns]]
name = "recoil"
looped = true
[[rumble_patterns.steps]]
type = "rumble"
left = 220
right = 220
duration_ms = 60
[[rumble_patterns.steps]]
type = "pause"
ms = 40

# В слое: триггер → ЛКМ (обычный маппинг) + вибрация поверх
[layers.map]
RT = { type = "mouse_button", button = "BTN_LEFT" }
[layers.rumble]
RT = { pattern = "recoil", mode = "while_held" }
```

## 3. Движок (input-engine/engine.rs)

Исполнение — **переиспользуем `ComboPlayer`**: паттерн понижается до
`Combo { name, steps: RumbleStep→ComboStep, repeat: looped ? 0 : 1 }`.

Новая изолированная подсистема привязок (не трогает `Action::Combo`):
- Состояние: `rumble_players: BTreeMap<String, RumblePlayerState>` по каноническому
  имени кнопки-источника; `RumblePlayerState { player: ComboPlayer, mode: RumbleMode }`.
- В цикле обработки кнопок (рядом с `execute_action`, `engine.rs:1262`), используя
  те же `eff_pressed`/`eff_was` (с учётом активаторов):
  - **фронт нажатия:** `WhileHeld` → создать/запустить плеер паттерна;
    `Toggle` → если запущен — остановить, иначе запустить.
  - **фронт отпускания:** `WhileHeld` → остановить плеер и эмитить нулевой
    `RumbleEvent` (немедленно очистить combo-слот микшера).
  - Паттерн без цикла (`looped=false`) проигрывается один раз по нажатию.
- Каждый кадр: `update()` активных плееров → `ComboEvent::Rumble` → `rumble_events`
  (та же конверсия, что у комбо, `engine.rs:1421–1435`).
- Агрегация: если активных источников несколько — max-комбинация в один
  `RumbleEvent` за кадр (best-effort; обычно активен один паттерн). Ограничение:
  combo-слот микшера один — `Action::Combo` и rumble-привязка делят канал;
  при одновременности приоритет/max. Документировать.
- `release_held()` / смена профиля / смена слоя: остановить все rumble-плееры,
  эмитить нулевой event (как комбо, `engine.rs:697–704`).
- Привязка следует активному слою (Shift): при смене слоя активные плееры
  останавливаются (источник больше не в активном слое).

**Почему отдельно от `Action::Combo`:** привязка — оверлей поверх ЛЮБОГО действия
(в т.ч. `mouse_button`), а не действие само по себе. Изолированная подсистема
не меняет поведение существующих комбо/профилей (V4P не затронут).

## 4. Демон + IPC

- Поток `rumble_events` → `mixer.set_combo` уже есть во всех сессиях — новых
  маршрутов не нужно. Освежение V1 (фикс 2026-12-15) покрывает паттерны.
- Немедленный стоп по отпусканию: нулевой `RumbleEvent` → `set_combo(STOP, now)`.
- **Превью (новое):** `Request::TestRumblePattern { steps: Vec<RumbleStep>, looped: bool }`
  (`flystation-ipc`): демон кладёт временный плеер в `SharedState` (по образцу
  `pending_rumble`), сессия проигрывает его в `rumble_events` → микшер.
  `Request::StopRumblePreview` гасит превью. **Цикл играет до «Стоп»** (решение
  владельца; без авто-стопа). При смене профиля/отключении устройства превью
  гасится принудительно (защита от залипания).
- **Глобальная библиотека (новое):** демон владеет библиотекой паттернов,
  персистентность `~/.config/flystation/rumble-patterns.toml`. IPC CRUD:
  `ListRumblePatterns`, `SaveRumblePattern { pattern }`, `DeleteRumblePattern { name }`.
  При `ApplyProfile` демон разрешает ссылки `Layer.rumble` по библиотеке и
  внедряет определения в `Profile.rumble_patterns` (встроенные в TOML перекрывают
  библиотечные по имени). Экспорт профиля встраивает используемые паттерны
  (переносимость); импорт может сохранять их в библиотеку.
- `Request::Rumble` (тест одного шага) остаётся как есть.

## 5. UI (flystation-ui)

### 5a. Панель «Паттерны вибрации» (новый `MappingPanel::RumblePatterns`)
Новый файл `pages/rumble_patterns.rs` + `app/update_rumble_patterns.rs`
(по образцу `pages/combos.rs` / `update_combos.rs`):
- Список паттернов: чипы Select / «Добавить» / «Удалить» (запрет удаления при
  ссылках в `layers.rumble`), имя (rename обновляет ссылки).
- Конструктор шагов выбранного паттерна:
  - строка шага Rumble: ползунок «сила» 0..=255 (пишет left=right) + длительность
    (slider + number field, reuse `number_edit`); кнопка «расширенно» → 4 ползунка
    моторов (reuse `motor_row` из `rumble.rs:64–83`), LT/RT видны только при
    `has_trigger_rumble` (V4P) / xinput / switch.
  - строка шага Pause: ms (slider + number).
  - «Добавить вибрацию» / «Добавить паузу», «Вверх»/«Вниз»/«Удалить» per-step.
  - тумблер «Зациклить» (`looped`).
  - live `validate()` статус (как комбо).
  - «Прослушать» (Test → `TestRumblePattern`) / «Стоп».
- Messages: `RumblePatternsMessage` (Select/Add/Delete/NameChanged/AddStep/
  DeleteStep/MoveStep/StrengthChanged/DurationChanged/PauseChanged/LoopChanged/
  AdvancedToggle/LeftChanged/RightChanged/LeftTriggerChanged/RightTriggerChanged/
  Test/Stop/NumberEdit…). Мутации через `draft.edit` / `edit_transient` /
  `commit_transient` (undo/redo как у комбо).
- Навигация: `NavSection`/палитра (`helpers.rs`), wiring `view_mapping.rs`.
- Capability-гейт: панель/контролы только если у устройства есть вибро.

### 5b. Инспектор кнопки — оверлей вибрации (`pages/layout.rs` + `update_layout.rs`)
- В инспекторе кнопки (после действия/активаторов, `layout.rs:969–1185`) блок
  «Вибрация при нажатии»:
  - pick_list паттернов (`profile.rumble_patterns`) + опция «нет»;
  - чипы режима `while_held` / `toggle`;
  - пишет `layer.rumble[button] = RumbleBinding { pattern, mode }` / удаляет.
- Новые `LayoutMessage`: `SetRumblePattern(Option<String>)`, `SetRumbleMode(RumbleMode)`.
- Бейдж на кнопке в раскладке (например `Rv:recoil`) + предупреждение о висячей
  ссылке (по образцу комбо `layout.rs:424,473`).
- Гейт: блок только при наличии вибро у устройства и непустых паттернов
  (подсказка «создайте паттерн», как комбо `update_layout.rs:56–65`).

### 5c. Тест-страница вибро (`rumble.rs`)
- Без изменений (одно-шаговый тест остаётся). Ползунки моторов переиспользуются
  в конструкторе (5a).

## 6. Кросс-девайсность (все режимы с вибро)

| Устройство/режим | Транспорт вибро | Освежение | Моторы триггеров |
|---|---|---|---|
| Flydigi V1 (V4P) | hidraw `0x0F` | 50 мс (есть) | да |
| Flydigi V1 (V2/2P, Apex4, Vader3Pro) | hidraw `0x0F` | 50 мс (фикс 2026-12-15) | нет (LT/RT=0) |
| Switch Pro (BT/USB) | hidraw HD-rumble | 50 мс (есть) | нет (LT→left, RT→right) |
| Sony DS4/DualSense/Edge | evdev FF_RUMBLE | не нужно (эффект до STOP) | нет |
| XInput (V4P XInput, 8BitDo/GameSir) | evdev FF_RUMBLE | не нужно | нет |
| Native (любой) | физический транспорт сессии | по сессии | по модели |

- Демон уже зануляет LT/RT для моделей без триггер-моторов (`main.rs:718–725`).
- Паттерны работают везде, где сессия шлёт `rumble_events` (все текущие).
- Живая проверка за владельцем: V2 Pro (отдача на триггере, цикл пока зажато,
  toggle, сила/длительность); V4P per-motor при наличии; Sony/XInput при наличии.

## 7. Тесты (каждый этап)

- **input-engine:** serde roundtrip `RumblePattern`/`RumbleBinding`; validate
  (лимиты, ссылки, looped≥1 rumble); понижение в Combo; движок: WhileHeld
  старт/стоп-по-отпусканию (+нулевой event), Toggle старт/стоп, looped повторяет
  rumble_events, не-looped один раз, оверлей независим от Action (RT→mouse+rumble),
  смена слоя/профиля гасит плееры, агрегация нескольких источников.
- **UI:** update-тесты конструктора (add/edit/remove step, сила, длительность,
  пауза, loop, advanced per-motor), привязка в инспекторе (set/clear/mode),
  запрет удаления при ссылках, rename обновляет ссылки, capability-гейт.
- **IPC:** roundtrip `TestRumblePattern`/stop (mock).
- **Integration:** mock-устройство — паттерн → rumble_events → mixer → запись.
- **Железо (чек-лист владельца):** отдача на триггере V2 Pro; цикл пока зажато /
  стоп по отпусканию; toggle; регулировка силы и длительности; паузы между
  импульсами; zацикленный «автомат». clippy `-D warnings`, fmt, `cargo test`.

## 8. Этапы реализации (каждый — тесты + clippy + fmt + FIXES + коммит)

- **Этап 1 — модель + движок.** `rumble.rs` (RumbleStep/Pattern/Binding/Mode),
  profile-поля (`rumble_patterns`, `Layer.rumble`) + validate, подсистема привязок
  в движке (while_held/toggle, стоп-по-отпусканию, понижение в ComboPlayer), тесты.
  Проверка через TOML-профиль + CLI (без UI). Обратная совместимость профилей.
- **Этап 2 — глобальная библиотека.** Персистентность демона
  (`rumble-patterns.toml`), IPC CRUD (List/Save/Delete), разрешение ссылок при
  ApplyProfile + внедрение в профиль, тесты (mock-IPC, roundtrip, разрешение).
- **Этап 3 — UI-конструктор.** Панель «Паттерны вибрации» (управление глобальной
  библиотекой через IPC), messages, редактор силы (reuse motor_row), длительность/
  пауза/loop/advanced, навигация, тесты.
- **Этап 4 — оверлей в инспекторе.** Блок «Вибрация при нажатии» в layout
  (pick_list паттернов из библиотеки + режим), привязка в draft `Layer.rumble`,
  бейдж/warning, capability-гейт, тесты.
- **Этап 5 — превью.** IPC `TestRumblePattern`/`StopRumblePreview` + daemon-плеер
  (цикл до «Стоп») + UI «Прослушать»/«Стоп», тесты.
- **Этап 6 — docs + железо + переносимость.** PROFILES.md (TOML), README EN/RU,
  PLAN (новая фаза), DEVICE_SUPPORT_RESEARCH (матрица), ARCHITECTURE, пример
  `fps.toml` (отдача/автомат), экспорт/импорт с встраиванием паттернов, FIXES;
  живая проверка владельцем; коммит.

Оценка: этап 1 — ~1 день; 2 — ~0.5–1 дня; 3 — ~1–2 дня; 4 — ~0.5–1 дня;
5 — ~0.5 дня; 6 — ~0.5 дня + живые проверки. Итого ~4–6 дней неполной занятости.

## 9. Риски / совместимость

- **Обратная совместимость:** новые поля `#[serde(default)]` — старые профили
  грузятся без изменений; оверлей opt-in. Поведение V4P/существующих комбо не
  меняется (подсистема изолирована).
- **Один combo-слот микшера:** `Action::Combo` и rumble-оверлей делят канал;
  одновременность — max/best-effort, документировать. Обычно активен один источник.
- **Горячий путь:** плееры тикают каждый кадр; не аллоцировать на кадр при тишине
  (предрасчёт «есть привязки», как Shift-флаг аудита P2-2). rumble_events — Vec
  с переиспользованием.
- **Стоп при смене профиля/слоя/mute/disconnect:** гасить плееры + нулевой event,
  чтобы вибрация не «залипала» (как комбо).
- **Без железа выше experimental не поднимать** (Sony/XInput per-motor триггеры
  отсутствуют — честно в UI).

## 10. Решённые вопросы (2026-12-15)

- Имя раздела UI: **«Паттерны вибрации»** (отдельный раздел маппинг-воркспейса).
- Превью цикла: **играет до «Стоп»** (принудительное гашение при смене профиля/
  отключении устройства).
- **Глобальная библиотека паттернов между профилями — добавляем** (этап 2):
  демон-персистентность + IPC CRUD + разрешение ссылок при ApplyProfile;
  экспорт встраивает паттерны для переносимости.