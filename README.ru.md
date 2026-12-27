# FlyStation

[![CI](https://github.com/RockMonk/flystation/actions/workflows/ci.yml/badge.svg)](https://github.com/RockMonk/flystation/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](./LICENSE)

Нативная альтернатива **Flydigi Space Station + reWASD** для **Linux и Windows** на
**Rust**: ремаппер и конфигуратор геймпадов Flydigi. UI — **iced**, архитектура
расширяема на другие устройства.

**[English version](./README.md)**

> ## ⚠️ Ранняя альфа — v0.3.2-alpha
> Это **ранняя альфа-версия**. Ядро покрыто **600+ автоматическими тестами**
> (unit, property-based, фаззинг, интеграционные на mock-IPC) и работает на реальном
> железе, но на железе проверены только часть путей устройств (честная таблица
> статусов ниже). Возможны шероховатости. Запись конфигурации устройства всегда
> идёт по safety-модели **бэкап → запись → read-back → откат**, но используйте
> ПО на свой страх и риск.

> ## 🤖 Разработка с помощью ИИ
> Проект разработан с **существенной помощью ИИ** (CLI-агент Qwen Code) под
> управлением человека: владелец ставит требования, ревьюит каждое изменение и
> проводит **все проверки на железе**. Большая часть кода, тестов и документации
> сгенерирована ИИ.

## Что умеет

Демон читает физический геймпад (hidraw / evdev), применяет **TOML-профиль
маппинга** в чистом детерминированном движке и отдаёт результат через виртуальные
устройства: **пад Xbox 360** (uinput), **Switch Pro Controller** (uhid),
**клавиатуру и мышь**. Само устройство тоже конфигурируется (подсветка, кривые
стиков, backup/restore конфига) по протоколу Flydigi. GUI (iced) и CLI общаются
с демоном по Unix-сокету (NDJSON IPC).

- **Ремап**: кнопка → кнопка / клавиша / мышь; активаторы
  single/double/triple/long/start/release, turbo, toggle, swap, mute.
- **Профили TOML**: горячая замена, 4 слота с хоткеями, Shift-слои, шорткаты;
  авто-выбор / авто-создание (`<device>-basic`) / авто-переключение под тип
  устройства. Профиль применяется только к своему типу геймпада; чужой можно
  просмотреть на его схеме пада, но нельзя применить.
- **Несколько геймпадов**: демон видит все подключённые пады; при более чем
  одном в топбаре появляется переключатель активного пада (Авто или конкретный).
  Активный вывод всегда один; переключение подбирает профиль по типу устройства.
- **Комбо/макросы** с паузами, вибрацией и циклами; **запись макросов с геймпада**.
- **Паттерны вибрации**: конструктор шагов (сила/длительность/пауза), зацикливание,
  привязка поверх любого маппинга кнопки (например, триггер → ЛКМ + отдача оружия)
  **или к аналоговой зоне** (играет по входу в зону, останавливается при выходе —
  работает на аналоговых триггерах Vader 2 без цифрового фронта); общая библиотека
  для всех профилей, режимы «пока зажато»/toggle, живое превью.
- **Radial-меню**: 2–8 секторов, открытие удержанием кнопки, выбор правым стиком,
  действие сектора при отпускании; живое колесо-оверлей в окне приложения.
- **Аналог**: deadzones (внутренняя + наружная), кривые, зоны стиков/триггеров
  (с гистерезисом), dt-фильтрация стиков (jitter↔smooth).
- **Gyro → мышь/стик**, flick stick, virtual gyro, стик → мышь, мышь → стик.
  Для цели «стик»: выбор левого/правого стика, слияние (заменить/добавить
  поверх физического), dt-фильтр мелких движений (jitter↔smooth), мёртвая
  зона отклонения, кривая отклика, компенсация канала игры (собственные зона/кривая
  игры) и **точность мелких движений** (0–1, полный диапазон: soft-knee входная
  зона + микро-усиление мелких отклонений).
- **Стандарт вывода профиля**: `output_device = xinput / switch-pro / native`.
  Транспорт определяется устройством-источником (DInput/XInput/Switch —
  режим самого пада на железе), а вывод — профилем. В `native` («Прямой»)
  виртуального пада нет: игры видят физический геймпад в исходном стандарте,
  профиль добавляет только клавиатуру/мышь — назначения пад→пад и обработка
  стиков там не работают (UI предупреждает и считает их при «Применить»).
  Переключатель вывода в шапке правит черновик; демон применяет вывод
  по «Применить», применённый виден рядом («в игре: …») из статуса демона.
  Игровой интерфейс Flydigi автоматически возвращается системе через
  root-помощник; скрытие в виртуальных режимах — udev-отвязка интерфейса,
  а не статический SDL-ignore.
- **Конфигурация устройства**: LED steady/streamlined, кривые стиков,
  backup/restore, **таймер сна** (Vader 4 Pro: слайдер 0–30 мин на вкладке
  «Настройки», 0 = никогда; официальные пресеты 60/180 тоже принимаются;
  DInput-команда 242; все значения 0..30 подтверждены read-back, сон/пробуждение
  проверены на железе 2026-12-26); запись
  только по safety-модели (бэкап, журнал намерения, read-back, проверенный
  откат, восстановление после сбоя).
- **GUI**: тёмная «аппаратная» тема, capability-driven разделы по устройству,
  векторные рисунки падов с live-подсветкой, черновик с undo/redo и
  **независимыми Сохранить / Применить / Сбросить** (применить без сохранения,
  сохранить без применения), командная палитра Ctrl+K, тестер ввода с записью
  CSV, тосты с действиями («Отменить» удаление профиля).
- FF-passthrough с watchdog, hotplug и переподключение, метрики латентности.

## Поддержка устройств — честный статус

### ✅ Проверено на реальном железе

| Устройство / режим | Что проверено |
|---|---|
| **Flydigi Vader 4 Pro** (донгл 2.4G, DInput, V1-протокол `04b4:2412`) | Все кнопки включая M1–M4/C/Z, стики, триггеры, gyro, крестовина; ремап, профили, Shift-слои, комбо, зоны, radial-меню, gyro→мышь; gyro→стик включая точность мелких движений (живая проверка 2026-12-21); паттерны вибрации вживую; переключатель активного пада со вторым падом (Vader 2); запись LED и кривых стиков, backup/restore конфига (LED персистентен после выключения пада — полный конфиг 840 Б 84/84 → 500 мс → полный LED 500 Б 50/50; подтверждено владельцем на железе, включая запись через демон + power-cycle, 2026-12-24; **таймер сна** 0–30 мин (0 = никогда; слайдер на вкладке «Настройки»; все значения 0..30 подтверждены read-back, официальные пресеты 60/180 тоже) через DInput-команду 242 с бэкапом/журналом/read-back/откатом, реальный сон/пробуждение и персистентность проверены на железе 2026-12-26; запись макросов. Знаки осей gyro в V1 DInput исправлены на конвенцию V2/Switch Pro (2026-12-21; подтверждено владельцем 2026-12-22) |
| **Vader 4 Pro в XInput-режиме** (донгл `045e:028e`, evdev/xpad) | Подключение, кнопки/стики, Xbox-раскладка, разделение профилей, вибрация |
| **Vader 4 Pro в режиме Switch Pro по Bluetooth** (`057e:2009`) | Кнопки, крестовина, стики, HD-вибрация, IMU gyro→мышь (карта осей подтверждена), двойного ввода нет |
| **Flydigi Vader 2 / Vader 2 Pro** (`04b4:2412`, DeviceType 20/21/22/23) | Определение модели по ответу `0xEC`, упакованный 12-битный gyro (gyro проверен вживую 2026-12-21), **запись подсветки** (steady = режим 0, подтверждено владельцем 2026-12-23; streamlined проверен вживую 2026-12-21, диапазон скоростей сдвинут медленнее; ридер добирает потерянные по 2.4G пакеты, поэтому запись может занимать ~10–20 с; LED действует до выключения пада — персистентность во flash в работе); запись основного конфига разрешена (путь записи проверен LED-патчем); **вибрация** — сила и длительность регулируются, непрерывная, общий уровень регулируется (проверено на железе 2026-12-15/21: моторы V1 авто-останавливаются, демон освежает команду `0x0F` каждые 50 мс, пока вибрация активна); паттерны вибрации вживую; переключатель активного пада со вторым падом (V4P) |
| **Flydigi Vader 4 Pro на Windows 11** (донгл 2.4G и USB: DInput, XInput, Switch Pro в т.ч. Bluetooth) | Windows-порт W0–W7 проверен на железе (2026-12-17/18): discovery/info, виртуальный пад Xbox 360 (ViGEmBus), сквозной ремап, Key/MouseButton, gyro→мышь, GUIDE-бит, слоты профилей, 4-канальная вибрация + игровой FF, скрытие физического пада (HidHide), hotplug WM_DEVICECHANGE (~120 мс), XInput-сессия (XInputGetStateEx, ~420 Гц), Switch Pro-сессия (инициализация/калибровка/IMU), инсталлятор; UI без консольного окна |

### 🧪 Experimental — реализовано, но НЕ проверено на железе

| Устройство / режим | Примечания |
|---|---|
| **Flydigi Apex 4** (DeviceType 84), **Vader 3 Pro** (80/81) | Тот же V1-протокол, per-model разбор; **запись отключена** (только чтение) до подтверждения тестером |
| **Sony DualShock 4 / DualSense / DualSense Edge** (`054c:05c4/09cc/0ba0/0ce6/0df2`) | Через ядро `hid-playstation` (evdev + motion sensors), лепестки Edge → M1–M4. **Тестера с железом пока нет.** Тачпад, lightbar, батарея и адаптивные триггеры не поддерживаются |
| **Switch Pro Controller по USB** | Bluetooth-путь проверен; USB-handshake реализован, но вживую не тестировался |
| **Vader 2 на частотах опроса 125/250/500 Гц** | Фиксы прореженного чтения покрыты тестами; живая проверка предстоит |
| **Native-режим в SDL/Steam-играх** | Переключение видимости (udev-отвязка + root-помощник) реализовано и покрыто тестами; живая проверка в игре предстоит |

### ❌ Ещё не реализовано

- Per-app автопрофили; tray-иконка с выходом через ПКМ и close-to-tray (живая проверка предстоит — см. `docs/NEXT_STEPS.md`).
- Windows: сессии ввода Sony — только Linux; на Windows читаются семейство Flydigi V1,
  XInput-пады и Switch Pro. Запись конфига/LED на Windows отключена до проверки на железе.
  XInput-пад нельзя скрыть HidHide (двойной ввод в xinput→xinput). Подпись кода
  (альфа-бинарники не подписаны → предупреждение SmartScreen).
- Виртуальный DS4-выход; тачпад/lightbar/батарея/адаптивные триггеры Sony.
- PKGBUILD/AUR (на Linux — AppImage, на Windows — инсталлятор Inno Setup + portable ZIP).

## Скачать и запустить (AppImage, ранняя альфа)

`FlyStation-0.3.2-alpha-x86_64.AppImage` — в
[Releases](https://github.com/RockMonk/flystation/releases):

```bash
chmod +x FlyStation-0.3.2-alpha-x86_64.AppImage
./FlyStation-0.3.2-alpha-x86_64.AppImage
```

AppImage содержит GUI, демон и CLI; GUI сам запускает демон. **Системная
интеграция AppImage не устанавливается** — для полной функциональности один раз
поставьте contrib-файлы (ниже).

### Системная интеграция (рекомендуется)

```bash
# Скрытие физического игрового интерфейса Flydigi в виртуальных режимах (udev-отвязка iface 0):
sudo install -m644 contrib/udev/70-flystation.rules /etc/udev/rules.d/
# Root-помощник для native-режима (bind/unbind через sudo -n, группа %flystation):
sudo install -m755 contrib/helper/flystation-hid-switch /usr/local/bin/
sudo install -m640 contrib/sudoers.d/flystation-hid /etc/sudoers.d/
# Окружение SDL (ignore Switch Pro + защита от vendor-интерфейса Flydigi):
install -Dm644 contrib/environment.d/flystation.conf ~/.config/environment.d/flystation.conf
sudo udevadm control --reload && sudo udevadm trigger
```

Без udev-правила физический пад остаётся видимым играм в виртуальных режимах
(двойной ввод). Без помощника native-режим не может вернуть игровой интерфейс
системе (клавиатура/мышь при этом работают). После установки environment.d
нужен перелогин. Подробности — [`docs/TROUBLESHOOTING.md`](./docs/TROUBLESHOOTING.md).

## Скачать и запустить (Windows 11 x64, ранняя альфа)

`FlyStation-Setup-x64.exe` (инсталлятор) или `FlyStation-windows-x64.zip` (portable) —
в [Releases](https://github.com/RockMonk/flystation/releases).

- **Инсталлятор** (Inno Setup): ставит в `%ProgramFiles%\FlyStation`, ярлык в Пуске,
  опциональный автозапуск, uninstall. Содержит `ViGEmClient.dll` и ставит драйвер
  **ViGEmBus** (нужен для виртуального пада) и **HidHide** (опционально, скрытие
  физического пада) только если соответствующая служба отсутствует.
- **Portable ZIP**: `flystationd.exe` / `flystation-ui.exe` / `flystation-cli.exe` +
  `ViGEmClient.dll` + профили + README. `ViGEmClient.dll` положить рядом с `flystationd.exe`.

Требования: Windows 11 x64; пад Flydigi в **режиме DInput** (донгл 2.4G `04b4:2412`
или USB), **XInput** или **Switch** (все три режима читаются демоном). Виртуальный пад
Xbox 360 требует драйвер **ViGEmBus**; скрытие физического пада от игр — **HidHide**
(только HID-режимы — XInput-пады скрыть нельзя). GUI сам запускает демон.

```powershell
flystation-ui.exe                 # GUI (запускает демон)
flystation-cli.exe info           # информация об устройстве
flystation-cli.exe status         # статус демона
```

Сборка пакетов из исходников: `packaging\windows\package.ps1` (portable ZIP) и
`packaging\windows\build-installer.ps1` (инсталлятор Inno Setup; нужен Inno Setup 6).
Подробности установки/запуска/чеклист: [`docs/WINDOWS.md`](./docs/WINDOWS.md).

> Windows-бинарники **не подписаны** (ранняя альфа) — возможен SmartScreen.
> Запись конфига/LED на Windows отключена до проверки на железе.

## Сборка из исходников

Linux-зависимости: `libudev`, `libxkbcommon`, `wayland`, `pkg-config`
(для hidapi и iced/wgpu). На Arch/CachyOS обычно уже установлены.
Toolchain запинен в `rust-toolchain.toml` (1.98.1).

```bash
cargo build --workspace
cargo test --workspace            # 600+ тестов
cargo clippy --workspace --all-targets -- -D warnings

cargo run -p flystationd          # демон
cargo run -p flystation-cli -- info
cargo run -p flystation-ui        # GUI (FLYSTATION_UI_MOCK=1 — mock-бэкенд)
```

Логирование: `tracing` в stderr + дневная ротация файлов в
`~/.local/state/flystation/logs` (хранятся 14 новейших). Управление через `RUST_LOG`:
`RUST_LOG=flydigi_proto=trace,input_engine=debug cargo run -p flystationd`.

## Архитектура

Cargo workspace; ядро без ОС-зависимостей, всё ОС-специфичное за PAL (`platform`).
Полное описание — [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md).

| Крейт | Назначение |
|---|---|
| `flydigi-proto` | протоколы V1/Switch/XInput/Sony, discovery (hidapi), `DeviceState` |
| `input-engine` | чистый детерминированный движок маппинга (тестируемые часы, горячий путь без аллокаций) |
| `vdev` | модели виртуальных устройств / коды клавиш |
| `platform` | PAL: Linux (evdev/uinput/uhid/udev) / Windows (hidapi, ViGEmBus, SendInput, HidHide, WM_DEVICECHANGE) |
| `flystationd` | демон + логирование (tracing); Linux и Windows |
| `flystation-ipc` | IPC-протокол демона (Unix-сокет / named pipe Windows, NDJSON; лимиты, peercred/SID, дедлайны) |
| `flystation-cli` | CLI (clap) |
| `flystation-ui` | GUI (iced), capability-driven, адаптер `DeviceBackend` с mock |

Тесты: fixtures парсеров, движок на `VirtualClock`, proptest, фаззинг парсеров,
mock-I/O циклы конфига устройства, uinput loopback, mock-сокет IPC и exit-коды CLI.
CI: GitHub Actions, матрица **ubuntu + windows** (fmt/clippy/test) плюс
`cargo audit` и `cargo deny`.

## Документация

- [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md) — как устроено, модуль за модулем
- [`docs/PROFILES.md`](./docs/PROFILES.md) — справочник TOML-профилей
- [`docs/LAYERS.md`](./docs/LAYERS.md) — инструкция по Shift-слоям (семантика, UI, FAQ)
- [`docs/TROUBLESHOOTING.md`](./docs/TROUBLESHOOTING.md) — двойной ввод, native, права
- [`docs/DEVICE_SUPPORT_RESEARCH.md`](./docs/DEVICE_SUPPORT_RESEARCH.md) — исследование протоколов
- [`docs/WINDOWS.md`](./docs/WINDOWS.md) — Windows-порт (W0–W7): установка, запуск, чеклист живой проверки
- [`docs/NEXT_STEPS.md`](./docs/NEXT_STEPS.md) — план развития и оценка Windows-порта
- [`RESEARCH.md`](./RESEARCH.md), [`PLAN.md`](./PLAN.md) — исходное исследование и roadmap
- [`FIXES.txt`](./FIXES.txt) — журнал всех исправлений
- [`AUDIT-2026-12-13.md`](./AUDIT-2026-12-13.md) — последний полный аудит

## Сторонние компоненты

Windows-порт FlyStation использует эти открытые проекты:

| Компонент | Версия / пин | Лицензия | Назначение |
|---|---|---|---|
| [ViGEmBus](https://github.com/nefarius/ViGEmBus) | 1.22.0 | BSD-3-Clause | Драйвер виртуального пада Xbox 360 (ядро) |
| [ViGEmClient](https://github.com/nefarius/ViGEmClient) | master `b66d02d` | MIT | Клиентская DLL (собирается из исходников, кладётся рядом с демоном) |
| [HidHide](https://github.com/nefarius/HidHide) | 1.5.230 | MIT | Скрытие физического пада от игр в виртуальных режимах |
| [Inno Setup](https://jrsoftware.org/isinfo.php) | 6 | лицензия jrsoftware | Компилятор Windows-инсталлятора |
| [iced](https://github.com/iced-rs/iced) / [wgpu](https://github.com/gfx-rs/wgpu) | — | MIT / Apache-2.0 | GUI-тулкит + GPU-рендеринг |

Проект ViGEm архивирован/EOL (сентябрь 2023), но драйверы работают на Windows 11.
Инсталляторы драйверов распространяются без изменений с официальных релизов; их лицензии
прилагаются. Сам FlyStation — MIT.

## Лицензия

**MIT** — полный текст [`LICENSE`](./LICENSE). С 2026-12-13 заменена с
GPL-3.0-or-later на максимально открытую к изменению и переиспользованию.
