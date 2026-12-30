# Архитектура FlyStation

Дата: 2026-12-13; обновлено после этапов A–C аудита 2026-12-13 и работы по
Vader 2 (вибро/конфиг, 2026-12-13/14) — 8 крейтов, 419 тестов.

FlyStation — нативная Linux-альтернатива Flydigi Space Station + reWASD: демон читает
физический геймпад, применяет профиль маппинга (кнопки → клавиши/мышь/другие кнопки,
слои, активаторы, зоны стиков, комбо-макросы, gyro → мышь/стик, radial-меню) и отдаёт
результат играм через виртуальные устройства. Конфигурация самого геймпада (подсветка,
кривые стиков) записывается обратно в устройство по протоколу Flydigi с safety-моделью
«бэкап → запись → read-back → откат».

---

## 1. Состав workspace

```
crates/
├── flydigi-proto/     4 164 строк — протоколы устройств, чистый парсинг без I/O
├── input-engine/      8 003 строки — движок маппинга, чистая логика без I/O
├── platform/          2 906 строк — PAL: всё ОС-специфичное (uinput/uhid/evdev/hidraw)
├── flystationd/       4 877 строк — демон: сессии устройств, IPC-сервер, запись конфига
├── flystation-ipc/    1 082 строки — общий протокол IPC (типы + Unix-сокет клиент)
├── flystation-cli/    1 613 строк — CLI поверх IPC (+ автономный passthrough/fftest)
├── flystation-ui/    19 461 строка — GUI на iced
└── vdev/                150 строк — канонические списки кодов клавиш/кнопок мыши
```

Зависимости направлены строго вниз: `flydigi-proto`, `input-engine`, `vdev` не знают
об ОС; `platform` знает об ОС, но не о демоне; `flystationd` связывает всё;
`flystation-ui`/`flystation-cli` общаются с демоном только через `flystation-ipc`.
Ядро (`input-engine`) и парсеры (`flydigi-proto`) полностью детерминированы: время
передаётся явно (`now_ms`, `dt_ms`), тесты идут на `VirtualClock`.

### Крейты и модули

**flydigi-proto** — протоколы и состояние:
- `state.rs` — `DeviceState` (кнопки-битфлаги `Buttons`, hat, стики i16, триггеры u8,
  gyro/accel f32), `Hat`, конверсии hat↔кнопки.
- `v1.rs` — протокол Flydigi V1 (Vader 4 Pro/2/2 Pro, Apex 4, Vader 3 Pro):
  vendor-репорт `0x04` (~1000 Гц донгл / ~500 Гц провод), per-model разбор кнопок и
  сенсоров (`V1Model`, определение по device info `0xEC`), упакованный 12-битный gyro
  Vader 2, запросы конфига/LED, `parse_device_info` (батарея, прошивка, MAC).
- `config.rs` — основной конфиг-блоб (команда 235/234) и LED-блоб (229/231):
  `ConfigReader` (сборка блоба из пакетов слиянием повторов, таймауты, resync),
  `ConfigWriter`/`build_write_parcels`, `parse_config`/`serialize_config`,
  `parse_config_v1`/`serialize_config_v1`, `parse_led_config`, патчи Basic LED.
- `switch.rs` — Switch Pro Controller: репорт `0x30`, USB-handshake, subcommand-ответы,
  SPI-калибровки стиков, IMU, HD-вибрация, светодиод игрока.
- `xinput.rs` — evdev-раскладка xpad (XInput-донгл Vader 4 Pro `045e:028e` и generic
  XInput-пады): накопительное состояние из событий evdev.
- `sony.rs` — DualShock 4 / DualSense / DualSense Edge через evdev `hid-playstation`:
  стандартная раскладка кнопок, нормализация осей по AbsInfo, Motion Sensors
  (gyro 1/1024 °/с, accel 1/8192 g), цифровые LT/RT из аналогового порога.
- `discovery.rs` — поиск устройств по VID/PID (hidraw и evdev), список поддерживаемых.

**input-engine** — движок маппинга:
- `profile.rs` — модель профиля (TOML, serde, `deny_unknown_fields`), `validate()`,
  миграции legacy-полей, канонизация имён кнопок, `profile_matches_connected`,
  `default_for_connected_kind`, radial-меню, `ActivatorBinding`, слоты, шорткаты.
- `engine.rs` — кадр `process_with_dt(input, now_ms, dt_ms) -> OutputFrame`:
  слои/Shift-цепочки, активаторы (single/double/triple/long/start/release) и
  дополнительные привязки активаторов, зоны стиков/триггеров, комбо-плееры,
  radial-меню, gyro-процессор, stick↔mouse, владельцы удержанных кодов
  (`Owner::{Layer(idx), Zone, Combo, Radial, Binding}`), упорядоченные события
  press/release, `release_held()`/`set_profile() -> ReleaseBatch`.
- `activators.rs`, `layers.rs`, `combos.rs`, `analog.rs` (кривые, deadzone, зоны),
  `gyro.rs` (gyro → мышь/стик, активация Always/Hold/Toggle, санитайз float),
  `stick_mouse.rs` (независимые настройки левого/правого стика, mouse → stick с decay),
  `radial.rs` (сектор по углу стика), `clock.rs` (`Clock`, `VirtualClock`).

**platform** — PAL (`lib.rs`: trait'ы `VirtualPad`, `Keyboard`, `Mouse`, `HidDevice`,
`HotplugMonitor`, `RumbleMixer`, `PlatformError` с сохранением `io::ErrorKind`):
- `linux.rs` — `LinuxPad` (uinput Xbox 360), `LinuxSwitchPad` (uhid Switch Pro:
  репорт 0x30, subcommand/SPI-ответы, HD-вибрация), `LinuxKeyboard`/`LinuxMouse`
  (uinput), `HidRaw` (чтение/запись vendor-интерфейса, grab best-effort с защёлкой
  неподдержанности), `XInputPad`/`SonyPad` (evdev + FF_RUMBLE), `UdevHotplug`,
  физическая мышь для mouse→stick, `FfRumbleSender`.
- `windows.rs` — Windows-бэкенд (этапы W0–W7): виртуальный Xbox 360 через ViGEmBus, виртуальная клавиатура/мышь через SendInput, скрытие физического пада через HidHide, hotplug по WM_DEVICECHANGE, ввод XInput. Единственная честная заглушка — физическая мышь (Raw Input) возвращает `Unsupported`.

**flystationd** — демон:
- `main.rs` — discovery + hotplug, три вида сессий (V1 hidraw, Switch hidraw,
  evdev XInput/Sony), пейсинг опроса (auto/125/250/500/1000 Гц), stall-watchdog,
  метрики латентности, публикация live-state (30 Гц), mute вывода, буфер событий
  для записи макросов, применение профиля, переключение виртуального пада
  (`output_device`), rumble-миксер (игровой FF + комбо + IPC-тест).
- `ipc.rs` — Unix-сокет сервер: JSON-lines, peercred fail-closed, лимиты размера
  и числа соединений, дедлайны; очередь device-операций с TTL; атомарная запись
  профилей; слоты (`slots.toml`).
- `device_op.rs` — safety-модель записи конфига/LED: чанковая операция без заморозки
  ввода (`DeviceOpRunner`), журнал намерения на диске, восстановление/откат при
  старте, read-back с верификацией, rollback с верификацией.
- `hid_visibility.rs` — автоматическое скрытие/возврат игрового HID-интерфейса
  Flydigi V1 (bind/unbind через root-помощник `sudo -n`, фоновый поток с таймаутом,
  троттлинг скана sysfs).
- `logging.rs` — tracing: stderr + ежедневная ротация файлов, `RUST_LOG`.

**flystation-ipc** — типы запросов/ответов (`Request`/`Response`, `DaemonStatus`,
`LiveState`, `MotionSettings`, `DeviceInfo`, `InputEvent`…), `PROTOCOL_VERSION`,
лимит 256 КБ на запрос, синхронный клиент `request()` с таймаутом.

**flystation-cli** — команды: status/info/profile/apply/save/list/delete/slot/
led/config/backup/restore/stick-curve/rumble/mute/polling/logs/passthrough/fftest.
Записи — только через демон; автономный прямой HID — под `--force-direct` с guard.

**flystation-ui** — GUI на iced (Wayland/X11):
- `app.rs` + `app/*` — состояние `FlyStation`, типы `Message`/`Page`, каркас
  разделов (Профили / Маппинг / Подсветка / Настройки + контекстные панели),
  черновик профиля с undo/redo и явным «Применить», тосты, command palette,
  захват кнопок, запись макросов, опрос демона с in-flight guard и seq-защитой.
  Монолит разбит (аудит 2026-12-13, этап C): `app.rs` — типы и диспетчеры
  update/view; `app/update.rs` — общий диспетчер сообщений; `app/update_*.rs` —
  обработчики разделов (profiles/layout/analog/settings/combos/radial/rumble/
  device/motion); `app/tasks.rs` — IPC-задачи; `app/subscription.rs` — таймеры
  и хоткеи; `app/helpers.rs` — общие помощники и capability-функции;
  `app/view_*.rs` — представления (chrome/mapping/overview/profiles/nav);
  `app/tests.rs` — тесты каркаса. Все файлы < 2000 строк.
- `pages/*` — view-страницы: layout (векторный пад + инспектор назначений),
  analog (стики/триггеры/зоны/кривые), combos, radial (редактор + оверлей),
  device (инфо/подсветка), motion (gyro/stick↔mouse), profiles, rumble, settings
  (сервис, поллинг, язык), overview.
- `widgets/*` — `pad_diagram` (векторные рисунки падов с live-подсветкой),
  `curve_view`, `stick_view`, `icon`, `number_field`.
- `adapter.rs` — `DeviceBackend` trait + `DaemonBackend`/`MockBackend`
  (`FLYSTATION_UI_MOCK=1`), capability-driven UI (`Capabilities` по типу устройства
  и модели V1: gyro/LED/лепестки/частоты/виды выхода).
- `draft.rs` — `ProfileDraft` (baseline + правки + undo/redo, `mark_saved`).
- `macro_recorder.rs` — конвертация событий демона в шаги комбо (тайминги, аналог).
- `ipc_client.rs` — асинхронные вызовы IPC через `spawn_blocking`.
- `service.rs` — установка/удаление systemd user unit (атомарная запись,
  systemd-экранирование ExecStart), запуск/остановка.
- `daemon_launch.rs` — detached-запуск демона без unit.
- `theme.rs`, `i18n.rs`, `keymap.rs`, `number_edit.rs`.

**vdev** — единственный источник правды по кодам: `KEY_NAMES` (~90 клавиш),
`MOUSE_BUTTON_NAMES` (включая pseudo-кнопки колеса), валидация профилей и uinput.

---

## 2. Поток данных

```
Физический геймпад
   │  hidraw (Flydigi V1 vendor iface 2, Switch Pro)
   │  evdev  (XInput-донгл, Sony hid-playstation)
   ▼
flydigi-proto: парсер репорта/событий → DeviceState
   ▼
flystationd: сессия (пейсинг, stall-watchdog, метрики)
   │  DeviceState + профиль из IPC
   ▼
input-engine: process_with_dt → OutputFrame
   │  виртуальный пад (кнопки/оси/hat/gyro)
   │  события клавиатуры/мыши (упорядоченные press/release)
   │  rumble-команды, radial-снимок, live-state
   ▼
platform: uinput Xbox 360 / uhid Switch Pro / uinput kbd+mouse
   ▼
Игра (видит только виртуальные устройства)

Обратно: игра → FF на виртуальном паде → RumbleMixer (максимум каналов,
уровень профиля, комбо, IPC-тест) → hidraw-пакет / evdev FF_RUMBLE / HD-rumble
→ физический геймпад.
```

Параллельно: UI/CLI ⇄ демон по IPC (Unix-сокет, JSON-lines) — статус, live-state
30 Гц, профили, запись конфига устройства, mute, поллинг, события для макросов.

### Жизненный цикл сессии демона

1. Discovery (опрос 1 с) + udev-hotplug (hidraw add/bind/remove/unbind, дедуп
   интерфейсов одного устройства) находят поддерживаемое устройство.
2. Открывается сессия по виду: V1 hidraw / Switch hidraw / evdev (XInput, Sony).
   Для V1 сразу шлётся запрос device info (`0xEC`) — модель, батарея, прошивка.
3. Горячий цикл: чтение репортов (auto — по событию; пейсинг 125/250/500 Гц —
   drain батча раз в период) → парсинг → движок → виртуальные устройства →
   rumble → метрики → live-state (30 Гц) → IPC-очередь device-операций.
4. Профиль применяется из `pending_profile` (валидация + соответствие типу
   устройства); при смене `output_device` виртуальный пад пересоздаётся
   (uinput ↔ uhid ↔ уничтожен в native).
5. Отключение/ошибка I/O → сессия завершается, удержанные коды отпускаются
   (`ReleaseBatch`), grab снимается, состояние очищается; демон ждёт reconnect.
6. При старте V1-сессии проверяется журнал незавершённой записи конфига —
   если есть, выполняется откат с верификацией до начала обычной работы.

**Частота опроса — только хост-обработка.** `SetPollingRate` задаёт пейсинг
цикла демона (децимация: обрабатывается последний репорт периода). Сам
геймпад частоту репортов не меняет: у Flydigi V1 нет такой команды и поля
конфига, частота задана прошивкой и подключением (Vader 2: DInput ~100 Гц,
XInput ~200 Гц; V4P: донгл ~1000 Гц, провод ~500 Гц). Цель выше нативной
частоты потока — no-op; в режиме `native` настройка вообще не влияет на
ввод игры. UI показывает измеренную частоту и предупреждает, когда цель
выше потока (2026-12-19).

### Режимы вывода (`output_device` профиля)

- `xinput` — виртуальный Xbox 360 через uinput (по умолчанию).
- `switch-pro` — виртуальный Switch Pro через uhid (gyro виден Steam/Switch-эмуляторам).
- `native` — виртуального пада нет; захват физического снимается, игровой интерфейс
  Flydigi V1 возвращается драйверу hid-generic через root-помощник; профиль добавляет
  только клавиатуру/мышь поверх родного ввода игры.

### Скрытие физического устройства (без двойного ввода)

- Ядро 7.x (CachyOS): `HIDIOCGRAB` удалён → udev-правило `70-flystation.rules`
  отвязывает игровой интерфейс (iface 0, `HID_PHYS .../input0`) от hid-generic при
  подключении; vendor-интерфейс демона (iface 2) и мышь (iface 1) не трогаются.
  В native-режиме демон возвращает iface 0 через помощник `flystation-hid-switch`
  (`sudo -n`, sudoers на группу `%flystation`), при уходе из native — отвязывает обратно.
- Дополнительно `environment.d/flystation.conf` говорит SDL/Steam игнорировать
  физические VID/PID (статически, на всю сессию).
- Switch Pro и Sony/XInput: evdev-grab (`EVIOCGRAB`) + SDL ignore для Switch.

---

## 3. Движок маппинга: ключевые решения

- **Владельцы кодов.** Каждый удержанный код клавиатуры/мыши принадлежит источнику
  (`Owner::Layer(idx)`, `Zone`, `Combo`, `Radial`, `Binding`). Release происходит только
  когда владелец отпущен — два источника одного кода не ломают друг друга.
- **Упорядоченные события.** События кадра собираются в единый список в порядке
  генерации (press/release не переставляются) — swap-сценарии корректны.
- **Двухфазный ремап.** Сначала из `out_buttons` убираются все замапленные источники,
  потом применяются цели — swap A↔B работает.
- **Слои и Shift.** Базовый слой + Shift-цепочки (защита от циклов), шорткаты
  переключения, слоты профилей (1–4) с хоткеями. Смена слоя отпускает всё, что держал
  прежний слой; Shift-источники не протекают в виртуальный пад.
- **Активаторы.** Конечный автомат на кадр: Start/Single/Double/Triple/Long/Release;
  `activator_bindings` — несколько действий на одну кнопку с разными активаторами.
  Single срабатывает после окна ожидания двойного — поэтому движок вызывается и на
  кадрах без изменения ввода.
- **Зоны.** Радиальные/направленные зоны стиков и триггеров с действиями
  (key/mouse/button/shift/combo/radial/turbo/toggle), кривые и deadzone per-axis.
- **Комбо/макросы.** Плеер шагов (press/release/pause/rumble/stick/trigger/break,
  repeat 0 = бесконечно); один проход шагов на кадр — бесконечные комбо не вешают цикл.
  Запись с геймпада: демон пишет кольцевой буфер событий (кнопки + аналог с deadband),
  UI конвертирует в шаги с таймингами; на время записи вывод заглушается (mute с TTL).
- **Gyro.** Процессор с накоплением подпиксельного остатка, санитайз float на входе,
  активация Always/Hold/Toggle + мастер-переключатель действиями GyroOn/Off/Toggle;
  цель — мышь или стик. Stick↔mouse — независимые настройки обоих стиков.
- **Radial-меню.** Кнопка-источник открывает меню, правый стик выбирает сектор
  (8 секторов, deadzone 0.5), действие срабатывает импульсом при отпускании;
  снимок меню публикуется в UI-оверлей.
- **Безопасность сброса.** `release_held()` (mute) и `set_profile()` возвращают
  `ReleaseBatch` — демон обязан дослать release в PAL, иначе коды залипнут.

---

## 4. Запись конфигурации устройства (safety-модель)

Протокол Flydigi V1: основной конфиг — блоб 520 байт (V1) / 1024 (V2-формат),
команды 235 (чтение) / 234 (запись); LED-блоб V4P — 229/231. Донгл теряет ~15%
пакетов, поэтому:

1. **Бэкап** текущего блоба (чтение слиянием повторов, `ConfigReader`).
2. **Журнал намерения** на диске (фаза + путь бэкапа) — переживает убийство демона.
3. **Запись** чанками (`DeviceOpRunner.tick` в горячем цикле, ввод не замораживается):
   пакет → ACK (точный номер) → следующий; таймауты, повторы, пропуск потерянных.
4. **Read-back** и побитное сравнение с ожидаемым блобом.
5. **Rollback** при несовпадении/ошибке — запись бэкапа обратно с верификацией.
6. **Восстановление при старте**: журнал → откат до начала обычной работы.

Гейты записи по модели: V4P/Unknown — конфиг и LED-блоб; Vader 2/2 Pro — только
патч Basic LED в основном конфиге (проверено на железе); Apex 4/Vader 3 Pro —
только чтение. Операции в очереди имеют TTL и проверяют подключение.

---

## 5. IPC

Unix-сокет `$XDG_RUNTIME_DIR/flystation/daemon.sock` (fallback — каталог состояния),
режим 0600, peercred fail-closed (только свой uid), лимит 64 КиБ на сообщение,
лимит соединений, дедлайн чтения/записи, JSON-lines с `protocol_version`.
Клиент (`flystation-ipc::request`) синхронный с таймаутом; UI зовёт его через
`spawn_blocking`. Основные запросы: Status, CurrentProfile, DeviceInfo,
GetLiveState, ApplyProfile, SaveProfile, ListProfiles, GetProfile/DeleteProfile,
Get/SetLedConfig, SetLedSteady/Streamlined, Get/SetDeviceConfig, SetMotionSettings,
Rumble, SetOutputMute, SetPollingRate, GetInputEvents, Export/ImportProfile.

---

## 6. UI: ключевые решения

- **Черновик + явное «Применить».** Все правки — в `ProfileDraft` (undo/redo,
  `is_dirty`); «Применить» шлёт TOML демону, «Сохранить» пишет файл; применённый
  черновик становится новым baseline (`mark_saved`).
- **Capability-driven.** Секции и поля включаются/скрываются по `Capabilities`
  подключённого устройства (gyro, LED-блоб, лепестки, C/Z, частоты, виды выхода).
- **Опрос без гонок.** In-flight guard + монотонный seq: устаревшие ответы
  игнорируются; ошибки «демон недоступен / устройство не подключено / профиль
  не применён» различимы.
- **Единый бэкенд-адаптер.** `DeviceBackend` trait: реальный демон и mock на тех же
  типах — UI тестируется без демона (`app/tests.rs` + тесты модулей, 121 тест крейта).
- **Векторная графика.** Пады рисуются программно (`pad_diagram`, ~960 строк):
  live-подсветка кнопок, бейджи назначений, стики/триггеры/hat; отдельные рисунки
  V4P/V2/Apex/Switch/Sony.

---

## 7. Тесты, сборка, CI

- 419 тестов: flydigi-proto 64 + 11 (proptest-fuzz парсеров, диапазон 0..=64 байт),
  input-engine 132 + 1 (VirtualClock, property-тесты владельцев/зон; hot_path_alloc —
  счётчик аллокаций: 0 за 1000 кадров), flystation-ui 121 (update-тесты
  черновика/поллинга/захвата + импорт/экспорт профилей), flystationd 35
  (mock-устройство device_op, recovery-журнал, IPC slow-loris/peercred/лимиты),
  platform 25 (uinput loopback, FF-трекер, hotplug), flystation-ipc 16
  (клиент против mock-сервера: roundtrip/таймаут/обрыв/лимиты),
  flystation-cli 4 + 9 (чистые функции; exit-коды/guard/запись на mock-сокете,
  restore V1-блоба версии 0.1), vdev 1.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` — чисто.
- CI (GitHub Actions): ubuntu + windows матрица (fmt/clippy/test), отдельные job
  `cargo audit` и `cargo deny`; экшены запинены по SHA, `permissions: contents: read`.
- Windows: workspace компилируется (cfg-гейтинг unix-only модулей), PAL-бэкенд —
  полноценная реализация (ViGEmBus/SendInput/HidHide/hotplug/XInput), проверена на железе;
  не реализована только физическая мышь (Raw Input).
- Журнал всех исправлений — `FIXES.txt` в корне; аудиты — `AUDIT-*.md`.

## 8. Известные ограничения (честно)

- Native для Switch Pro требует вручную убрать `0x057e/0x2009` из
  SDL_GAMECONTROLLER_IGNORE_DEVICES (демон предупреждает в лог). Flydigi
  скрывается udev-отвязкой iface 0 — статический ignore для них не нужен
  и убран из contrib (этап A аудита 2026-12-13).
- Hotplug-монитор udev покрывает только hidraw (Flydigi V1, Switch Pro);
  XInput/Sony (evdev) обнаруживаются секундным polling (P3-5: расширение
  на input-подсистему отложено — нужна фильтрация собственных виртуальных
  устройств и обработка remove при udev-отвязке).
- Radial-меню выбирает сектор по сырому правому стику (deadzone/кривые
  профиля не применяются; порог 0.5) — осознанное решение, см. PROFILES.md.
- Apex 4 / Vader 3 Pro / Sony — статус experimental: часть проверена на
  железе пользователя (Vader 2 LED), остальное ждёт тестеров.
- PKGBUILD/AUR отложен (нет адреса апстрима); релиз v0.1 не тегирован.
- Per-app профили не реализованы (фаза 6b). Tray реализован кроссплатформенно
  (ksni на Linux, нативный на Windows).