# FlyStation v0.1.1-alpha — Windows 11 x64

Early alpha. The Windows port (stages W0–W7) is hardware-verified on Windows 11 with a
Flydigi Vader 4 Pro (2.4G dongle and USB; DInput, XInput and Switch Pro modes, including
Bluetooth). 426 automated tests; clippy/fmt clean.
The binaries are **unsigned** — Windows SmartScreen may warn. Use at your own risk.

## Downloads

- **`FlyStation-Setup-x64.exe`** — Inno Setup installer. Installs to
  `%ProgramFiles%\FlyStation`, Start-menu shortcut, optional autostart, uninstaller.
  Bundles `ViGEmClient.dll`; installs **ViGEmBus** (required) and **HidHide** (optional)
  only when the matching service is absent.
- **`FlyStation-windows-x64.zip`** — portable: `flystationd.exe`, `flystation-ui.exe`,
  `flystation-cli.exe`, `ViGEmClient.dll`, licenses, profiles, README. Keep
  `ViGEmClient.dll` next to `flystationd.exe`.

## Requirements

- Windows 11 x64.
- Flydigi pad in **DInput mode** (2.4G dongle `04b4:2412` or USB), **XInput mode** or
  **Switch mode** — all three are read by the daemon.
- **ViGEmBus** driver for the virtual Xbox 360 pad; **HidHide** to hide the physical pad
  from games in virtual modes (the installer handles both). XInput pads cannot be hidden
  by HidHide (they are not HID) — in xinput→xinput mode the game sees both pads.

## What's in the Windows port (W0–W7)

- **W0** — workspace builds for `x86_64-pc-windows-msvc`; headless GUI smoke; CI matrix.
- **W1** — daemon reads Flydigi V1 via hidapi (pure-Rust `windows-native`); discovery by
  usage page `0xFFA0`; `info`/`dump`/`buttons`; named-pipe IPC with per-user DACL + SID check.
- **W2** — virtual Xbox 360 pad via **ViGEmBus**; keyboard/mouse via **SendInput**;
  end-to-end remap, Key/MouseButton, gyro→mouse, GUIDE bit, profile slots.
- **W3** — 4 independent rumble channels (L/R grips, LT/RT triggers); game FF end-to-end
  with auto-stop; rumble-pattern preview (IPC/UI).
- **W4** — **HidHide** hides the physical pad in virtual modes (persistent blacklist,
  daemon/CLI whitelist, restore on native/exit).
- **W5** — **WM_DEVICECHANGE** hotplug: instant connect/disconnect, ~120 ms reconnect
  (polling fallback).
- **W6** — Inno Setup installer + portable ZIP, published as CI artifacts.
- **W7a** — XInput session: the pad in XInput mode is an XUSB device (not HID); read via
  `xinput1_4.dll` (`XInputGetStateEx` for the GUIDE bit), ~420 Hz, rumble via
  `XInputSetState`, game FF; the daemon's own virtual pad is identified by a probe report.
- **W7b** — Switch Pro session (the pad in Switch mode, USB or Bluetooth): hidapi init
  (handshake/IMU/vibration/SPI stick calibration, report mode 0x30), calibrated sticks,
  gyro→mouse, HD-rumble with 50 ms refresh, HidHide hiding, instant hotplug.
- The UI runs **without a console window** (GUI subsystem); the daemon spawned by the UI
  is windowless too.

## Third-party components

ViGEmBus 1.22.0 (BSD-3-Clause), ViGEmClient master `b66d02d` (MIT, built from source),
HidHide 1.5.230 (MIT), Inno Setup 6 (jrsoftware license), iced/wgpu (MIT/Apache-2.0).
The ViGEm project is archived/EOL but works on Windows 11. Driver installers are
redistributed unmodified from official releases; licenses ship alongside.

## Run

```powershell
flystation-ui.exe                 # GUI (auto-starts the daemon)
flystation-cli.exe info           # device info
flystation-cli.exe status         # daemon status
```

Full details: `docs/WINDOWS.en.md` / `docs/WINDOWS.md`.

---

# FlyStation v0.1.1-alpha — Windows 11 x64 (русский)

Ранняя альфа. Windows-порт (этапы W0–W7) проверен на железе: Windows 11 + Flydigi
Vader 4 Pro (донгл 2.4G и USB; режимы DInput, XInput и Switch Pro, включая Bluetooth).
426 автотестов; clippy/fmt чистые. Бинарники **не подписаны** — возможен SmartScreen.
Используйте на свой риск.

## Загрузка

- **`FlyStation-Setup-x64.exe`** — инсталлятор Inno Setup. Ставит в
  `%ProgramFiles%\FlyStation`, ярлык в Пуске, опциональный автозапуск, uninstall.
  Содержит `ViGEmClient.dll`; ставит **ViGEmBus** (обязателен) и **HidHide** (опционально)
  только если соответствующая служба отсутствует.
- **`FlyStation-windows-x64.zip`** — portable: `flystationd.exe`, `flystation-ui.exe`,
  `flystation-cli.exe`, `ViGEmClient.dll`, лицензии, профили, README. `ViGEmClient.dll`
  держать рядом с `flystationd.exe`.

## Требования

- Windows 11 x64.
- Пад Flydigi в **режиме DInput** (донгл 2.4G `04b4:2412` или USB), **XInput** или
  **Switch** — все три режима читаются демоном.
- Драйвер **ViGEmBus** для виртуального пада Xbox 360; **HidHide** для скрытия физического
  пада от игр в виртуальных режимах (инсталлятор ставит оба). XInput-пады HidHide скрыть
  не может (это не HID) — в режиме xinput→xinput игра видит оба пада.

## Состав Windows-порта (W0–W7)

- **W0** — сборка под `x86_64-pc-windows-msvc`; headless GUI smoke; CI-матрица.
- **W1** — демон читает Flydigi V1 через hidapi (чистый Rust `windows-native`); discovery
  по usage page `0xFFA0`; `info`/`dump`/`buttons`; named-pipe IPC с DACL + проверкой SID.
- **W2** — виртуальный пад Xbox 360 через **ViGEmBus**; клавиатура/мышь через **SendInput**;
  сквозной ремап, Key/MouseButton, gyro→мышь, GUIDE-бит, слоты профилей.
- **W3** — 4 независимых канала вибрации (L/R рукоятки, LT/RT триггеры); игровой FF
  end-to-end с авто-стопом; превью паттернов вибрации (IPC/UI).
- **W4** — **HidHide** скрывает физический пад в виртуальных режимах (persistent blacklist,
  whitelist демона/CLI, восстановление при native/выходе).
- **W5** — hotplug **WM_DEVICECHANGE**: мгновенное подключение/отключение, ~120 мс
  переподключение (polling-fallback).
- **W6** — инсталлятор Inno Setup + portable ZIP, публикуются как CI-артефакты.
- **W7a** — XInput-сессия: пад в XInput-режиме — XUSB-устройство (не HID); чтение через
  `xinput1_4.dll` (`XInputGetStateEx` для GUIDE-бита), ~420 Гц, вибрация через
  `XInputSetState`, игровой FF; собственный виртуальный пад определяется probe-отчётом.
- **W7b** — Switch Pro-сессия (пад в Switch-режиме, USB или Bluetooth): hidapi-инициализация
  (handshake/IMU/вибрация/SPI-калибровка стиков, режим 0x30), калиброванные стики,
  gyro→мышь, HD-rumble с освежением 50 мс, скрытие HidHide, мгновенный hotplug.
- UI работает **без консольного окна** (GUI-подсистема); демон из UI тоже без окна.

## Сторонние компоненты

ViGEmBus 1.22.0 (BSD-3-Clause), ViGEmClient master `b66d02d` (MIT, сборка из исходников),
HidHide 1.5.230 (MIT), Inno Setup 6 (лицензия jrsoftware), iced/wgpu (MIT/Apache-2.0).
Проект ViGEm архивирован/EOL, но работает на Windows 11. Инсталляторы драйверов
распространяются без изменений с официальных релизов; лицензии прилагаются.

## Запуск

```powershell
flystation-ui.exe                 # GUI (сам запускает демон)
flystation-cli.exe info           # информация об устройстве
flystation-cli.exe status         # статус демона
```

Подробности: `docs/WINDOWS.md` / `docs/WINDOWS.en.md`.