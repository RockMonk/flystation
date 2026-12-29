# UI-редизайн FlyStation: карта «возможность бэкенда → экран/контрол»

Аудит выполнен 2026-12-11 по публичным API крейтов. Статусы:
**E** — реализовано в бэкенде и доступно через IPC; **P** — частично
(есть в ядре/CLI, но нет IPC/UI-пути); **A** — отсутствует (capability-driven:
секция скрыта или контрол показывает причину, а не выдуманные данные).

Единый доступ UI к бэкенду — `adapter::DeviceBackend` (реализация
`DaemonBackend` поверх `ipc_client`, тестовая — `MockBackend` с теми же
типами `DaemonStatus`/`LiveState`/`Profile`/`MotionSettings`).

## Ядро данных (реальные структуры, на них строится UI)

| Структура | Источник | Что даёт UI |
|---|---|---|
| `Profile` (TOML, deny_unknown_fields) | `input-engine::profile` | слои, активирующие кнопки, комбо, radial, gyro, stick-to-mouse, mouse-to-stick, `rumble_level`, `output_device`, слоты/шорткаты |
| `Layer { map, activators }`, `Action` | `input-engine::profile` | Button/Key/Shift/Combo/Radial/Gyro*/Turbo/Toggle/MouseButton/Chord |
| `ActivatorConfig { kind, window_ms, long_ms }` | `input-engine::activators` | Start/Single/Double/Triple/Long/Release |
| `Curve` Linear/Exponential/Custom(points) | `input-engine::analog` | кривые стиков/триггеров (кусочно-линейная, не Безье) |
| `StickSettings/TriggerSettings`, `AnalogZone` | `input-engine::analog` | deadzone, зоны Low/Med/High + направление, маппинги зон |
| `GyroSettings`, `FlickStickSettings`, `VirtualGyroSettings` | `input-engine::gyro` | activation Always/Hold/Toggle, target Mouse/Stick, invert, smoothing |
| `Combo { steps, repeat }`, `ComboStep` | `input-engine::combos` | Press/Release Key/Button/Mouse, Stick, Trigger, Pause, Rumble, Break; repeat 0=∞..1000 |
| `DeviceState`, `ALL_BUTTONS` (25) | `flydigi-proto::state` | канонические имена кнопок, hat |
| `DeviceConfig`/`LedConfig` blobs | `flydigi-proto::config` | LED steady/streamlined, кривые устройства, моторы — запись только через демона по safety-модели |
| `DaemonStatus { frames_hz, latency_p50/p95/max }` | `flystation-ipc` | статус-бар: Hz опроса, latency мс |
| `LiveState { buttons, hat, lx..rt, gyro, accel, battery, active_layer, radial_menu }` | `flystation-ipc` | живой ввод, тестер, навигация геймпадом по UI |
| `DeviceInfo { firmware, battery, connection, mac }` | `flystation-ipc` | hero-карточки устройства |
| `Request` (17 видов) | `flystation-ipc` | Ping/Status/DeviceInfo/Profile×6/Motion×2/LiveState/Led×3/DeviceBlob×2/InputEvents/OutputMute/Rumble |
| `PadModel` Xbox360 (реализован), XboxOne/DS4/SwitchPro (см. P) | `vdev`+`platform` | виртуальный пад; `output_device` профиля xinput/switch-pro/native |

## Карта: возможность → экран

| Возможность бэкенда | Статус | Экран/контрол нового UI |
|---|---|---|
| Подключение USB/BT/донгл, hotplug, переоткрытие | E (демон) | Hero «Устройство»: статус + онбординг при отсутствии; статус-бар |
| Passthrough + exclusive grab, FF-passthrough | E (демон) | Секция «Устройство»/виртуальный контроллер: тип выхода из профиля (`output_device`) |
| Ремап кнопка→кнопка/клавиша/мышь, unmap | E | «Кнопки»: рендер + инспектор + пикер (вкладки по `ActionKindChoice`) |
| Захват клавиши (keyboard/mouse events) | E | «Кнопки»/комбо: `layout_key_capture`, `keymap.rs` |
| Активаторы Start/Single/Double/Triple/Long/Release | E | «Кнопки»: редактор `ActivatorConfig` |
| Turbo 1–50 Гц (`Action::Turbo`, rate из профиля) | E | «Кнопки»: активатор Turbo со слайдером частоты |
| Toggle/Hold цели | E (`Action::Toggle`) | «Кнопки» |
| Shift-слои (Layers, MAX_LAYERS=10), jump/toggle на слой | E | «Кнопки»: табы слоёв `layer_strip`, `Action::Shift` |
| Активатор слоя: удержание кнопки | E (Shift пока зажата) | «Кнопки»: назначение Shift |
| radial-меню 2–8 секторов, выбор правым стиком | E | «Макросы»→Radial-панель + оверлей из LiveState |
| Комбо/макросы: шаги, паузы, repeat, запись с пада и клавиш (mute вывода) | E | «Макросы»: таймлайн-список шагов, запись, mute-индикатор |
| Drag-reorder шагов, random jitter ±мс на шаге | A | Таймлайн: вверх/вниз кнопками; jitter — нет поля в `ComboStep` |
| Stick deadzone inner/outer, кривые, зоны (Low/Med/High+направление) | E | «Стики»: редактор `AnalogSettings`, зоны |
| Stick as mouse / stick as WASD | E (`StickToMouseSettings` — независимые настройки левого/правого стика) / P (WASD — через зоны/комбо) | «Стики»: stick-to-mouse для выбранного стика; WASD-пресет зон |
| Mouse→stick | E | «Гироскоп и мышь» |
| Триггеры: deadzone, зоны, analog↔digital (цифровые LT/RT — кнопки) | E | «Триггеры» (панель Analog, контроль Trigger L/R) |
| Hair trigger, soft/full-pull два действия | P (зоны триггера = два действия; отдельного hair-trigger поля нет) | «Триггеры»: зоны soft/full |
| Адаптивные триггеры DualSense (Resistance/Vibration/Bow) | A | Секция скрыта capability-driven (нет DualSense backend) |
| Gyro→mouse/stick, flick stick, virtual gyro, инверсии, smoothing | E | «Гироскоп»: `MotionSettings` + advanced |
| Активация gyro: always/button-hold/button-toggle | E | «Гироскоп» |
| Активация gyro триггером / касанием тачпада | A (нет полей) | не показываем |
| Калибровка стиков (визард центр→вращение→границы) | P (Switch: SPI-калибровки читает демон; IPC/UI-пути записи нет) | «Стики»: детект дрейфа в покое + предупреждение; запись — CLI/demon |
| Детект дрейфа стика в покое | E в UI (LiveState в покое) | «Стики»: предупреждение при ненулевом покое |
| Swap L/R стиков | A (нет поля в `StickSettings`) | не показываем |
| Вибрация: общий уровень профиля, тест моторов L/R/LT/RT | E | «Вибрация»: `rumble_level` + тест-импульсы |
| HD-вибрация (Switch) | E (протокол) | «Вибрация»: пресеты через тот же тест |
| LED: steady/streamlined, цвет, яркость, скорость (safety-модель) | E (Vader V1) | «Подсветка» |
| RGB-зоны per-zone, HSV-пикер с hue-квадратом, эффекты Breathing/Wave/Reactive | P (устройство: mode+groups+units; UI: steady/streamlined + hex) | «Подсветка»: hex + пресеты-свотчи; per-zone/effects показываем по мере блоба |
| Lightbar = индикатор батареи/слоя | P (`LedConfig` данные есть; режим индикатора слоя — нет) | «Подсветка»: батарея — через steady-цвет вручную |
| Профили: список, применить, дублировать, экспорт/импорт (TOML), удаление | E | «Профили» |
| Удаление профиля с undo-тостом | E в новом UI (TOML в тосте → SaveProfile) | тост «Отменить» |
| Drag&drop файла профиля в окно | A (iced FileDropped не подписан) | Импорт полем пути (существующий путь) |
| Автопрофили по exe/пути/окну, приоритет | A (README: фаза 6b не сделана) | секция скрыта до бэкенда |
| Onboard-слоты памяти устройства 1–4 | P (есть host `slot_hotkeys` 1..4 — переключение профилей хоткеем, не память пада) | «Профили»: слоты хоткеев; запись в память устройства — нет |
| Пресеты раскладок WASD/Fighting/Platformer | E (`preset_profile` в layout) | «Кнопки»: пресеты |
| Конфликты назначений (два элемента на одно действие) | E (`find_conflicts`, inline) | «Кнопки»/«Список биндов» |
| Undo/redo черновика ≥50 (ровно 50, MAX_UNDO_STEPS) | E | Topbar Undo/Redo + Ctrl+Z/Y |
| Dirty-tracking, Apply/Save/Revert, optimistic откат | E (draft + демон валидирует; при ошибке черновик остаётся) | Apply-bar |
| Тестер ввода: кнопки+raw, Hz, latency | E (`LiveState`, `DaemonStatus`) | «Тестер» (панель Mapping): сетка кнопок, raw-координаты, запись CSV 10 с → экспорт |
| Графики gyro в тестере | P (gyro/accel есть в LiveState; график — числа + индикатор крена) | «Тестер»: raw gyro/accel |
| Прошивка устройства (firmware update) | A (нет ни протокола, ни IPC) | Hero: версия прошивки из `DeviceInfo`, кнопки обновления нет |
| Polling rate селектор 125/250/500/1000 | P: сеттера скорости стрима у Flydigi нет (частота задана подключением: донгл ~1000, провод ~500 Гц); демон умеет хост-опрос с частотой 125/250/500/1000 (прореживание потока V1/XInput, последний репорт периода) через IPC `SetPollingRate` | Настройки → «Частота опроса геймпада» (сегмент только при capability; XInput/Switch — измеренное значение + пояснение); статус-бар и hero показывают измеренный `frames_hz` и цель |
| Аппаратный режим XInput/DInput/Switch | A (режим выставляет сам пад; UI только показывает подключённый вид) | Hero: текущий вид устройства |
| Авто-сон, быстрые тумблеры устройства | P (таймер сна V4P: DInput-команда 242; гейт только Vader 4 Pro; быстрые тумблеры — вибро-глобальный только уровень профиля) | «Настройки»: карточка «Таймер сна геймпада» для Vader 4 Pro — слайдер 0–30 мин (0 = никогда), запись по отпусканию ползунка; реализовано и проверено 2026-12-26 |
| Сброс к заводским | P (CLI device-config restore; UI-кнопки нет) | «Подсветка»/диагностика текстом про CLI |
| Глобальная пауза ремапа | P (`SetOutputMute` — временный mute с защитным снятием демоном за 10 с) | Topbar-тумблер с честной подписью «Пауза вывода» + хоткей из настроек |
| Командная палитра Ctrl+K | E в новом UI (поиск по действиям оболочки) | оверлей |
| Навигация геймпадом по UI (D-pad фокус, A выбор, B назад) | E в новом UI (LiveState кнопки, фокус-индекс разделов) | все экраны |
| i18n RU/EN живьём | E для UI: оболочка, тела страниц, подсказки, трей и сообщения UI переключаются мгновенно без перезапуска; диагностические ошибки демона/валидации профиля могут оставаться на русском | Настройки → Язык |
| Тёмная/светлая тема, акцент | E тема; акцент фиксирован палитрой | Настройки |
| Трей, автозапуск приложения, поведение при закрытии, автообновления | A (автостарт есть только у сервиса-демона, не приложения) | Настройки: сервис-демон |
| Диагностика: логи, экспорт отчёта | E (хвост лога в Настройках) | «Настройки» |
| Запоминание размера/позиции окна | A (iced window settings не сохраняются) | — |
| Экран «Виртуальный контроллер» (статус драйвера, «скрыть физическое») | P: выход задаётся `output_device` профиля; exclusive grab делает демон; статуса драйвера Windows нет (Фаза 9) | «Устройство»: селектор выхода |

## Дизайн-система (реализована в `theme.rs`)

Токены в точности по промту: bg #0B0E14, surface #12161F,
surface2 #1A2029, overlay #202836, border #2A3342, border_hover #3A4658,
accent #22D3EE, accent2 #7C5CFF, success #34D399, warning #FFB020,
danger #FF4D5E, info #60A5FA, text #E8EDF5, text_dim #9AA7B8,
text_muted #5C6B7F; слои Shift1–4 #F472B6/#A78BFA/#FBBF24/#34D399.
Светлая тема — производная палитра с тёмным текстом (контраст AA).
Шрифты Inter + JetBrains Mono встроены в бинарь (`Application::font`),
моноширинный — для ms/Hz/%/hex (токен `theme::MONO`).
Скроллбары: `scrollable::Style` ширина 8, thumb=border_hover, hover=accent.
Радиусы 8/12/16, высоты контролов 32/36/40, sidebar 232, topbar 56, statusbar 28.
Breakpoints: <1200px инспектор под рендером; <900px sidebar-rail 64px.
