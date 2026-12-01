# FlyStation (рабочее название)

Нативная альтернатива **Flydigi Space Station + reWASD** для Linux на **Rust**,
спроектированная под будущий порт на **Windows**. Первый геймпад — **Flydigi Vader 4 Pro**,
архитектура расширяема на другие устройства. UI — **iced**.

> Статус: **каркас готов к реализации**. Протокол изучен, план по фазам составлен.
> См. [`RESEARCH.md`](./RESEARCH.md) и [`PLAN.md`](./PLAN.md).

## Возможности (цель)
- Полное чтение Vader 4 Pro: все кнопки (M1–M4, C/Z), стики, триггеры, gyro, accel.
- Виртуальные геймпады (Xbox/DS4/Switch), клавиатура, мышь; ремап уровня reWASD:
  активаторы, Shift-слои, комбо, зоны, кривые, gyro-aim.
- Конфигурация устройства (Space Station): LED, кривые, вибрация, макросы.
- Без root (udev), systemd user service; на Windows — ViGEmBus/HidHide (позже).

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

cargo run -p flystationd          # демон (каркас: discovery + логи)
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