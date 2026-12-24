# FlyStation v0.3.1-alpha

Early alpha — **Linux x86_64 + Windows 11 x64 in one release**. This is a
fix release on top of v0.3.0-alpha. The Windows binaries are **unsigned**
(SmartScreen may warn). Use at your own risk.

## Fixes and changes since v0.3.0-alpha

- **Vader 4 Pro LED now persists across pad power-off/on** (fw 6.9.3.3,
  owner-confirmed on hardware through the daemon, 2026-12-24). The write
  sequence follows the official DInput `BuildDataAndWrite`: the full
  840-byte main config is read and re-sent unchanged (84/84 parcels,
  command 234), then a 500 ms pause, then the full 500-byte LED blob
  (50/50 parcels, command 231), followed by read-back. Rollback and
  journal recovery use the same sequence. The backup → intent journal →
  write → read-back → verified rollback safety model is unchanged, and
  the prelude applies only to Vader 4 Pro.
- **Config reading no longer appears to hang for minutes.** The UI now
  polls the daemon every 250 ms while it answers that the config is being
  read, until the summary or a real error arrives (up to 180 s; `force`
  is sent only with the first request). LED-write waiting in the UI and
  config read/write timeouts in the CLI were raised to 180 s.
- **Writes survive a dead ACK channel without minute-long stalls.**
  After 3 consecutive packets without an ACK, the remaining packets of
  the write session are sent once each with 20 ms spacing. Read-back
  still decides the result, with rollback on mismatch.
- **Vader 2 / 2 Pro LED fixes:** steady lighting uses mode 0
  (owner-confirmed 2026-12-23), streamlined speed was remapped slower,
  and the reader tops up packets lost on the 2.4G link across repeated
  transfers, so a write can take about 10–20 s and still verify.
- **Vader 4 Pro streamlined maximum speed** no longer enters the
  firmware turbo mode: `loop_time` is clamped to at least 1.
- **Tray and window behavior:** tray icon with a right-click exit,
  close-to-tray, and corrected close behavior on Wayland.
- **Gyro and rumble feedback fixes:** Vader 4 Pro gyro axis signs follow
  the Vader 2 / Switch Pro convention (owner-confirmed 2026-12-22),
  stick precision uses its full range, and rumble bindings work with
  zones.
- Documentation was synchronized with the hardware-verified state
  (README, troubleshooting, next steps, in English and Russian).

## Downloads

- **Linux** — `FlyStation-0.3.1-alpha-x86_64.AppImage` (GUI + daemon + CLI).
- **Windows** — `FlyStation-windows-x64.zip` (portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, licenses,
  sample profiles, README) and `FlyStation-Setup-x64.exe` (Inno Setup
  installer: Start-menu shortcut, optional autostart, uninstaller;
  installs **ViGEmBus** (required) and **HidHide** (optional) only when
  absent, SHA256-verified; stops the running UI/daemon before
  upgrade/uninstall).

Config/LED write restrictions on Windows are unchanged: writes stay
disabled there until hardware-verified.

### Linux run

```bash
chmod +x FlyStation-0.3.1-alpha-x86_64.AppImage
./FlyStation-0.3.1-alpha-x86_64.AppImage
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
and the **ViGEmBus** driver for the virtual Xbox 360 pad (**HidHide** to
hide the physical pad in virtual modes — the installer handles both).
Keep `ViGEmClient.dll` next to `flystationd.exe`. Bundled `profiles\` are
samples — copy them to `%APPDATA%\flystation\profiles`. Full details:
`docs/WINDOWS.en.md` / `docs/WINDOWS.md`.

---

# FlyStation v0.3.1-alpha (русский)

Ранняя альфа — **Linux x86_64 + Windows 11 x64 в одном релизе**. Это
исправляющий релиз поверх v0.3.0-alpha. Бинарники Windows **без подписи**
(SmartScreen может предупреждать). Используйте на свой риск.

## Исправления и изменения после v0.3.0-alpha

- **Подсветка Vader 4 Pro теперь сохраняется после выключения и включения
  пада** (fw 6.9.3.3, подтверждено владельцем на железе через демон
  2026-12-24). Последовательность записи повторяет официальный DInput
  `BuildDataAndWrite`: полный основной конфиг 840 Б читается и повторно
  отправляется без изменений (84/84 пакетов, команда 234), пауза 500 мс,
  затем полный LED-блоб 500 Б (50/50 пакетов, команда 231) и проверка
  read-back. Откат и восстановление из журнала проходят ту же
  последовательность. Safety-модель «бэкап → журнал намерения → запись →
  read-back → проверенный откат» сохранена, prelude применяется только к
  Vader 4 Pro.
- **Чтение конфига больше не выглядит зависшим на минуты.** UI опрашивает
  демона каждые 250 мс, пока тот отвечает, что конфиг читается, до сводки
  или реальной ошибки (до 180 с; `force` передаётся только в первом
  запросе). Ожидание записи LED в UI и таймауты чтения/записи в CLI
  увеличены до 180 с.
- **Запись при мёртвом канале ACK больше не тянется минутами.** После трёх
  пакетов подряд без ACK оставшиеся пакеты сессии записи отправляются по
  одному разу с паузой 20 мс. Результат по-прежнему решает read-back, при
  несовпадении выполняется откат.
- **Исправления LED Vader 2 / 2 Pro:** статичная подсветка использует
  режим 0 (подтверждено владельцем 2026-12-23), скорость streamlined
  сдвинута в медленную сторону, ридер добирает потерянные по 2.4G пакеты
  повторными передачами, поэтому запись может занимать около 10–20 с и
  всё равно проходит проверку.
- **Максимальная скорость streamlined на Vader 4 Pro** больше не включает
  турбо-режим прошивки: `loop_time` ограничивается снизу единицей.
- **Трей и поведение окна:** значок в трее с выходом по ПКМ, close-to-tray
  и исправленное закрытие окна на Wayland.
- **Исправления по обратной связи о gyro и вибрации:** знаки осей gyro
  Vader 4 Pro следуют конвенции Vader 2 / Switch Pro (подтверждено
  владельцем 2026-12-22), точность стика использует полный диапазон,
  привязки вибрации работают с зонами.
- Документация синхронизирована с подтверждённым на железе состоянием
  (README, troubleshooting, next steps, на английском и русском).

## Загрузка

- **Linux** — `FlyStation-0.3.1-alpha-x86_64.AppImage` (GUI + демон + CLI).
- **Windows** — `FlyStation-windows-x64.zip` (portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, лицензии,
  примеры профилей, README) и `FlyStation-Setup-x64.exe` (инсталлятор Inno
  Setup: ярлык в Пуске, опциональный автозапуск, uninstall; ставит
  **ViGEmBus** (обязателен) и **HidHide** (опционально) только если
  отсутствуют, с SHA256-проверкой; останавливает работающие UI/демон перед
  обновлением/удалением).

Ограничения записи конфига/LED на Windows без изменений: запись там
остаётся отключённой до проверки на железе.

### Запуск в Linux

```bash
chmod +x FlyStation-0.3.1-alpha-x86_64.AppImage
./FlyStation-0.3.1-alpha-x86_64.AppImage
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
драйвер **ViGEmBus** для виртуального пада Xbox 360 (**HidHide** для
скрытия физического пада в виртуальных режимах — инсталлятор ставит оба).
`ViGEmClient.dll` держать рядом с `flystationd.exe`. Вложенные `profiles\` —
примеры: скопируйте их в `%APPDATA%\flystation\profiles`. Подробности:
`docs/WINDOWS.md` / `docs/WINDOWS.en.md`.
