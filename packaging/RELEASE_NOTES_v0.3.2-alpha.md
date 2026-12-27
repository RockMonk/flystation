# FlyStation v0.3.2-alpha

Early alpha — **Linux x86_64 + Windows 11 x64 in one release**. This is a
feature release on top of v0.3.1-alpha. The Windows binaries are **unsigned**
(SmartScreen may warn). Use at your own risk.

## What's new since v0.3.1-alpha

- **Vader 4 Pro auto-sleep timer** (fw 6.9.3.3, hardware-verified). The pad
  can now turn itself off after a period of inactivity, using the same DInput
  command 242 as the official app:
  - **GUI**: a new "Gamepad sleep timer" card on the **Settings** tab with a
    **0–30 minute slider** (step 1 min), labeled **"0 — never"** (the pad does
    not turn off while idle). Dragging only changes the draft; releasing the
    slider writes the value to the pad, confirms it by read-back and shows a
    toast. "Read from device" re-reads the current value. The value is loaded
    automatically when opening Settings and when the pad connects.
  - **CLI**:
    - `flystation-cli device-config sleep-get`
    - `flystation-cli device-config sleep-set <minutes>` — minutes `0..30`
      (`0` = never), or the official presets `60` and `180`.
  - **Protocol**: status read (15 bytes `[05 F2 03 …]`, 32-byte reply, minutes
    in `raw[5]`), write (15 bytes `[05 F2 02 <min> …]`, no ACK — confirmed by
    read-back), polled at ~1 s because the pad answers status reads at most
    once per second.
  - **Safety model**: writes go only through the daemon's
    backup → intent journal (`kind=sleep`) → write → read-back → verified
    rollback sequence, with a separate `sleep-*` backup file (1 byte) and
    crash recovery on restart. The sleep-timer gate applies only to Vader 4
    Pro (DeviceType 85/91/105). On Windows, config/LED/sleep-timer writes
    remain disabled until hardware-verified.
  - **Accepted values**: all minutes `0..=30` (0 = never) plus the official
    presets `60` and `180`; other values (e.g. 31, 59, 61, 120, 181, 255) are
    rejected by the protocol, daemon and CLI. If the official app stored a
    value above 30, the UI shows a warning and replacing it with a slider
    value writes a value in 0–30.
  - **Hardware verification (Vader 4 Pro, 2026-12-26/27)**:
    - raw HID write + status read-back confirmed for **every value 0..30**
      (plus the official presets 60/180); original value restored afterwards;
    - daemon/CLI round-trips: `17`, `0` (never), `30` confirmed by read-back,
      `42` rejected by validation, `5` restored;
    - real sleep: at 1 min the pad disconnected from USB after ~1–2 min of
      inactivity and woke on a button press; the timer value survived sleep
      and a daemon restart;
    - `0` = never: the pad stayed connected during >3 min of inactivity with
      frames still streaming at 1000 Hz;
    - crash recovery: a forged `kind=sleep` journal rolled back to the
      backed-up value and cleared the journal on daemon restart.
- **Tests and docs**: workspace test count is now **600** (sleep protocol,
  `SleepOpRunner`, IPC gate/queue, CLI labels, UI slider/draft/commit,
  mock backend); documentation and `FIXES.txt` updated in English and Russian.

## Downloads

- **Linux** — `FlyStation-0.3.2-alpha-x86_64.AppImage` (GUI + daemon + CLI).
- **Windows** — `FlyStation-windows-x64.zip` (portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, licenses,
  sample profiles, README) and `FlyStation-Setup-x64.exe` (Inno Setup
  installer: Start-menu shortcut, optional autostart, uninstaller;
  installs **ViGEmBus** (required) and **HidHide** (optional) only when
  absent, SHA256-verified; stops the running UI/daemon before
  upgrade/uninstall).

Config/LED/sleep-timer writes on Windows are unchanged: writes stay disabled
there until hardware-verified.

### Linux run

```bash
chmod +x FlyStation-0.3.2-alpha-x86_64.AppImage
./FlyStation-0.3.2-alpha-x86_64.AppImage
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

# FlyStation v0.3.2-alpha (русский)

Ранняя альфа — **Linux x86_64 + Windows 11 x64 в одном релизе**. Это
функциональный релиз поверх v0.3.1-alpha. Бинарники Windows **без подписи**
(SmartScreen может предупреждать). Используйте на свой риск.

## Что нового после v0.3.1-alpha

- **Таймер сна Vader 4 Pro** (fw 6.9.3.3, проверено на железе). Пад теперь
  может сам выключаться после периода бездействия через ту же DInput-команду
  242, что и официальное приложение:
  - **GUI**: новая карточка «Таймер сна геймпада» на вкладке **«Настройки»**
    со **слайдером 0–30 минут** (шаг 1 мин) и подписью **«0 — никогда»**
    (при 0 пад не отключается при бездействии). Перетаскивание меняет только
    черновик; отпускание ползунка записывает значение в пад, подтверждает его
    read-back и показывает тост. «Прочитать с устройства» перечитывает
    текущее значение. Значение загружается автоматически при открытии
    «Настроек» и при подключении пада.
  - **CLI**:
    - `flystation-cli device-config sleep-get`
    - `flystation-cli device-config sleep-set <минуты>` — минуты `0..30`
      (`0` = никогда) или официальные пресеты `60` и `180`.
  - **Протокол**: чтение статуса (15 байт `[05 F2 03 …]`, ответ 32 байта,
    минуты в `raw[5]`), запись (15 байт `[05 F2 02 <мин> …]`, ACK нет —
    подтверждение только read-back), опрос раз в ~1 с, так как пад отвечает
    на статус не чаще раза в секунду.
  - **Safety-модель**: запись идёт только через последовательность демона
    бэкап → журнал намерения (`kind=sleep`) → запись → read-back →
    проверенный откат, с отдельным `sleep-*` бэкапом (1 байт) и
    восстановлением после сбоя при перезапуске. Гейт таймера сна действует
    только для Vader 4 Pro (DeviceType 85/91/105). На Windows запись
    конфига/LED/таймера сна по-прежнему отключена до проверки на железе.
  - **Допустимые значения**: все минуты `0..=30` (0 = никогда) плюс
    официальные пресеты `60` и `180`; остальные (например 31, 59, 61, 120,
    181, 255) отклоняются протоколом, демоном и CLI. Если официальное
    приложение записало значение >30, UI показывает предупреждение, а
    перемещение слайдера записывает значение в диапазоне 0–30.
  - **Проверка на железе (Vader 4 Pro, 2026-12-26/27)**:
    - сырой HID: запись + read-back подтверждены для **каждого значения
      0..30** (и официальных пресетов 60/180); исходное значение
      восстановлено;
    - через демон/CLI: `17`, `0` (никогда), `30` подтверждены read-back,
      `42` отклонён валидацией, восстановлено `5`;
    - реальный сон: при 1 мин пад отключился от USB через ~1–2 мин
      бездействия и разбудился кнопкой; значение таймера пережило сон и
      перезапуск демона;
    - `0` = никогда: пад оставался подключённым >3 мин бездействия, кадры
      продолжали идти на 1000 Гц;
    - восстановление после сбоя: подложенный журнал `kind=sleep` откатился к
      значению из бэкапа, журнал очищен при перезапуске демона.
- **Тесты и документация**: в workspace теперь **600** тестов (протокол сна,
  `SleepOpRunner`, гейт/очередь IPC, подписи CLI, слайдер/черновик/запись
  UI, mock-бэкенд); документация и `FIXES.txt` обновлены на английском и
  русском.

## Загрузка

- **Linux** — `FlyStation-0.3.2-alpha-x86_64.AppImage` (GUI + демон + CLI).
- **Windows** — `FlyStation-windows-x64.zip` (portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, лицензии,
  примеры профилей, README) и `FlyStation-Setup-x64.exe` (инсталлятор Inno
  Setup: ярлык в Пуске, опциональный автозапуск, uninstall; ставит
  **ViGEmBus** (обязателен) и **HidHide** (опционально) только если
  отсутствуют, с SHA256-проверкой; останавливает работающие UI/демон перед
  обновлением/удалением).

Ограничения записи конфига/LED/таймера сна на Windows без изменений: запись
там остаётся отключённой до проверки на железе.

### Запуск в Linux

```bash
chmod +x FlyStation-0.3.2-alpha-x86_64.AppImage
./FlyStation-0.3.2-alpha-x86_64.AppImage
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
