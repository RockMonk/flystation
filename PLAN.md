# План реализации: FlyStation (рабочее название)

Альтернатива Flydigi Space Station + reWASD для Linux на Rust, **спроектированная под
будущий порт на Windows**. Целевая система: CachyOS (Arch). Первый и основной геймпад:
**Flydigi Vader 4 Pro**, архитектура расширяема на другие устройства.
Основание: [`RESEARCH.md`](./RESEARCH.md).

**Зафиксированные решения (2026-12-01):**
- Язык: **Rust**. UI: **iced** (выбор пользователя).
- Кроссплатформенность: Linux-first, Windows-порт заложен в архитектуру (PAL).
- Расширяемость геймпадов: отдельные протокольные модули + общий `DeviceState` + декларативные описания.
- Тесты для всех критичных частей + широкое логирование (tracing) — с первой фазы.
- Лицензия: **MIT** (с 2026-12-13, этап D — самая открытая к изменению; ранее GPL-3.0-or-later), файл `LICENSE`.

**Текущий статус (2026-12-13, этап D):** фазы 0–6 и 4b выполнены и проверены на железе; аудит 2026-12-13 — этапы A–C закрыты (418 тестов). Этап D: релицензия MIT, публикация на GitHub (RockMonk/flystation), bilingual README (EN/RU) с маркировкой AI-assisted и честными статусами проверки, AppImage ранней альфы v0.1.0-alpha. PKGBUILD/AUR по-прежнему отложен (AppImage — текущий формат распространения). Фаза 4b выполнена: radial-меню настраивается в профиле, открывается удержанием кнопки, сектор выбирается правым стиком и срабатывает при отпускании кнопки. Поддержка Switch Pro Controller реализована: hidraw-протокол 0x30, USB-handshake с пропуском на Bluetooth, калибровки стиков из SPI, IMU, HD-вибрация, светодиод игрока, профили типа switch-pro и скрытие физического evdev. Кросс-стандартный вывод: output_device профиля (xinput / switch-pro) пересоздаёт виртуальный пад — uinput Xbox 360 или uhid Switch Pro с репортом 0x30, subcommand и HD-вибрацией; добавлены действия GyroToggle/GyroOn/GyroOff.
Работают passthrough, виртуальный пад, ремап, профили с горячей заменой, активаторы,
Shift-слои, слоты, комбо, зоны, gyro→mouse/stick, flick stick, stick→mouse,
mouse→stick, конфигурация устройства (LED, кривые стиков, backup/restore) и GUI на
iced (профили, раскладка, стики/триггеры, гиро, подсветка, комбо, настройки).
Аудит 2026-12-04 (P1–P3) выполнен; аудит 2026-12-06: этапы 1 (P0) и 2 (P1) закрыты,
этап 3 (P2 и документация) выполняется. Автоматическая проверка: 262 теста,
clippy -D warnings чисто (подробности — FIXES.txt).
**UI 2.0 (фаза 6c)**: концепт утверждён (docs/UI_CONCEPT.md), этапы 6c.1–6c.3
выполнены + частично 6c.4/6c.5 — 5 разделов вместо 8 вкладок, маппинг-воркспейс
(векторный пад + контекстный инспектор с прогрессивным раскрытием), шалфейная
тема, явное «Применить», LED-редактор со свотчами.
Дальше по 6c: превью LED на рисунке, пресеты профилей, онбординг, полировка.
Затем фаза 7 (упаковка и релиз Linux v0.1 — сразу с новым UI); Switch Pro как
физическое устройство реализован (2026-12-09), DS4/DualSense — фаза **8a**
(generic-драйверы + SVG-рисунки), другие
Flydigi — фаза 8; виртуальные DS4/Switch/DualSense через uhid — отдельная задача
ядра (селектор выхода в UI). Windows-бэкенд пока заглушка с явными ошибками,
IPC — Unix-сокеты; named pipes и ViGEm — фаза 9.
Radial menu (4b) выполнен; per-app профили и tray — в 6b.

---

## 1. Видение и границы

**Что строим:** демон + CLI + GUI (iced), которые:
1. читают Vader 4 Pro полностью (все кнопки incl. M1–M4/C/Z, стики, триггеры, gyro, accel);
2. создают виртуальные устройства (геймпад Xbox/DS4/Switch-типа, клавиатура, мышь) и
   мапят ввод по профилям с уровнями reWASD (активаторы, Shift-слои, комбо, зоны, кривые, gyro-aim);
3. конфигурируют само устройство (кривые/deadzone, LED, вибрация, макросы, триггеры) —
   паритет со Space Station;
4. работают без root (udev-правила), как systemd user service; на Windows — через
   ViGEmBus/HidHide (Фаза 9).

**Что НЕ входит в MVP:** мобильное приложение, группировка 4 устройств, консольный
бриджинг, аналоговые клавиатуры, оверлей-прицел, другие геймпады (Фаза 8), Windows-порт (Фаза 9).

**Принципы:**
- **Кроссплатформенность по дизайну:** ядро (`flydigi-proto`, `input-engine`, `vdev`,
  профили) не содержит ОС-зависимостей. Всё ОС-специфичное — за trait-ами крейта
  `platform` (PAL), реализации через `cfg(target_os)`. CI собирает Linux **и Windows**
  с первого дня.
- **Расширяемость устройств:** новый геймпад = протокольный модуль (`v1`/`switch`/
  `xinput` или новый) + декларативное TOML-описание + per-model калибровка; сессии
  демона переиспользуют общий слой обработки кадра. Протокольный слой не привязан к Flydigi.
- **Тесты:** парсер — на fixtures; движок — на виртуальных часах (`Clock` trait);
  аналог — property-тесты (proptest); интеграция — mock I/O + loopback; железо — чек-листы.
- **Логирование:** tracing повсюду; per-module EnvFilter; stderr + ротация файлов;
  hex-дампы протокола на `trace` (feature-gated); метрики латентности. Горячий путь
  (1000 Гц) логируется только на `trace`, выключенном по умолчанию.
- Ядро не зависит от UI; UI (iced) — тонкий IPC-клиент.
- Каждое утверждение о протоколе верифицируется на железе.
- Запись конфигов на устройство — только с бэкапом, read-back и подтверждением.
- Цель латентности: добавленная задержка < 1 мс.

---

## 2. Архитектура

### Cargo workspace

```
flystation/
├── Cargo.toml               # workspace + общие зависимости (версии зафиксированы)
├── rust-toolchain.toml      # stable + rustfmt/clippy
├── crates/
│   ├── flydigi-proto/       # протокольный слой (кроссплатформенный): discovery (hidapi),
│   │   │                    # нормализованное состояние, протоколы V1/Switch/XInput
│   │   ├── src/
│   │   │   ├── state.rs         # DeviceState, Buttons (bitflags), Hat
│   │   │   ├── discovery.rs     # hidapi-энумерация, фильтр Flydigi VID/PID
│   │   │   ├── v1.rs            # «старый диалект»: константы, парсер, команды info/rumble
│   │   │   ├── switch.rs        # Nintendo Switch Pro: 0x30, subcommands, калибровки
│   │   │   └── xinput.rs        # evdev XInput: оси, кнопки, hat
│   │   └── tests/fixtures/      # дампы реальных репортов (Фаза 0)
│   ├── input-engine/        # движок маппинга — ЧИСТАЯ логика, без ОС и I/O
│   │   ├── profile.rs           # serde/TOML модель профиля
│   │   ├── clock.rs             # trait Clock + SystemClock + VirtualClock (тесты)
│   │   ├── activators.rs        # single/double/triple/long/start/release/toggle/turbo
│   │   ├── layers.rs            # Shift-слои, шорткаты, слоты
│   │   ├── combos.rs            # макросы с паузами/вибро/breaks
│   │   ├── analog.rs            # deadzones, кривые, зоны
│   │   ├── gyro.rs              # gyro→mouse/stick, flick stick, virtual gyro
│   │   ├── stick_mouse.rs       # stick→mouse, mouse→stick
│   │   └── engine.rs            # сборка кадра: слои → активаторы → зоны → gyro → выход
│   ├── vdev/                # кроссплатформенные модели виртуальных устройств
│   │   └── (xbox/ds4/switch layouts, оси/кнопки, HID-дескрипторы)
│   ├── platform/            # PAL: trait-ы + cfg-реализации
│   │   ├── lib.rs               # trait-ы HidDevice/OutputBackend/HotplugMonitor/ForegroundApp
│   │   ├── linux.rs             # hidraw/evdev/uinput/udev, физ. мышь, метрики (cfg linux)
│   │   └── windows.rs           # ViGEm/SendInput/HidHide/WM_DEVICECHANGE (cfg windows, фаза 9)
│   ├── flystationd/         # демон: hotplug, grab, скрытие физ. устройства,
│   │   ├── main.rs              # сессия, горячий путь движка
│   │   ├── ipc.rs               # IPC-сервер (Unix socket), SharedState, слоты
│   │   └── logging.rs           # tracing init: stderr + rolling file + EnvFilter
│   ├── flystation-ipc/      # общие типы запросов/ответов демон ↔ CLI/UI
│   ├── flystation-cli/      # CLI (clap): info, status, dump, apply, rumble, led, logs
│   └── flystation-ui/       # GUI на iced: Elm (Message/Update/View), IPC-клиент,
│                            # canvas-визуализатор, tray (tray-icon)
├── contrib/                 # udev-правила, systemd unit, environment.d (Linux);
│                            # позже: Windows installer (ViGEmBus/HidHide)
├── packaging/               # PKGBUILD (AUR); позже: Windows MSIX/NSIS
├── .github/workflows/ci.yml # матрица ubuntu + windows: fmt/clippy/test
└── docs/PROTOCOL-V4P.md     # верифицированный протокол (результат Фазы 0)
```

### Поток данных

```
Vader 4 Pro (DInput, 04b4:2412, iface 2, 1000 Гц)
   │ hidapi read (кроссплатформенно)
   ▼
flydigi-proto: v1/switch/xinput.parse_input → DeviceState {buttons, sticks, triggers, gyro, accel, hat}
   │ (+ командный канал: 0xEC info, 0x0F rumble, config-блобы)
   ▼
input-engine: профиль → слои → активаторы (Clock) → комбо/кривые/зоны/gyro
   │ OutputEvent (pad axes/buttons, key events, mouse motion)
   ▼
platform::output (PAL):
   Linux  → uinput (evdev) / uhid (DS4/Switch для Steam gyro)
   Windows→ ViGEmBus (vigem-client) / SendInput
   ▼
Игры / Steam / SDL
   ▲
   └── FF/rumble → feedback → команда 0x0F → физический пад
```

Физическое устройство скрывается от SDL/Steam: Linux — exclusive grab + environment.d
ignore-hints; Windows — HidHide. Двойного ввода нет.

### Расширяемость геймпадов

- Протоколы — отдельные модули (`v1`, `switch`, `xinput`); discovery выбирает
  устройство по VID/PID (+ usage page `0xFFA0` для vendor-интерфейса V1).
- Демон держит по сессии на источник кадров (hidraw V1, hidraw Switch, evdev
  XInput); общий слой кадра — макросы, live-состояние, вибрация, метрики.
- Declarative TOML-описания (как padctl) для раскладки кнопок/осей — позволяют
  добавлять варианты устройства без кода; Rust-драйвер — для протокольной логики.
- `Capabilities` (какие кнопки/сенсоры есть) → UI и движок адаптируются автоматически.
- Per-model калибровка (масштабы IMU) хранится отдельно от кода.
- Протокольные поколения V1/V2 — общие модули; новый пад того же поколения
  переиспользует парсер, отличаясь картой/масштабами.

### IPC (демон ↔ UI/CLI)

- Реализован на Linux через `std::os::unix::net::{UnixListener, UnixStream}`: сокет в `XDG_RUNTIME_DIR`, один запрос на соединение.
- Формат — newline-delimited JSON (serde), не JSON-RPC: запросы `Ping`, `Status`, `ApplyProfile`, `ListProfiles`, `SaveProfile`, `Rumble`, LED/device-config операции и др.; общий лимит запроса — `flystation_ipc::MAX_REQUEST_BYTES`.
- Демон ограничивает число одновременных соединений и проверяет peer uid через `SO_PEERCRED`.
- UI (iced) — тонкий клиент: синхронные IPC-вызовы выполняются через `spawn_blocking`, состояние обновляется подписками и поллингом.
- Windows named pipes пока не реализованы; это часть фазы 9, а не уже заложенная зависимость.

### Логирование

- `tracing` spans/события во всех крейтах; таргеты по модулям.
- `tracing-subscriber` EnvFilter: `RUST_LOG` / конфиг (напр. `flydigi_proto=trace,input_engine=debug`).
- `tracing-appender`: ротация файлов в `dirs::state_dir()/flystation/logs` + stderr.
- `trace`-уровень: hex-дампы репортов и команд (feature `protocol-trace`, off по умолчанию).
- Метрики: латентность (timestamp репорта → событие вывода), частота опроса, потери.
- CLI `flystation logs`, позже — просмотр логов в UI.

### Профили (TOML, формат реализован в фазах 3–4)

```toml
name = "Shooter — gyro aim"
device = "vader4pro"

[[layers]]
name = "base"
[layers.map]
A  = { type = "button", code = "BTN_SOUTH" }
M1 = { type = "key", code = "KEY_LEFTSHIFT" }
M2 = { type = "turbo", code = "BTN_SOUTH", rate_hz = 10 }
M4 = { type = "shift", layer = "aim" }

[[layers]]
name = "aim"
[layers.map]
# gyro/зоны/кривые добавляются в Фазах 3–4
```

---

## 3. Фазы

Оценки — ориентир при неполной занятости. Каждая фаза заканчивается проверяемым
результатом. Геймпад у пользователя есть — hardware-тесты по чек-листам.
**Тесты и логирование добавляются в каждой фазе, не отдельной фазой.**

### Фаза 0 — Верификация протокола на железе (1–2 недели) ✅ Выполнено 2026-12-01

Цель: превратить ⚠️ из RESEARCH.md в ✅, получить fixtures.

1. Подключить V4P во всех режимах (провод DInput, донгл DInput, XInput, BT);
   снять `lsusb`, дескрипторы (`/sys/bus/hid/devices/*/report_descriptor`),
   проверить `37d7:3001` и поведение BT.
2. Использовать каркасный sniffer (`flystation dump` / example) для дампа репортов.
3. **Проверить карту кнопок** (SDL vs padctl): каждая кнопка → байт/бит → `docs/PROTOCOL-V4P.md`.
4. Ответ `0xEC`: DeviceType (ожидаем 85/91/105), fw, батарея, connection.
5. **Измерить масштабы gyro/accel** (методика apex4-linux); проверить знаки осей.
6. Проверить вибрацию `0x0F` (оба мотора + триггеры).
7. Fixtures: покой, все кнопки по одной, полные отклонения, вращения → `tests/fixtures/`.

**Готово, когда:** `PROTOCOL-V4P.md` с проверенной картой + масштабами; sniffer
декодирует живой ввод; fixtures в репо; unit-тесты парсера на fixtures зелёные.

### Фаза 1 — Библиотека устройства `flydigi-proto` (1–2 недели) ✅ Выполнено

- Discovery (hidapi, кроссплатформенно): поиск по VID/PID + usage page `0xFFA0`.
- Парсер V1 (по проверенной карте) → `DeviceState`; общий протокольный слой.
- Команды: info (батарея/fw/MAC/connection), dongle version, rumble.
- Чтение config-блобов (235/234/231/229/51 — формат по flydigictl `dinput/` + дампы;
  сначала **только чтение**).
- Trait `DeviceIo` (hidapi-реализация + mock).
- **Логирование**: tracing в парсере/командах; `protocol-trace` hex-дампы.
- **Тесты**: unit на fixtures; интеграция с железом.
- CLI: `flystation info`, `dump`, `rumble`.

**Готово, когда:** `info` показывает модель/fw/батарею/режим; `dump` — полный живой
ввод; тесты зелёные на Linux **и Windows** (CI).

### Фаза 2 — Passthrough + виртуальный пад (1–2 недели) → **M1** ✅ Выполнено 2026-12-02

- PAL `platform::linux`: uinput-пад (evdev), grab hidraw, udev-hotplug.
- Демон: скрытие физ. устройства (environment.d ignore-hints; udev-отвязка xpad
  для конкретного интерфейса, не глобально).
- `vdev`: Xbox-подобная раскладка; все кнопки (M1–M4 → BTN_TRIGGER_HAPPY1..4, C/Z → доп. коды).
- FF-passthrough: rumble из игры → `0x0F` (auto-stop watchdog).
- Переподключение/сон/смена режима без падения.
- **Тесты**: loopback (создали uinput → прочитали через evdev → сверили); латентность < 1 мс.
- **Логирование**: hotplug-события, grab, ошибки; метрика латентности.

**Готово, когда:** игра/Steam видит виртуальный пад со ВСЕМИ кнопками, вибрация
работает, двойного ввода нет, демон переживает hotplug. (Windows-бэкенд — заглушка, CI зелёный.)

### Фаза 3 — Базовый ремап + профили (2–3 недели) → **M2: reWASD Basic** ✅ Выполнено 2026-12-02

- [x] `input-engine`: кнопка→кнопка/клавиша/мышь, mute, swap.
- [x] Профили TOML (serde), `flystation apply`, hot-reload.
- [x] Deadzones + кривые стиков/триггеров.
- [x] Turbo и Toggle.
- [x] PAL: виртуальные клавиатура/мышь (uinput).
- [x] **Тесты**: profile roundtrip, кривые (proptest), turbo/toggle на VirtualClock; всего `cargo test --workspace` — 49 passed, fmt и clippy `-D warnings` зелёные.
- [x] Живая проверка на Vader 4 Pro: M1 → KEY_R, M3 → BTN_LEFT, M4 → BTN_RIGHT; горячая смена профиля без перезапуска демона.

**Готово, когда:** произвольный ремап работает в игре, профиль применяется на лету. — Выполнено: ремап проверен на живых устройствах evdev, профиль применяется на лету.

### Фаза 4 — Продвинутый движок (3–6 недель) → **M3: reWASD Advanced** ✅ Выполнено 2026-12-02

- [x] Активаторы: single/double/triple/long/start/release, настраиваемые времена; turbo/toggle.
- [x] Shift-слои (до 10), шорткаты 2–4 кнопки, 4 слота с хоткеями.
- [x] Комбо/макросы: press/release/pause/rumble/break, циклы.
- [x] Зоны стиков/триггеров (до 3 маппингов).
- [x] Gyro→mouse/stick: чувствительность per-axis, deadzone, smoothing, активация, flick stick;
  virtual gyro.
- [x] Stick→mouse, mouse→stick.
- [x] Radial menu — выполнен в фазе 4b.
- [x] **Тесты**: активаторы/слои/комбо на VirtualClock (детерминированное время); gyro-математика.
- [x] Живая проверка на Vader 4 Pro: тесты 1–10 (passthrough, Double, Shift-слой, комбо, зоны,
  gyro-aim, flick stick, слоты, stick→mouse, mouse→stick).

**Готово, когда:** сценарии уровня reWASD работают и покрыты тестами. — Выполнено: все пункты
реализованы и покрыты тестами (`cargo test --workspace` — 96 passed, fmt и clippy `-D warnings`
чисты). Живые тесты пройдены, по их итогам исправлены три бага (удержание кнопок зон,
выбор физической мыши, loopback-тест при запущенном демоне). Подробности — в `FIXES.txt`.

### Фаза 4b — Radial menu (оверлей) ✅ Выполнено 2026-12-09

- Меню настраивается в профиле (`radial_menus`, 2–8 секторов), кнопка назначается
  действием Radial в редакторе кнопок; редактор меню — панель Radial в маппинге.
- Меню открыто, пока зажата кнопка-источник; сектор выбирается правым стиком
  (сектор 0 — вверх, далее по часовой стрелке, мёртвая зона 0.5). При отпускании
  кнопки действие сектора срабатывает импульсом 80 мс (клавиша, кнопка пада или
  кнопка мыши) либо запускает макрос.
- Открытое меню и выбранный сектор передаются демоном в UI (`RadialLive`) и
  показываются колесом в окне FlyStation. Отдельное layer-shell окно поверх игры
  и выбор мышью не реализованы; показ в окне приложения ввод в игре не перехватывает.
- **Готово:** меню вызывается из профиля, выбор сектора эмулирует настроенное действие.


### Фаза 5 — Конфигурация устройства (2–4 недели) → **M4: Space Station parity** ✅ Выполнено 2026-12-03

- [x] Формат config-блобов (LED, JoyMapping/Curve, TriggerMapping; общий разбор
  KeyMapping/MotionMapping/Macro/Motor из flydigictl beans.go).
- [x] **Safety-модель записи**: бэкап → модификация → staged chunked write →
  read-back → сравнение → проверяемый rollback.
- [x] CLI: `led show/steady/streamlined`, `stick-curve show/set`,
  `device-config backup/restore`.
- [x] **Тесты**: бэкап/запись/read-back/rollback на mock и на железе.
- [x] **Логирование**: каждая запись конфигов — аудит-событие.
- [x] Живая проверка: LED FF0000 применён и подтверждён read-back; restore вернул
  mode 6; повторный backup побитово совпал с исходным; stick-curve без изменений.

**Готово, когда:** LED и кривые настраиваются на устройстве, переживают
переподключение; бэкап/восстановление работает. — Выполнено. Device-side макросы
и моторы в GUI не выносились: это отдельное расширение поверх того же safety-слоя.

### Фаза 6 — GUI на iced (3–6 недель) ✅ Выполнено 2026-12-04

> Статус: 6.0–6.7 реализованы (каркас, профили, раскладка, стики/триггеры/гиро,
> подсветка и конфиг устройства, комбо, диагностика и настройки приложения,
> полировка и живой прогон). Per-app автопрофили и tray — 6b.

- **iced** (версия зафиксирована в workspace): Elm-архитектура, `Subscription` для
  IPC-стрима состояния, `canvas` для визуализации пада и редактора кривых.
- Экраны:
  1. **Устройство**: live-визуализация (кнопки/стики/триггеры/gyro), батарея, fw, режим; тест вибро.
  2. **Маппинг**: «кликни кнопку → назначь действие», активаторы, слои, комбо-редактор,
     графический редактор кривых, gyro-настройки.
  3. **Профили**: менеджер, импорт/экспорт, per-app привязки.
  4. **Устройство (Space Station)**: LED-редактор, кривые, макросы.
  5. Tray (`tray-icon`) + быстрые переключения профилей.
- Per-app автопрофили: PAL `foreground` (Linux: /proc + Wayland portals; Windows: GetForegroundWindow).
- **Тесты**: update-логика UI (чистые функции Message→State), IPC-клиент на mock.

**Готово, когда:** полный цикл «создал профиль мышкой → применил → играю» без CLI;
UI собирается и работает на Linux (Windows-сборка в CI). — Выполнено: живой прогон
6.7 на Vader 4 Pro подтверждён пользователем; LED, раскладка, запись клавиши, комбо,
X/Y и навигация проверены. Tray-иконка не входила в обязательный результат и
осталась в 6b.

### Фаза 7 — Упаковка и полировка Linux (1–2 недели)

- PKGBUILD (AUR), systemd user service, udev-правила, environment.d.
- Документация: README, PROTOCOL-V4P.md, руководство по профилям, troubleshooting.
- Стабильность: fuzz парсера, тесты hotplug/сна, логирование (tracing).
- Релиз **v0.1 (Linux)**.

### Фаза 8 — Расширение устройств (опционально)

- Исследование сторонних падов и оценка без железа: `docs/DEVICE_SUPPORT_RESEARCH.md`.
- **8a (первый шаг):** общий evdev-backend + Sony DualShock 4 / DualSense через
  `hid-playstation` (ядро уже разбирает USB/BT, калибровки, тачпад, гироскоп);
  профили `dualshock4` / `dualsense`, нормализация 0..255, подписи кнопок.
- XInput-совместимые 8BitDo/GameSir в стандартном режиме — автоопределение и
  документация; vendor/DInput-режимы — только при наличии тестеров.
- Старый диалект Flydigi: Vader 3 Pro, Apex 3/4, Direwolf 3/4 (framing общий;
  масштабы gyro/accel per-model, определение по device type 0xEC).
- Новое поколение V2: Apex 5/6, Vader 5 Pro (openflydigi PROTOCOL.md: acquire/heartbeat,
  unnumbered reports) — после появления живого устройства.
- Библиотека community-профилей, оверлей-прицел, группировка устройств.
- Каждый новый пад — через протокольный модуль + TOML + калибровку (без правок ядра).
- Статусы поддержки в документации/UI: `experimental` → `community-tested` → `verified`;
  без живого тестера выше `experimental` не поднимать.

### Фаза 9 — Порт на Windows (после Linux v0.1)

- PAL `platform::windows`: ViGEmBus (vigem-client) для виртуальных падов, SendInput
  для kbd/mouse, HidHide для скрытия физ. устройства, WM_DEVICECHANGE hotplug,
  GetForegroundWindow для per-app профилей.
- IPC: named pipes нужно реализовать в IPC-транспорте; текущий транспорт — Unix-сокеты.
- Автозапуск: Windows service / Run key; пути через dirs (%APPDATA%).
- Installer (MSIX/NSIS) с установкой ViGEmBus/HidHide; документация.
- **Тесты**: те же unit/integration для общего ядра + Windows loopback после появления backend; CI windows проверяет сборку и тесты, но Windows backend пока заглушка с явными ошибками.
- Релиз **v0.2 (Linux + Windows)**.

> Благодаря PAL и общему ядру порт сводится к реализации `platform::windows`, IPC-транспорта и упаковки; движок, профили и UI переиспользуются без переписывания ядра.

---

## 4. Матрица «фича reWASD → фаза»

| Фича reWASD | Фаза | Приоритет |
|---|---|---|
| Ремап пад→кнопки/клавиши/мышь | 3 | MVP |
| Виртуальный Xbox-пад | 2 | MVP |
| Виртуальные DS4/Switch Pro (gyro в Steam) | 2/4 | MVP/Adv |
| Deadzones, кривые отклика | 3 | MVP |
| Turbo, Toggle | 3 | MVP |
| Активаторы (double/triple/long/start/release) | 4 | Adv |
| Shift-слои (до 10), шорткаты 2–4 кнопок | 4 | Adv |
| 4 слота + хоткеи | 4 | Adv |
| Комбо с паузами/вибро/breaks | 4 | Adv |
| Зоны стиков/триггеров (до 3) | 4 | Adv |
| Gyro→mouse/stick, virtual gyro | 4 | Adv |
| Stick→mouse, mouse→stick | 4 | Adv |
| Radial menu | 4b/6 | Adv |
| Per-app автопрофили | 6 | Adv |
| Community configs | 8 | Later |
| Вибрация: настройка/тест | 5 | MVP |
| LED/подсветка (Space Station) | 5 | MVP |
| Конфиги на устройстве | 5 | MVP |
| Батарея в трее | 6 | MVP |
| Kbd/mouse→virtual pad | 4/8 | Adv |
| Группировка устройств, mobile app, crosshair | 8+ | Later |

---

## 5. Тестирование и верификация

- **Unit**: парсер на fixtures (каждая кнопка/ось/gyro); движок на `VirtualClock`
  (активаторы, комбо, слои); кривые/зоны — proptest.
- **Integration**: mock `DeviceIo` → движок → PAL output loopback (Linux: uinput/uhid →
  evdev; Windows: ViGEm test sink).
- **Hardware-чек-листы** (пользователь с падом): каждая кнопка в каждом режиме; gyro
  (знаки/масштабы); вибро (оба мотора + триггеры); hotplug; сон; смена режимов; BT.
- **Латентность**: timestamp физ. репорт → событие вывода; цель < 1 мс.
- **Совместимость**: Steam (Input on/off), SDL-игры, нативные evdev-игры, gamepad tester;
  отсутствие двойного ввода.
- **Безопасность записи**: бэкап→запись→read-back→rollback (mock → железо).
- **CI**: GitHub Actions, матрица ubuntu + windows: `fmt --check`, `clippy -D warnings`,
  `test --workspace` — с первого дня.

---

## 6. Риски → mitigations (подробно в RESEARCH.md §6)

| Риск | Mitigation |
|---|---|
| Карта кнопок SDL vs padctl расходится | Фаза 0: проверка каждой кнопки до написания парсера |
| Масштабы IMU неизвестны/SDL врёт | Фаза 0: измерение по методике apex4-linux; калибровка в профиле |
| Формат config-блобов не ясен | Только чтение сначала; запись после RE + safety-модель; бэкапы |
| xpad/двойной ввод/Steam | grab + ignore-hints + udev-отвязка интерфейса; тесты со Steam |
| BT без vendor-интерфейса | Детект режима → честное ограничение + предупреждение в UI |
| Wayland-оверлеи/автопрофили | layer-shell; fallback по процессам |
| Античиты | Документация; не позиционировать как обход |
| Прошивка меняет поведение | fw в identity; fixtures per-fw; логи |
| **iced 0.x API churn** | Фиксируем версию в workspace; обновляем осознанно; UI изолирован от ядра |
| **Windows-порт растянется** | PAL + общее ядро + CI windows; порт = Фаза 9: `platform::windows`, IPC-транспорт и упаковка, не переписывание ядра |

---

## 7. Структура проекта (состояние после фазы 6)

Cargo workspace: крейты `flydigi-proto`, `input-engine`, `vdev`, `platform`,
`flystationd`, `flystation-cli`, `flystation-ui` (iced), `flystation-ipc`.
Реализовано:
- `DeviceState`/`Buttons`/`Hat`, протоколы V1/Switch/XInput, hidapi-discovery.
- Парсер V1 (кнопки, стики, триггеры, gyro), команды info/rumble/dongle version.
- PAL: Linux hidraw/evdev/uinput/udev-hotplug, физическая мышь, метрики латентности;
  Windows — заглушка (фаза 9).
- Движок: профили, активаторы, слои/шорткаты/слоты, комбо, зоны, кривые,
  gyro→mouse/stick, flick stick, stick→mouse, mouse→stick; `Clock`/`VirtualClock`.
- Демон: hotplug, grab, профиль-менеджер, IPC (Unix socket), FF-passthrough с watchdog,
  safety-запись конфигов устройства (бэкап → запись → read-back → проверяемый откат).
- CLI (clap): `info`, `status`, `dump`, `buttons`, `gyro`, `passthrough`, `fftest`,
  `apply`, `profiles`, `current-profile`, `rumble`, `led`, `stick-curve`,
  `device-config backup/restore`, `logs`.
- UI (iced): обзор, профили, раскладка с записью клавиши, стики/триггеры, гиро и мышь,
  подсветка и конфиг устройства, комбо, настройки, диагностика и логи.
- CI (ubuntu + windows), rust-toolchain, udev/systemd/environment.d в `contrib/`,
  `.desktop`-файл GUI.


Команды:
```bash
cargo build --workspace      # сборка (включая iced UI)
cargo test --workspace       # тесты
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p flystationd     # демон
cargo run -p flystation-cli -- status   # состояние демона и метрики
cargo run -p flystation-cli -- apply profiles/advanced.toml
cargo run -p flystation-ui   # окно iced
RUST_LOG=flydigi_proto=trace cargo run -p flystation-cli -- info
```

## 8. Ближайшие шаги (обновлено 2026-12-15, аудит HEAD 859a16c)

Аудит 2026-12-13 (этапы A–D) закрыт: P1/P2/P3 исправлены, `app.rs` разбит на
`app/*`, retention/backoff/recovery-модель, тесты CLI/IPC, релицензия MIT,
публикация github.com/RockMonk/flystation, тег **v0.1.0-alpha** + AppImage.
419 тестов, clippy/fmt чистые, CI (ubuntu+windows+audit+deny) зелёный.

**Паттерны вибрации (фича владельца, 2026-12-15/16) — реализована, этапы 1–5:**
модель `RumblePattern` + движок (привязка поверх маппинга кнопки, режимы
while_held/toggle, стоп по отпусканию, цикл), глобальная библиотека между
профилями (демон + IPC), UI-конструктор «Паттерны вибрации», оверлей «Вибрация
при нажатии» в инспекторе кнопки, превью «Прослушать»/«Стоп» (цикл до Стоп).
Бэкенд проверен на железе (Vader 4 Pro: зацикленная отдача на RT, стоп по
отпусканию). 436 тестов. Docs: PROFILES.md, пример `profiles/fps.toml`.
Осталось (этап 6): живая проверка полного UI-цикла владельцем.

1. **Вибро Vader 2 — ИСПРАВЛЕНО и проверено на железе (2026-12-15).** Корень:
   моторы V1 авто-останавливаются — одиночная команда `0x0F` даёт короткий импульс
   при любой силе/длительности. Фикс: демон освежает команду каждые 50 мс, пока
   вибрация активна (`rumble_refresh_due`, по образцу Switch); CLI direct-путь тоже.
   Лимиты моторов max→255 дают полный диапазон силы. Владелец подтвердил: сильная
   непрерывная вибрация, сила и длительность регулируются. 420 тестов.
2. **Ре-релиз — ВЫПОЛНЕН (2026-12-16).** Тег **v0.1.1-alpha** опубликован:
   AppImage `FlyStation-0.1.1-alpha-x86_64.AppImage` (GUI+демон+CLI),
   воспроизводимая сборка `packaging/build-appimage.sh`. Вошли: паттерны
   вибрации, фикс вибро Vader 2, фикс назначения библиотечного паттерна,
   EN-документация (.en.md) и EN-комментарии кода. Release-notes EN+RU.
   Следующий фронтир — Windows-порт (см. docs/NEXT_STEPS.md).
3. **Фаза 7, остаток.** PKGBUILD/AUR — **разблокирован** (апстрим теперь есть:
   RockMonk/flystation); systemd user service и udev/environment.d уже в
   `contrib/` + установка из UI. Живые тесты hotplug/сна на железе.
4. **Живые проверки за владельцем (подъём статусов выше experimental).**
   Native-режим: установка помощника (`sudo install … contrib/helper + sudoers`,
   группа `flystation`) + bind/unbind на железе; Vader 2 LED на 125/250/500 Гц;
   Apex 4 / Vader 3 Pro / Sony DS4/DualSense — ждут тестеров (железа нет).
   Streamlined LED на V2 и калибровка масштаба gyro V2 (2.0 °/с/LSB — оценка).
5. **Фаза 6b (по запросу):** per-app автопрофили (foreground-app трекинг) и tray.
6. **Фаза 8:** 8BitDo/GameSir XInput-автоопределение; V2-поколение Flydigi
   (Apex 5/6, Vader 5 Pro — другой протокол, нужно живое устройство);
   библиотека community-профилей, оверлей-прицел. Виртуальные DS4/Switch/
   DualSense через uhid — селектор выхода в UI (частично есть switch-pro).
7. **Фаза 9:** порт на Windows (ViGEmBus/SendInput/HidHide, named pipes,
   installer), релиз v0.2. PAL-заглушка уже компилируется на Windows.

**Мелкие долги (не блокируют):** V1-парсер не моделирует лимиты моторов
(145..154 в `macro_tail`) — редактирование через UI/CLI недоступно, фикс был
raw-патчем; CLI `led steady/streamlined` для V1 читает LED-блоб сначала (не
работает на V2, UI-путь рабочий); radial-сектор по сырому стику (документировано).


**Рабочее название** `flystation` — можно поменять до первого релиза.