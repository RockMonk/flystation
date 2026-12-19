# FlyStation v0.2.0-alpha — Windows 11 x64

Early alpha. The Windows port (stages W0–W7) is hardware-verified on Windows 11
with a Flydigi Vader 4 Pro (2.4G dongle and USB; DInput, XInput and Switch Pro
modes, including Bluetooth). 496 automated tests; the full Windows CI matrix
(test windows-latest, windows-package, vigem-client) is green; clippy
`-D warnings` and fmt clean on both targets. The binaries are **unsigned** —
Windows SmartScreen may warn. Use at your own risk.

Includes everything from v0.1.1-alpha-windows (with the 2026-12-18 audit fixes:
secure ViGEm teardown, SID-based named pipe, graceful shutdown, installer
hardening — driver downloads SHA256-verified, UI/daemon stopped before upgrade).

## Highlights since v0.1.1-alpha

- **Inner + outer deadzone** (new): one slider with two handles — left = inner
  deadzone, right = outer. Beyond the outer threshold the input reaches full
  travel early; between the thresholds the range is stretched linearly. For
  **sticks and triggers**, with manual numeric entry and an outer ring on the
  stick diagram. Old profiles are unchanged (outer defaults to 1.0 = off).
- **Stick filtering, jitter ↔ smooth** (new): a per-stick slider analogous to
  GameSir Nexus "RC filtering". Smooth — a dt-based low-pass (up to 150 ms time
  constant, independent of the report rate) suppressing stick noise at the cost
  of a small lag on flicks; jitter — a high-boost sharpening fast movements.
  Applied before deadzone/curve. **No artificial dither** — the micro-jitter
  some vendors shipped became an aim-assist exploit (Apex/CDL bans) and was
  removed; we deliberately do not reproduce it.
- **Bundled rumble library** (new): 12 ready patterns with short descriptions
  (`pistol`, `rifle`, `burst`, `shotgun`, `sniper`, `machinegun`, `explosion`,
  `heartbeat`, `engine`, `phone`, `notify`, `sword`). Seeded into your library
  **once per name** — deleted or replaced patterns never come back. On Windows
  the library lives at `%APPDATA%\flystation\rumble-patterns.toml`. Preview with
  "Listen"/"Stop"; the four rumble channels (L/R grips, LT/RT triggers) work as
  before.
- **Honest polling-rate card**: the setting is the daemon's **host-side
  processing rate** (decimation), not the pad's report rate. Flydigi V1 has no
  device-side report-rate command; a Vader 2 streams ~100 Hz (DInput) / ~200 Hz
  (XInput), so higher options cannot speed the pad up. The card now says so and
  warns when the target exceeds the measured stream.
- **Thin embedded scrollbar** in the settings panels: 4 px, reserves its own
  space, never overlaps the controls.
- **Layer guide + layer UI fixes**: new `docs/LAYERS.md` / `LAYERS.en.md` (how
  Shift layers work, UI quick start, FAQ). Fixed: the 10-layer limit is enforced
  at creation; deleting a layer referenced by Shift bindings/zones is refused
  with a list of the referencers.

The device-config/LED write gate is unchanged: writes remain disabled on models
that are not hardware-verified.

## Downloads

- **`FlyStation-Setup-x64.exe`** — Inno Setup installer. Installs to
  `%ProgramFiles%\FlyStation`, Start-menu shortcut, optional autostart,
  uninstaller. Bundles `ViGEmClient.dll`; installs **ViGEmBus** (required) and
  **HidHide** (optional) only when the matching service is absent (driver
  downloads verified against pinned SHA256 hashes). The running UI/daemon are
  stopped gracefully before an upgrade or uninstall.
- **`FlyStation-windows-x64.zip`** — portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, licenses, sample
  profiles, README. Keep `ViGEmClient.dll` next to `flystationd.exe`. Bundled
  `profiles\` are samples — copy them to `%APPDATA%\flystation\profiles`.

## Requirements

- Windows 11 x64.
- Flydigi pad in **DInput mode** (2.4G dongle `04b4:2412` or USB), **XInput mode**
  or **Switch mode** — all three are read by the daemon.
- **ViGEmBus** driver for the virtual Xbox 360 pad; **HidHide** to hide the
  physical pad from games in virtual modes (the installer handles both). XInput
  pads cannot be hidden by HidHide (they are not HID) — in xinput→xinput mode the
  game sees both pads.

## Run

```powershell
flystation-ui.exe                 # GUI (auto-starts the daemon)
flystation-cli.exe info           # device info
flystation-cli.exe status         # daemon status
flystation-cli.exe stop           # graceful daemon shutdown
```

Full details: `docs/WINDOWS.en.md` / `docs/WINDOWS.md`.

---

# FlyStation v0.2.0-alpha — Windows 11 x64 (русский)

Ранняя альфа. Windows-порт (этапы W0–W7) проверен на железе: Windows 11 + Flydigi
Vader 4 Pro (донгл 2.4G и USB; режимы DInput, XInput и Switch Pro, включая
Bluetooth). 496 автотестов; полная Windows CI-матрица (test windows-latest,
windows-package, vigem-client) зелёная; clippy `-D warnings` и fmt чистые на
обоих таргетах. Бинарники **не подписаны** — возможен SmartScreen. Используйте
на свой риск.

Включает всё из v0.1.1-alpha-windows (с фиксами аудита 2026-12-18: безопасный
teardown ViGEm, named pipe по SID, graceful shutdown, ужесточение инсталлятора —
SHA256-проверка драйверов, остановка UI/демона перед обновлением).

## Главное относительно v0.1.1-alpha

- **Внутренняя + наружная мёртвая зона** (новое): один слайдер с двумя ручками —
  левая внутренняя зона, правая наружная. От наружного порога — полный ход
  раньше физического конца; между порогами диапазон растягивается линейно. Для
  **стиков и триггеров**, с ручным вводом и кольцом наружной зоны на схеме стика.
  Старые профили не меняются (наружная по умолчанию 1.0 = выключена).
- **Фильтрация стиков jitter ↔ smooth** (новое): слайдер на каждый стик, аналог
  «RC filtering» из GameSir Nexus. Smooth — dt-based low-pass (до 150 мс, не
  зависит от частоты репортов), гасит шум стика ценой небольшого лага на фликах;
  jitter — high-boost, заостряет резкие движения. Применяется до мёртвой
  зоны/кривой. **Искусственный dither не добавляется** — микроджиттер некоторых
  вендоров стал aim-assist-эксплойтом (баны в Apex/CDL) и был убран; мы
  сознательно его не повторяем.
- **Встроенная библиотека вибрации** (новое): 12 готовых паттернов с короткими
  описаниями (`pistol`, `rifle`, `burst`, `shotgun`, `sniper`, `machinegun`,
  `explosion`, `heartbeat`, `engine`, `phone`, `notify`, `sword`). Добавляются в
  вашу библиотеку **однократно по имени** — удалённые/заменённые не воскрешаются.
  На Windows библиотека лежит в `%APPDATA%\flystation\rumble-patterns.toml`.
  Превью — «Прослушать»/«Стоп»; четыре канала вибрации (L/R рукоятки, LT/RT
  триггеры) работают как раньше.
- **Честная карточка частоты опроса**: настройка — это **частота обработки
  демоном** (хост-децимация), а не частота репортов пада. У Flydigi V1 нет
  device-side команды частоты; Vader 2 шлёт ~100 Гц (DInput) / ~200 Гц (XInput),
  поэтому опции выше не могут ускорить пад. Карточка теперь прямо это говорит и
  предупреждает, когда цель выше измеренного потока.
- **Тонкий встроенный скроллбар** в панелях настроек: 4 px, резервирует своё
  место, никогда не перекрывает настройки.
- **Инструкция по слоям + фиксы UI слоёв**: новые `docs/LAYERS.md` /
  `LAYERS.en.md` (как работают Shift-слои, быстрый старт в UI, FAQ). Исправлено:
  лимит 10 слоёв проверяется при создании; удаление слоя с Shift-ссылками
  отклоняется со списком ссылающихся кнопок/зон.

Гейт записи конфига устройства/LED не изменился: запись остаётся отключённой на
моделях, не проверенных на железе.

## Загрузка

- **`FlyStation-Setup-x64.exe`** — инсталлятор Inno Setup. Ставит в
  `%ProgramFiles%\FlyStation`, ярлык в Пуске, опциональный автозапуск, uninstall.
  Содержит `ViGEmClient.dll`; ставит **ViGEmBus** (обязателен) и **HidHide**
  (опционально) только если соответствующая служба отсутствует (загрузки
  драйверов проверяются по закреплённым SHA256). Работающие UI/демон
  останавливаются gracefully перед обновлением или удалением.
- **`FlyStation-windows-x64.zip`** — portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, лицензии,
  примеры профилей, README. `ViGEmClient.dll` держать рядом с `flystationd.exe`.
  Вложенные `profiles\` — примеры: скопируйте их в
  `%APPDATA%\flystation\profiles`.

## Требования

- Windows 11 x64.
- Пад Flydigi в **режиме DInput** (донгл 2.4G `04b4:2412` или USB), **XInput**
  или **Switch** — все три режима читаются демоном.
- Драйвер **ViGEmBus** для виртуального пада Xbox 360; **HidHide** для скрытия
  физического пада от игр в виртуальных режимах (инсталлятор ставит оба).
  XInput-пады HidHide скрыть не может (это не HID) — в режиме xinput→xinput игра
  видит оба пада.

## Запуск

```powershell
flystation-ui.exe                 # GUI (сам запускает демон)
flystation-cli.exe info           # информация об устройстве
flystation-cli.exe status         # статус демона
flystation-cli.exe stop           # корректная остановка демона
```

Подробности: `docs/WINDOWS.md` / `docs/WINDOWS.en.md`.