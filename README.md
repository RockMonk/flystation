# FlyStation (рабочее название)

Нативная альтернатива **Flydigi Space Station + reWASD** для Linux на **Rust**,
спроектированная под будущий порт на **Windows**. Первый геймпад — **Flydigi Vader 4 Pro**,
архитектура расширяема на другие устройства. UI — **iced**.

> Статус: **фазы 0–5 выполнены**; фаза 5 проверена на Vader 4 Pro (2026-12-03).
> GUI фазы 6 реализован по 6.6 включительно, живой прогон — 6.7.
> Работают passthrough, виртуальный пад, ремап, профили с горячей заменой, активаторы,
> Shift-слои, слоты, комбо, зоны, gyro→mouse/stick, flick stick, stick→mouse и mouse→stick.
> Дальше: настройки в UI, фаза 5 (конфигурация устройства), GUI.
> См. [`RESEARCH.md`](./RESEARCH.md), [`PLAN.md`](./PLAN.md) и [`FIXES.txt`](./FIXES.txt).

## Что уже работает
- Чтение Vader 4 Pro: все кнопки (M1–M4, C/Z), стики, триггеры, gyro, крестовина.
- Виртуальный пад (uinput), клавиатура и мышь; ремап кнопка→кнопка/клавиша/мышь, mute, swap.
- Профили TOML: hot-reload, 4 слота с хоткеями, Shift-слои, шорткаты.
- Активаторы single/double/triple/long/start/release, turbo, toggle.
- Комбо/макросы с паузами, вибрацией и циклами.
- Deadzones, кривые, зоны стиков/триггеров.
- Gyro→mouse/stick, flick stick, virtual gyro, stick→mouse, mouse→stick.
- FF-passthrough с watchdog, hotplug и переподключение, метрики латентности.

## В планах
- Вынести инверсию и чувствительность gyro/mouse в настройки UI.
- Фаза 5: конфигурация устройства (LED, кривые, вибро, макросы, бэкап/восстановление).
- Фаза 6: GUI на iced; фаза 7: упаковка и релиз v0.1.
- Radial menu (4b), другие геймпады (8), порт на Windows (9).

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