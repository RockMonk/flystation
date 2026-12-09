# FlyStation (рабочее название)

Нативная альтернатива **Flydigi Space Station + reWASD** для Linux на **Rust**,
спроектированная под будущий порт на **Windows**. Первый геймпад — **Flydigi Vader 4 Pro**,
архитектура расширяема на другие устройства. UI — **iced**.

> Статус: **фазы 0–6 выполнены и проверены на Vader 4 Pro**; 2026-12-06 добавлена поддержка XInput-режима и закрыты этапы 1–2 аудита (P0/P1), этап 3 (P2 и документация) выполняется. Фаза 7 (2026-12-07): фаззинг парсера на proptest, фикс границ ConfigReader, ExecStart сервиса по реальному пути демона; PKGBUILD отложен — нет адреса апстрима и файла лицензии. Фаза 4b (2026-12-09): radial-меню в профиле с выбором сектора правым стиком. Поддержка Switch Pro Controller (2026-12-09): протокол 0x30 по hidraw, калибровки SPI, IMU, HD-вибрация, профили `switch-pro`. Кросс-стандартный вывод: `output_device` профиля (`xinput` / `switch-pro`) пересоздаёт виртуальный пад — uinput Xbox 360 или uhid Switch Pro; добавлены действия GyroToggle/GyroOn/GyroOff.
> Работают passthrough, виртуальный пад, ремап, профили с горячей заменой, активаторы,
> Shift-слои, слоты, комбо, зоны, gyro→mouse/stick, flick stick, stick→mouse и
> mouse→stick, конфигурация устройства (LED, кривые стиков, backup/restore) и GUI на iced.
> Автоматическая проверка: `cargo test --workspace` — 259 тестов, `cargo clippy --workspace --all-targets -- -D warnings` — чисто.
> Дальше: фаза 7 — упаковка и релиз **v0.1 Linux**; опционально 6b (per-app/tray),
> 8 (другие геймпады), 9 (Windows).
> См. [`RESEARCH.md`](./RESEARCH.md), [`PLAN.md`](./PLAN.md), [`FIXES.txt`](./FIXES.txt), [`docs/PROFILES.md`](./docs/PROFILES.md) и [`docs/TROUBLESHOOTING.md`](./docs/TROUBLESHOOTING.md).

## Что уже работает
- Чтение Vader 4 Pro: все кнопки (M1–M4, C/Z), стики, триггеры, gyro, крестовина.
- XInput-режим через донгл (045e:028e, evdev/xpad): универсальный «XInput Controller», Xbox-раскладка UI без M1–M4, C/Z, gyro и LED; вибрация триггеров отображается на моторы грипов.
- Switch Pro Controller (057e:2009, USB/Bluetooth HID): стандартный репорт 0x30, кнопки по позиции как в SDL, Capture, калибровки стиков из SPI, IMU для gyro, HD-вибрация, батарея и светодиод P1; профили `device = "switch-pro"`, физический evdev скрывается grab-ом и SDL ignore.
- Виртуальный пад (uinput), клавиатура и мышь; ремап кнопка→кнопка/клавиша/мышь, mute, swap.
- Профили TOML: hot-reload, 4 слота с хоткеями, Shift-слои, шорткаты. Профиль применяется только к своему типу геймпада; чужой профиль можно просмотреть на его схеме пада, но нельзя применить.
- Общий уровень вибрации профиля (`rumble_level`, 0–100%) для игровой FF и комбо, с тестом в панели «Виброотклик».
- Активаторы single/double/triple/long/start/release, turbo, toggle.
- Комбо/макросы с паузами, вибрацией и циклами.
- Radial-меню: 2–8 секторов в профиле, открытие удержанием кнопки, выбор правым стиком, действие сектора при отпускании (клавиша/кнопка/мышь/макрос); открытое меню показывается колесом в окне приложения.
- Deadzones, кривые, зоны стиков/триггеров.
- Gyro→mouse/stick, flick stick, virtual gyro, stick→mouse, mouse→stick.
- Конфигурация устройства: LED steady/streamlined, stick-curve, device-config
  backup/restore; запись только по safety-модели (бэкап, read-back, откат).
- GUI на iced: обзор и live-монитор, профили, раскладка с записью клавиши нажатием,
  стики/триггеры, гиро и мышь, подсветка, комбо, настройки, диагностика и логи.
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
| `flydigi-proto` | протокол, discovery (hidapi), `DeviceDriver` + реестр |
| `input-engine` | движок маппинга (чистая логика, тестируемые часы) |
| `vdev` | модели виртуальных устройств |
| `platform` | PAL: Linux (evdev/uinput/uhid/udev) / Windows (ViGEm/SendInput) |
| `flystationd` | демон + логирование (tracing) |
| `flystation-ipc` | IPC-протокол демона (Unix-сокет, JSON) |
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
- CI: GitHub Actions, матрица **ubuntu + windows** (fmt/clippy/test).

## Лицензия
GPL-3.0-or-later (предложена, не утверждена).