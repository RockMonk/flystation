# FlyStation v0.4.0-alpha

Early alpha — **Linux x86_64 + Windows 11 x64 in one release**. This release
enables the Flydigi config/LED/sleep write path on Windows (hardware-verified
there on 2027-01-01), adds Sony controller sessions on Windows, and lands the
UI performance work and the audit fixes from 2026-12-30/31. The Windows
binaries are **unsigned** (SmartScreen may warn). Use at your own risk.

## What's new since v0.3.5-alpha

- **Windows: Flydigi config/LED/sleep writes enabled.** The Windows safety
  gate is removed after hardware verification on Vader 4 Pro (fw 6.9.3.3):
  config writes with backup/journal and read-back, LED writes (steady colour,
  persistence across a power cycle), and the sleep timer (`sleep-get`/
  `sleep-set`, real sleep/wake with the value preserved).
- **Windows: Sony sessions.** DualShock 4 / DualSense / DualSense Edge over
  hidapi (no kernel driver needed): buttons, sticks, triggers, D-pad,
  gyro/accel and rumble reports. **Experimental** — not verified on a real
  Sony pad yet.
- **Windows: the daemon's own virtual XInput pad is hidden** from the device
  list and selector, so it can never be picked as a physical gamepad.
- **UI performance.** The pad diagram and icon geometry are cached and
  redrawn only when their inputs change; `LiveState` updates are deduplicated
  by a quantized key; the gamepad poll interval adapts (33 → 200 ms). Window
  resize on Linux is smooth: mailbox present mode, 8px size quantization for
  the diagram cache, and throttled `WindowResized` (64px steps / breakpoints).
- **Audit fixes (2026-12-30/31).** Durable backup/journal (tmp → fsync →
  rename → directory fsync) for device-config and sleep operations; unique
  sanitized profile file names (a collision creates `foo-2.toml`, never
  overwrites another profile); a unified `ProfileStore`; typed IPC error codes
  and a `Snapshot` fast path; the rumble library now distinguishes a missing
  file from a corrupt one (corrupt → error, mutations rejected); the AppImage
  tool is pinned by SHA-256; fault-injection tests added.
- **CLI** polls with exponential backoff (250 ms → 2 s ceiling).
- **Dependency security.** `zbus` updated to 5.19.3, fixing RUSTSEC-2026-0752
  (D-Bus service deadlock). `cargo deny check` is clean.
- **All Linux hardware checks are closed**: tray close-to-tray behaviour, the
  new LED streamlined range (Vader 2), gyro signs including roll (Vader 4
  Pro), and daemon CPU ~0.1% at idle. The workspace is covered by **638
  automated tests**.

## Known limitations

- Windows: the streamlined LED effect and the sleep-timer slider in the UI
  still await a live check (steady LED, power-cycle persistence and real
  sleep/wake are verified).
- Sony sessions are experimental (no Sony pad available for verification);
  Apex 4 and Vader 3 Pro remain experimental.
- Windows binaries are unsigned — SmartScreen may warn; code signing is not
  planned.
- The Vader 2 sleep timer remains unavailable: the pad does not answer the
  status request, so no sleep value is written without a readable status.

## Downloads

- **Linux** — `FlyStation-0.4.0-alpha-x86_64.AppImage` (GUI + daemon + CLI).
- **Windows** — `FlyStation-windows-x64.zip` (portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, licenses,
  sample profiles, README) and `FlyStation-Setup-x64.exe` (Inno Setup
  installer: Start-menu shortcut, optional autostart, uninstaller; installs
  **ViGEmBus** when absent and **HidHide** when absent, with SHA256-verified
  driver installers; stops the running UI/daemon before upgrade/uninstall).

### Linux run

```bash
chmod +x FlyStation-0.4.0-alpha-x86_64.AppImage
./FlyStation-0.4.0-alpha-x86_64.AppImage
```

Needs a desktop session (X11/Wayland client libraries come from the host).
For full functionality install the contrib files once (udev rule, root
helper, environment.d) — see the README. The AppImage does not install
system integration.

### Windows run

```powershell
flystation-ui.exe                 # GUI (auto-starts the daemon)
flystation-cli.exe info           # device info
flystation-cli.exe status         # daemon status
flystation-cli.exe stop           # graceful daemon shutdown
```

Requires Windows 11 x64, a Flydigi pad in DInput / XInput / Switch mode,
and the **ViGEmBus** driver for the virtual Xbox 360 pad (**HidHide** hides
the physical pad in HID modes — the installer handles both). Keep
`ViGEmClient.dll` next to `flystationd.exe`. Bundled `profiles\` are samples
— copy them to `%APPDATA%\flystation\profiles`. Full details:
`docs/WINDOWS.en.md` / `docs/WINDOWS.md`.

---

# FlyStation v0.4.0-alpha (русский)

Ранняя альфа — **Linux x86_64 + Windows 11 x64 в одном релизе**. Этот релиз
включает запись config/LED/таймера сна Flydigi на Windows (проверена на железе
2027-01-01), добавляет Sony-сессии на Windows, а также производительность
интерфейса и исправления аудита от 2026-12-30/31. Бинарники Windows **без
подписи** (SmartScreen может предупреждать). Используйте на свой риск.

## Что нового после v0.3.5-alpha

- **Windows: запись config/LED/таймера сна Flydigi включена.** Гейт безопасности
  снят после проверки на железе (Vader 4 Pro, fw 6.9.3.3): запись конфигурации
  с бэкапом/журналом и read-back, запись LED (ровный цвет, сохранение после
  выключения/включения пада) и таймер сна (`sleep-get`/`sleep-set`, реальный
  сон/пробуждение с сохранением значения).
- **Windows: Sony-сессии.** DualShock 4 / DualSense / DualSense Edge через
  hidapi (без драйвера ядра): кнопки, стики, триггеры, D-pad, гироскоп/
  акселерометр и отчёты вибрации. **Experimental** — на живом Sony-паде пока
  не проверялись.
- **Windows: собственный виртуальный XInput-пад демона скрыт** из списка
  устройств и селектора — его нельзя выбрать как физический геймпад.
- **Производительность UI.** Геометрия диаграммы геймпада и иконок кэшируется
  и перерисовывается только при изменении входных данных; обновления
  `LiveState` дедуплицируются по квантованному ключу; интервал опроса
  геймпада адаптивный (33 → 200 мс). Ресайз окна на Linux стал плавным:
  режим mailbox, квантование размера диаграммы по сетке 8px и троттлинг
  `WindowResized` (шаг 64px / брейкпоинты).
- **Исправления аудита (2026-12-30/31).** Durable бэкап/журнал (tmp → fsync →
  rename → fsync каталога) для операций с конфигурацией устройства и сном;
  уникальные sanitization-имена файлов профилей (коллизия создаёт
  `foo-2.toml`, чужой профиль не перезаписывается); единый `ProfileStore`;
  типизированные коды ошибок IPC и fast-path `Snapshot`; rumble-библиотека
  различает отсутствующий и битый файл (битый → ошибка, мутации отклоняются);
  инструмент AppImage закреплён по SHA-256; добавлены fault-injection-тесты.
- **CLI** опрашивает демон с экспоненциальным backoff (250 мс → потолок 2 с).
- **Безопасность зависимостей.** `zbus` обновлён до 5.19.3 — закрыт
  RUSTSEC-2026-0752 (deadlock D-Bus-сервиса). `cargo deny check` чист.
- **Все живые проверки Linux закрыты**: close-to-tray в трее, новый диапазон
  LED streamlined (Vader 2), знаки гироскопа включая roll (Vader 4 Pro) и
  CPU демона ~0,1% в простое. Workspace покрыт **638 автоматическими тестами**.

## Известные ограничения

- Windows: эффект streamlined LED и слайдер таймера сна в UI ещё ожидают
  живой проверки (ровный LED, персистентность после power-cycle и реальный
  сон/пробуждение проверены).
- Sony-сессии experimental (нет Sony-пада для проверки); Apex 4 и Vader 3 Pro
  остаются experimental.
- Бинарники Windows без подписи — SmartScreen может предупреждать; подпись
  кода не планируется.
- Таймер сна Vader 2 недоступен: пад не отвечает на запрос статуса, поэтому
  значение сна не записывается без читаемого статуса.

## Загрузка

- **Linux** — `FlyStation-0.4.0-alpha-x86_64.AppImage` (GUI + демон + CLI).
- **Windows** — `FlyStation-windows-x64.zip` (portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, лицензии,
  примеры профилей, README) и `FlyStation-Setup-x64.exe` (инсталлятор Inno
  Setup: ярлык в Пуске, опциональный автозапуск, uninstall; ставит
  **ViGEmBus** и **HidHide**, если соответствующие службы отсутствуют, с
  SHA256-проверкой установщиков драйверов; останавливает работающие UI/демон
  перед обновлением/удалением).

### Запуск в Linux

```bash
chmod +x FlyStation-0.4.0-alpha-x86_64.AppImage
./FlyStation-0.4.0-alpha-x86_64.AppImage
```

Нужна графическая сессия (клиентские библиотеки X11/Wayland берутся из
хоста). Для полной функциональности установите contrib-файлы (udev-правило,
root-помощник, environment.d) — см. README. AppImage не устанавливает
системную интеграцию.

### Запуск в Windows

```powershell
flystation-ui.exe                 # GUI (сам запускает демон)
flystation-cli.exe info           # информация об устройстве
flystation-cli.exe status         # статус демона
flystation-cli.exe stop           # корректная остановка демона
```

Нужны Windows 11 x64, пад Flydigi в режиме DInput / XInput / Switch и
драйвер **ViGEmBus** для виртуального пада Xbox 360 (**HidHide** скрывает
физический пад в HID-режимах — инсталлятор ставит оба). `ViGEmClient.dll`
держать рядом с `flystationd.exe`. Вложенные `profiles\` — примеры:
скопируйте их в `%APPDATA%\flystation\profiles`. Подробности:
`docs/WINDOWS.md` / `docs/WINDOWS.en.md`.
