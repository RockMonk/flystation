# FlyStation (рабочее название)

Нативная альтернатива **Flydigi Space Station + reWASD** для Linux на **Rust**,
спроектированная под будущий порт на **Windows**. Первый геймпад — **Flydigi Vader 4 Pro**,
архитектура расширяема на другие устройства. UI — **iced**.

> Статус: **фазы 0–6 выполнены и проверены на Vader 4 Pro**; 2026-12-06 добавлена поддержка XInput-режима. Аудит 2026-12-13 (`AUDIT-2026-12-13.md`): этапы A–C выполнены — P1 (device-info V1, native vs SDL-ignore), P2 движка/демона (гистерезис зон, горячий путь без аллокаций, retention, метрики, IPC) и структурная чистка (разбиение `app.rs` на `app/*`, тесты CLI/IPC, пин toolchain); остаётся этап D — релиз v0.1. Фаза 7 (2026-12-07): фаззинг парсера на proptest, фикс границ ConfigReader, ExecStart сервиса по реальному пути демона; PKGBUILD отложен — нет адреса апстрима. Фаза 4b (2026-12-09): radial-меню в профиле с выбором сектора правым стиком. Поддержка Switch Pro Controller (2026-12-09): протокол 0x30 по hidraw, калибровки SPI, IMU, HD-вибрация, профили `switch-pro`. Кросс-стандартный вывод: `output_device` профиля (`xinput` / `switch-pro`) пересоздаёт виртуальный пад — uinput Xbox 360 или uhid Switch Pro; добавлены действия GyroToggle/GyroOn/GyroOff.
> Работают passthrough, виртуальный пад, ремап, профили с горячей заменой, активаторы,
> Shift-слои, слоты, комбо, зоны, gyro→mouse/stick, flick stick, stick→mouse и
> mouse→stick, конфигурация устройства (LED, кривые стиков, backup/restore) и GUI на iced.
> Автоматическая проверка: `cargo test --workspace` — 418 тестов, `cargo clippy --workspace --all-targets -- -D warnings` — чисто.
> Дальше: фаза 7 — упаковка и релиз **v0.1 Linux**; опционально 6b (per-app/tray),
> 8 (другие геймпады), 9 (Windows).
> См. [`RESEARCH.md`](./RESEARCH.md), [`PLAN.md`](./PLAN.md), [`FIXES.txt`](./FIXES.txt), [`docs/PROFILES.md`](./docs/PROFILES.md), [`docs/DEVICE_SUPPORT_RESEARCH.md`](./docs/DEVICE_SUPPORT_RESEARCH.md) и [`docs/TROUBLESHOOTING.md`](./docs/TROUBLESHOOTING.md).

## Что уже работает
- Чтение Vader 4 Pro: все кнопки (M1–M4, C/Z), стики, триггеры, gyro, крестовина.
- Flydigi Apex 4 (DeviceType 84), Vader 3 Pro (80/81), Vader 2 Pro (22) и Vader 2 (20/21/23) — тот же V1-протокол (`04b4:2412`): модель определяется по ответу `0xEC`, кнопки и сенсоры разбираются per-model (у Apex 4 нет C/Z и моторов триггеров, другие масштабы gyro/accel, цифровые биты триггеров не используются; у Vader 2/2 Pro нет триггерных моторов; gyro — две упакованные 12-битные оси в байтах 4–6 vendor-репорта во всех режимах, accel и roll отсутствуют; подсветка — Basic LED в основном конфиге поколения V1 (отдельного LED-блоба нет)). Статус **experimental**: для Apex 4/Vader 3 Pro запись отключена (только чтение); для Vader 2/2 Pro запись подсветки включена (патч Basic LED основного конфига, проверено на железе: steady-цвета и выключение), основной конфиг — только чтение; профили `device = "apex4"` / `"vader3pro"` / `"vader2pro"` / `"vader2"`.
- XInput-режим через донгл (045e:028e, evdev/xpad): универсальный «XInput Controller», Xbox-раскладка UI без M1–M4, C/Z, gyro и LED; вибрация триггеров отображается на моторы грипов.
- Switch Pro Controller (057e:2009, USB/Bluetooth HID): стандартный репорт 0x30, кнопки по позиции как в SDL, Capture, калибровки стиков из SPI, IMU для gyro, HD-вибрация, батарея и светодиод P1; профили `device = "switch-pro"`, физический evdev скрывается grab-ом и SDL ignore.
- Sony DualShock 4 (`054c:05c4`/`09cc`/`0ba0`), DualSense (`054c:0ce6`) и DualSense Edge (`054c:0df2`) через ядро `hid-playstation`: evdev gamepad + Motion Sensors (gyro/accel), нормализация осей по AbsInfo, вибрация FF_RUMBLE, лепестки Edge → M1–M4; профили `device = "dualshock4"` / `"dualsense"` / `"dualsense-edge"`. Статус **experimental**: тачпад, lightbar, батарея и адаптивные триггеры пока не поддерживаются.
- Виртуальный пад (uinput), клавиатура и мышь; ремап кнопка→кнопка/клавиша/мышь, mute, swap.
- Стандарт вывода профиля `output_device = xinput / switch-pro / native`. В native виртуального пада нет: игры видят физический геймпад в исходном стандарте, профиль добавляет только клавиатуру/мышь. Игровой интерфейс Flydigi автоматически возвращается системе через root-помощник (`contrib/helper` + sudoers); скрытие в виртуальных режимах — udev-отвязка интерфейса, а не статический SDL-ignore (он гасил бы native).
- Профили TOML: hot-reload, 4 слота с хоткеями, Shift-слои, шорткаты. Профиль применяется только к своему типу геймпада; чужой профиль можно просмотреть на его схеме пада, но нельзя применить.
- Общий уровень вибрации профиля (`rumble_level`, 0–100%) для игровой FF и комбо, с тестом в панели «Виброотклик».
- Активаторы single/double/triple/long/start/release, turbo, toggle.
- Комбо/макросы с паузами, вибрацией и циклами.
- Radial-меню: 2–8 секторов в профиле, открытие удержанием кнопки, выбор правым стиком, действие сектора при отпускании (клавиша/кнопка/мышь/макрос); открытое меню показывается колесом в окне приложения.
- Deadzones, кривые, зоны стиков/триггеров.
- Gyro→mouse/stick, flick stick, virtual gyro, stick→mouse, mouse→stick.
- Конфигурация устройства: LED steady/streamlined, stick-curve, device-config
  backup/restore; запись только по safety-модели (бэкап, read-back, откат).
- GUI на iced (редизайн 2026-12-11, карта — `docs/UI_REDESIGN_MAP.md`): тёмная
  «аппаратная» тема-токены (Inter/JetBrains Mono встроены), топбар с устройством/
  профилем/undo-redo/паузой вывода и командной палитрой Ctrl+K, capability-driven
  сайдбар с бейджами, hero-карточки устройства, apply-bar с числом изменений,
  тосты с действиями («Отменить» удаление профиля), тестер ввода с записью CSV,
  адаптивность <1200/<900px и навигация геймпадом по разделам UI; данные — через
  единый `DeviceBackend`-адаптер (реальный IPC-демон или `FLYSTATION_UI_MOCK=1`).
- FF-passthrough с watchdog, hotplug и переподключение, метрики латентности.

## В планах
- Фаза 7: упаковка и релиз Linux v0.1 (PKGBUILD/AUR, systemd, udev, документация, fuzz).
- 6b: per-app автопрофили и tray-иконка.
- 8: другие геймпады; 9: порт на Windows.

## Цель проекта
Полный паритет с Flydigi Space Station + reWASD: чтение пада, виртуальные геймпады
(Xbox/DS4/Switch), ремап уровня reWASD, конфигурация устройства (LED, кривые, вибро,
макросы), работа без root (udev, systemd user service); позже — порт на Windows
(ViGEmBus/HidHide).

## Архитектура
Cargo workspace, ядро без ОС-зависимостей, всё ОС-специфичное за PAL (`platform`):

| Крейт | Назначение |
|---|---|
| `flydigi-proto` | протоколы V1/Switch/XInput, discovery (hidapi), `DeviceState` |
| `input-engine` | движок маппинга (чистая логика, тестируемые часы) |
| `vdev` | модели виртуальных устройств |
| `platform` | PAL: Linux (evdev/uinput/uhid/udev) / Windows — заглушка Фазы 9 (ViGEm/SendInput позже) |
| `flystationd` | демон + логирование (tracing); автономно только на Linux |
| `flystation-ipc` | IPC-протокол демона (Unix-сокет на Linux, JSON; named pipes на Windows — Фаза 9) |
| `flystation-cli` | CLI (clap) |
| `flystation-ui` | GUI (iced) |

## Сборка и запуск
```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

cargo run -p flystationd          # демон
cargo run -p flystation-cli -- info
cargo run -p flystation-ui        # окно iced
```

### Логирование
`tracing`: stderr + ротация файлов (`~/.local/state/flystation/logs`). Управление через `RUST_LOG`:
```bash
RUST_LOG=flydigi_proto=trace,input_engine=debug cargo run -p flystationd
```

### Linux-зависимости для сборки
`libudev`, `libxkbcommon`, `wayland`, `pkg-config` (для hidapi и iced/wgpu).
На Arch/CachyOS пакеты обычно уже установлены.

## Тесты
- Unit: парсер на fixtures, движок на `VirtualClock`, профиль roundtrip.
- Property (proptest): аналоговые преобразования.
- Integration: mock I/O + loopback виртуальных устройств.
- CI: GitHub Actions, матрица **ubuntu + windows** (fmt/clippy/test), плюс `cargo audit` и `cargo deny` (лицензии/источники). На Windows workspace собирается и тестируется общее ядро, UI и заглушки; демон автономно на Windows пока не поддерживается (Фаза 9) и завершается явной ошибкой.

## Лицензия
GPL-3.0-or-later, полный текст — [`LICENSE`](./LICENSE).