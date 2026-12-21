# FlyStation v0.3.0-alpha

Early alpha — **Linux x86_64 + Windows 11 x64 in one release**. 559 automated
tests; clippy `-D warnings` and fmt clean on both `linux-gnu` and
`windows-msvc`. Hardware-verified paths are listed in the README; other device
paths are experimental. Device-config/LED writes follow a backup → write →
read-back → rollback safety model and stay disabled on models that are not
hardware-verified. The Windows binaries are **unsigned** (SmartScreen may warn).
Use at your own risk.

Includes everything from v0.2.0-alpha.

## Highlights since v0.2.0-alpha

- **Multiple gamepads — active-pad switcher** (new): the daemon now sees **all
  connected pads** (Flydigi V1 / Switch Pro / XInput / Sony). With more than one
  pad connected, a switcher appears in the top bar: **Auto** (the historical
  priority V1 → Switch → XInput → Sony) or a **specific pad** (the active one is
  marked; identical models get a short path tail / XInput slot to tell them
  apart). The active output is always a **single** pad — switching ends the
  current session and opens the chosen one, picking a profile for it by device
  type. Selecting the already-active pad does not restart the session; an
  unplugged selection falls back to Auto. With one pad the UI is unchanged.
- **Independent Save / Apply / Discard** (new): the three buttons live at the
  bottom of the left block, above the service status, and appear on any change.
  **Apply** sends the settings to the gamepad but does **not save** them (it then
  disables until the next edit); **Save** writes the profile to disk but does
  **not apply** it; **Discard** restores the saved version and is active only
  when there are unsaved changes. Saved and applied are tracked as two separate
  baselines, so you always know what is on disk vs what the pad is running.
- **Profile logic overhaul**: the active profile is identified by its **file
  stem** (two files with the same internal `name` are different profiles);
  applying from the list loads it into the editor draft. The daemon
  **auto-selects / creates / switches** a profile per device type — if none
  matches it creates and applies `<device>-basic`. Unsaved edits are preserved
  on a device switch (with a warning). Sticks and Triggers are split into
  separate tabs; a profile can be retargeted to the connected device after a
  pad mode switch.
- **Gyro → stick precision** (new):
  - Target stick **side** (left/right), **merge** mode (replace / add on top of
    the physical stick), a dt-based **jitter ↔ smooth** filter, a deflection
    **deadzone** and a response **curve** (<1 boosts small movements).
  - **Game-channel compensation** (`game_deadzone` / `game_curve`, presets
    "console" ≈ 0.15/2 and "linear" ≈ 0.05/1) cancels the game's own stick
    deadzone + curve so small gyro movements are not swallowed.
  - **dt-based front smoothing** — the feel no longer depends on the report rate
    (100/200/1000 Hz); `smoothing = 0` is raw / minimum latency.
  - **Small-movement precision** `stick_precision` (0–1, new): the sensor
    quantizes pitch/yaw in ~2.2 °/s steps and the default 3 °/s input deadzone
    sits above that, clipping the finest real turn. `stick_precision` lowers the
    effective input deadzone and softens it into a smooth knee so small rates
    fade in continuously instead of all-or-nothing. Honest limit: software cannot
    create resolution below the sensor's ~2.2 °/s step; for the finest aim lower
    `deadzone_dps` alongside it (trade-off: more rest noise, averaged by
    smoothing). Stick target only; the mouse path is unchanged.
- **Output-mode truth**: status now publishes the applied `output_device`,
  virtual-pad presence and any creation error; the UI shows native-semantics
  banners and an apply toast; the CLI gained gyro-stick flags and a "best
  output" report.

## Device & protocol support

The daemon reads **four input protocols**:

- **Flydigi V1 (DInput)** — Vader 4 Pro (2.4G dongle `04b4:2412` / USB), Apex 4,
  Vader 3 Pro / Vader 2 family. Full remapping, gyro, Shift layers, combos,
  zones, radial menu, rumble; LED & config writes on hardware-verified models
  (other V1 models are read-only until verified).
- **XInput** — Vader 4 Pro in XInput mode (`045e:028e`) and generic XInput pads
  (Linux evdev/xpad; Windows `XInputGetStateEx`). Buttons/sticks/triggers, Xbox
  layout, profile separation, rumble. An XInput pad cannot be hidden by HidHide
  (it is not HID), so in xinput→xinput mode the game sees both pads.
- **Switch Pro** — Vader 4 Pro in Switch mode (incl. Bluetooth `057e:2009`) and
  the Nintendo Switch Pro Controller (USB / Bluetooth). Buttons, D-pad, sticks,
  HD rumble and IMU gyro→mouse/stick.
- **Sony** — DualShock 4 / DualSense / DualSense Edge via the kernel
  `hid-playstation` driver (Linux evdev + motion sensors); Edge paddles → M1–M4.

**Output** is independent of the input protocol: a virtual Xbox 360 pad (uinput /
ViGEmBus), a Switch Pro Controller (uhid), or mouse/keyboard. On **Windows** the
Flydigi V1 family, XInput pads and Switch Pro controllers are read; Sony input
sessions are Linux-only. Hardware-verified: Vader 4 Pro in DInput / XInput /
Switch Pro modes on Linux and Windows 11; Switch Pro USB and Sony are implemented
but not yet live-tested. Config/LED writes stay disabled on models that are not
hardware-verified.

## Downloads

- **Linux** — `FlyStation-0.3.0-alpha-x86_64.AppImage` (GUI + daemon + CLI).
- **Windows** — `FlyStation-windows-x64.zip` (portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, licenses, sample
  profiles, README) and `FlyStation-Setup-x64.exe` (Inno Setup installer:
  Start-menu shortcut, optional autostart, uninstaller; installs **ViGEmBus**
  (required) and **HidHide** (optional) only when absent, SHA256-verified;
  stops the running UI/daemon before upgrade/uninstall).

### Linux run

```bash
chmod +x FlyStation-0.3.0-alpha-x86_64.AppImage
./FlyStation-0.3.0-alpha-x86_64.AppImage
```

Needs a desktop session (X11/Wayland client libraries come from the host). For
full functionality install the contrib files once (udev rule, root helper,
environment.d) — see the README. The AppImage does not install system
integration.

### Windows run

```powershell
flystation-ui.exe                 # GUI (auto-starts the daemon)
flystation-cli.exe info           # device info
flystation-cli.exe status         # daemon status
flystation-cli.exe stop           # graceful daemon shutdown
```

Requires Windows 11 x64, a Flydigi pad in DInput / XInput / Switch mode, and the
**ViGEmBus** driver for the virtual Xbox 360 pad (**HidHide** to hide the
physical pad in virtual modes — the installer handles both). Keep
`ViGEmClient.dll` next to `flystationd.exe`. Bundled `profiles\` are samples —
copy them to `%APPDATA%\flystation\profiles`. XInput pads cannot be hidden by
HidHide (they are not HID). Full details: `docs/WINDOWS.en.md` / `docs/WINDOWS.md`.

---

# FlyStation v0.3.0-alpha (русский)

Ранняя альфа — **Linux x86_64 + Windows 11 x64 в одном релизе**. 559 автотестов;
clippy `-D warnings` и fmt чистые на обоих таргетах (`linux-gnu` и
`windows-msvc`). Проверенные на железе пути перечислены в README; остальные пути
устройств — experimental. Запись конфигурации устройства/LED идёт по модели
безопасности backup → write → read-back → rollback и остаётся отключённой на
моделях, не проверенных на железе. Windows-бинарники **не подписаны** (возможен
SmartScreen). Используйте на свой риск.

Включает всё из v0.2.0-alpha.

## Главное относительно v0.2.0-alpha

- **Несколько геймпадов — переключатель активного пада** (новое): демон видит
  **все подключённые пады** (Flydigi V1 / Switch Pro / XInput / Sony). При более
  чем одном паде в топбаре появляется переключатель: **Авто** (прежний приоритет
  V1 → Switch → XInput → Sony) или **конкретный пад** (активный помечен; для
  одинаковых моделей добавляется короткий хвост пути / слот XInput). Активный
  вывод всегда **один** — переключение завершает текущую сессию и открывает
  выбранный пад, подбирая под него профиль по типу устройства. Выбор уже
  активного пада не перезапускает сессию; отключённый выбор возвращается в Авто.
  При одном паде интерфейс не меняется.
- **Независимые Сохранить / Применить / Сбросить** (новое): три кнопки внизу
  левого блока, над статусом сервиса, появляются при любых изменениях.
  **Применить** отправляет настройки на геймпад, но **не сохраняет** их (затем
  гаснет до следующей правки); **Сохранить** записывает профиль на диск, но **не
  применяет** его; **Сбросить** возвращает сохранённую версию и активна только
  при несохранённых правках. Сохранённое и применённое отслеживаются как два
  отдельных baseline — всегда видно, что на диске и что бежит на паде.
- **Переработка логики профилей**: активный профиль определяется **стемом файла**
  (два файла с одинаковым внутренним `name` — разные профили); применение из
  списка загружает его в черновик редактора. Демон **авто-выбирает / создаёт /
  переключает** профиль под тип устройства — если нет подходящего, создаёт и
  применяет `<device>-basic`. Несохранённые правки сохраняются при смене
  устройства (с предупреждением). Стики и Триггеры разнесены по вкладкам;
  профиль можно перепривязать к подключённому устройству после смены режима пада.
- **Точность gyro → стик** (новое):
  - **Сторона** целевого стика (левый/правый), режим **слияния** (заменить /
    добавить поверх физического стика), dt-based фильтр **jitter ↔ smooth**,
    **зона отклонения** и **кривая отклика** (<1 усиливает мелкие движения).
  - **Компенсация канала игры** (`game_deadzone` / `game_curve`, пресеты
    «консольная» ≈ 0.15/2 и «линейная» ≈ 0.05/1) гасит собственную мёртвую зону и
    кривую стика в игре, чтобы мелкие движения гироскопа не терялись.
  - **dt-based фронтовое сглаживание** — ощущение не зависит от частоты репортов
    (100/200/1000 Гц); `smoothing = 0` — raw / минимальная задержка.
  - **Точность мелких движений** `stick_precision` (0–1, новое): сенсор квантует
    pitch/yaw с шагом ~2.2 °/с, а дефолтная входная зона 3 °/с стоит выше и
    обрезает самый мелкий реальный поворот. `stick_precision` снижает эффективную
    входную зону и смягчает её в плавный knee, так что мелкие скорости входят
    непрерывно, а не «всё или ничего». Честный предел: софт не создаёт разрешение
    ниже шага сенсора ~2.2 °/с; для самого тонкого прицела снижайте `deadzone_dps`
    вместе с ним (цена — больший шум покоя, усредняется сглаживанием). Только для
    цели «стик»; путь мыши не изменён.
- **Правда о режиме вывода**: статус публикует применённый `output_device`,
  наличие виртуального пада и ошибку создания; UI показывает баннеры нативной
  семантики и тост применения; CLI получил флаги gyro-stick и отчёт «лучший
  вывод».

## Поддержка устройств и протоколов

Демон читает **четыре входных протокола**:

- **Flydigi V1 (DInput)** — Vader 4 Pro (донгл 2.4G `04b4:2412` / USB), Apex 4,
  семейство Vader 3 Pro / Vader 2. Полный ремап, gyro, Shift-слои, комбо, зоны,
  радиальное меню, вибрация; запись LED и конфига на проверенных на железе
  моделях (остальные V1 — только чтение до проверки).
- **XInput** — Vader 4 Pro в режиме XInput (`045e:028e`) и обычные XInput-пады
  (Linux evdev/xpad; Windows `XInputGetStateEx`). Кнопки/стики/триггеры,
  раскладка Xbox, разделение профилей, вибрация. XInput-пад нельзя скрыть через
  HidHide (это не HID), поэтому в режиме xinput→xinput игра видит оба пада.
- **Switch Pro** — Vader 4 Pro в режиме Switch (включая Bluetooth `057e:2009`) и
  Nintendo Switch Pro Controller (USB / Bluetooth). Кнопки, D-pad, стики,
  HD-вибрация и IMU gyro→мышь/стик.
- **Sony** — DualShock 4 / DualSense / DualSense Edge через ядерный драйвер
  `hid-playstation` (Linux evdev + датчики движения); лопатки Edge → M1–M4.

**Вывод** не зависит от входного протокола: виртуальный пад Xbox 360 (uinput /
ViGEmBus), Switch Pro Controller (uhid) или мышь/клавиатура. На **Windows**
читаются семейство Flydigi V1, XInput-пады и Switch Pro Controller; Sony-сессии
ввода — только Linux. Проверено на железе: Vader 4 Pro в режимах DInput / XInput /
Switch Pro на Linux и Windows 11; Switch Pro по USB и Sony реализованы, но ещё не
проверены вживую. Запись конфига/LED остаётся отключённой на моделях, не
проверенных на железе.

## Загрузка

- **Linux** — `FlyStation-0.3.0-alpha-x86_64.AppImage` (GUI + демон + CLI).
- **Windows** — `FlyStation-windows-x64.zip` (portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, лицензии, примеры
  профилей, README) и `FlyStation-Setup-x64.exe` (инсталлятор Inno Setup: ярлык в
  Пуске, опциональный автозапуск, uninstall; ставит **ViGEmBus** (обязателен) и
  **HidHide** (опционально) только если отсутствуют, с SHA256-проверкой;
  останавливает работающие UI/демон перед обновлением/удалением).

### Запуск в Linux

```bash
chmod +x FlyStation-0.3.0-alpha-x86_64.AppImage
./FlyStation-0.3.0-alpha-x86_64.AppImage
```

Нужна графическая сессия (клиентские библиотеки X11/Wayland берутся из хоста).
Для полной функциональности установите contrib-файлы (udev-правило,
root-помощник, environment.d) — см. README. AppImage не устанавливает системную
интеграцию.

### Запуск в Windows

```powershell
flystation-ui.exe                 # GUI (сам запускает демон)
flystation-cli.exe info           # информация об устройстве
flystation-cli.exe status         # статус демона
flystation-cli.exe stop           # корректная остановка демона
```

Нужны Windows 11 x64, пад Flydigi в режиме DInput / XInput / Switch и драйвер
**ViGEmBus** для виртуального пада Xbox 360 (**HidHide** для скрытия физического
пада в виртуальных режимах — инсталлятор ставит оба). `ViGEmClient.dll` держать
рядом с `flystationd.exe`. Вложенные `profiles\` — примеры: скопируйте их в
`%APPDATA%\flystation\profiles`. XInput-пады HidHide скрыть не может (это не
HID). Подробности: `docs/WINDOWS.md` / `docs/WINDOWS.en.md`.