# FlyStation на Windows — статус порта и инструкции

> Этапы W0–W2 реализованы и проверены на Windows 11 (2026-12-17); W3 (вибрация/FF), W4 (HidHide), W5 (WM_DEVICECHANGE hotplug) проверены на железе; W6 (инсталлятор) собран и проверен локально; W7a (XInput) и W7b (Switch Pro по Bluetooth) проверены на железе. 2027-01-01: config/LED/sleep для Flydigi V1 включены и проверены на Vader 4 Pro, включая read-back, визуальный цвет LED, сохранение после power-cycle и реальное засыпание/пробуждение; Sony-сессии реализованы через hidapi, но без живого Sony-пада пока не проверены.
> Английская версия: [WINDOWS.en.md](./WINDOWS.en.md). Общий план: [NEXT_STEPS.md](./NEXT_STEPS.md).

## Что реализовано (W0–W2)

| Этап | Содержание | Статус |
|---|---|---|
| W0 | Workspace собирается под Windows (`x86_64-pc-windows-msvc`), GUI smoke-режим `--smoke` (мок, без окна), CI гоняет тесты+clippy+smoke на windows-latest | код готов, CI проверяет |
| W1 | Демон читает Flydigi V1 (vendor-интерфейс, usage page `0xFFA0`) через hidapi (чистый Rust-бэкенд `windows-native`), разбор `flydigi-proto`, живой тестер/монитор через IPC | проверено на Windows 11 (2026-12-17) |
| W2 | Виртуальный пад Xbox 360 через **ViGEmBus**, клавиатура/мышь через **SendInput** за PAL-трейтами; ремаппинг, слои, комбо, gyro→mouse | проверено на Windows 11 (2026-12-17) |

Дополнительно сделано в этом цикле:
- **IPC по named pipe** (`\\.\pipe\flystation-<SID пользователя>`): NDJSON, один запрос — один ответ,
  таймауты и лимиты как на Linux. Безопасность зеркалит Linux-модель: DACL pipe только для
  текущего пользователя + fail-closed проверка SID токена клиентского процесса (аналог SO_PEERCRED);
  клиент дополнительно проверяет SID сервера (защита от squatting на имени pipe).
- **SingleInstance** на Windows через `LockFileEx` (лок освобождается ОС при гибели процесса —
  краш демона не оставляет вечный lock-файл).
- **UI сам запускает демон** на Windows (detached: `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW`).
- **Вибрация**: IPC-тест, паттерны (ComboPlayer), игровой FF через ViGEm-нотификации → микшер →
  V1-команда `0x0F` с освежением каждые 50 мс (авто-стоп моторов Vader 2). Это покрывает и большую часть W3.
- Общие хелперы сессии вынесены в `session_common.rs` — Linux и Windows используют один код
  (поведение Linux не изменилось, 453 теста).

## Требования на тестовом ПК (Windows 11 x64)

1. **Rust toolchain** (stable, MSVC) — для сборки из исходников.
2. **Драйвер ViGEmBus** — `ViGEmBus_1.22.0_x64_x86_arm64.exe` из
   [официального релиза](https://github.com/nefarius/ViGEmBus/releases/tag/v1.22.0) (подписанный).
   ⚠️ Проект ViGEm архивирован/EOL (сентябрь 2023), но драйвер работает на Windows 11;
   альтернативы оценим на этапах W3+.
3. **ViGEmClient.dll** — инсталлятор ViGEmBus её НЕ ставит. Варианты:
   - скрипт `packaging/windows/build-vigemclient.ps1` (нужны git + CMake + VS Build Tools);
   - или CI-артефакт `ViGEmClient-x64` из GitHub Actions (job `vigem-client`, сборка из
     официального MIT-исходника, пин коммита `b66d02d` архивного master).
   DLL положить **рядом с `flystationd.exe`** (или в PATH). Лицензия MIT — файл лицензии прилагается.
4. **Пад Flydigi в режиме DInput** (донгл 2.4G `04b4:2412` или USB) — путь V1-протокола,
   проверенный на железе в Linux. Режим XInput тоже поддерживается демоном (W7a, через
   XInput API); режим Switch Pro — W7b (проверено на железе 2026-12-18, Bluetooth).
5. **Драйвер HidHide** (W4, опционально) — подписанный инсталлятор из
   [официального релиза](https://github.com/nefarius/HidHide/releases) (Nefarius Software Solutions).
   Нужен для скрытия физического пада от игр в виртуальных режимах. Без него демон работает,
   но предупреждает о возможном двойном вводе.

## Сборка и запуск

```powershell
cargo build --workspace --release
# ViGEmClient.dll → target\release\ (см. выше)
target\release\flystationd.exe        # демон (консоль; лог в %LOCALAPPDATA%\flystation\logs)
target\release\flystation-ui.exe      # GUI без консольного окна; сам запустит демон, если тот не отвечает
target\release\flystation-cli.exe buttons   # живой тестер кнопок (W1, демон остановлен)
```

UI собран как GUI-подсистема Windows (`windows_subsystem = "windows"`): при запуске из
ярлыка/Explorer/автозапуска консольное окно не появляется. Демон, запущенный из UI, тоже
без окна (`CREATE_NO_WINDOW`); вручную из терминала демон остаётся консольным (Ctrl+C,
лог в stderr). Smoke-скрипт проверяет PE-подсистему бинарников (UI=2 GUI, CLI=3 console).

Монитор ввода в UI (вкладки «Обзор»/тестер) работает через IPC при запущенном демоне;
`flystation-cli.exe dump --decoded` — сырой разбор репортов, `buttons` — интерактивная
проверка кнопок (прямой hidapi-доступ, поэтому демон должен быть остановлен).

### Остановка демона (graceful shutdown)

Демон, запущенный из UI, не имеет консоли — Ctrl+C ему недоступен. Штатная остановка:
кнопка «Остановить демон» в настройках UI или `flystation-cli.exe stop`. Оба шлют IPC-запрос
`Shutdown` (доступен только тому же пользователю — гейт pipe/DACL): демон завершает сессию,
восстанавливает видимость HidHide, убирает виртуальные пады и гасит моторы. После force-kill
(Task Manager) Drop не выполняется — остатки HidHide очищаются при следующем запуске демона.

Полный smoke-скрипт (сборка + тесты + GUI smoke + чеклист):
```powershell
powershell -ExecutionPolicy Bypass -File packaging\windows\smoke-test.ps1
```

### Инсталлятор и portable-пакет (W6)

```powershell
# portable ZIP (бинарники + ViGEmClient.dll + профили + README):
powershell -ExecutionPolicy Bypass -File packaging\windows\package.ps1
# инсталлятор Inno Setup (ZIP + Setup.exe; драйверы ViGEmBus/HidHide скачиваются):
powershell -ExecutionPolicy Bypass -File packaging\windows\build-installer.ps1
```
Результат в `target\package\`: `FlyStation-windows-x64.zip` и `FlyStation-Setup-x64.exe`.
Инсталлятор ставит в `%ProgramFiles%\FlyStation`, ярлык в Пуске, опционально автозапуск;
ViGEmBus/HidHide ставятся только если соответствующая служба отсутствует. Драйверы
скачиваются с официальных релизов и проверяются по SHA256 (пин хешей в
build-installer.ps1); версия инсталлятора берётся из workspace Cargo.toml. CI job
`windows-package` публикует оба артефакта. Бинарники не подписаны (alpha) — возможно
предупреждение SmartScreen.

Перед обновлением и при удалении инсталлятор сначала останавливает FlyStation:
гасит UI (он иначе перезапустит демон), затем штатно останавливает демон через
`flystation-cli.exe stop` (IPC Shutdown) — демон восстанавливает видимость HidHide
и убирает виртуальные пады до удаления файлов. Force-kill — только fallback.
⚠️ Если демон был убит принудительно раньше (краш/Task Manager), остатки HidHide
останутся до следующего запуска демона; после uninstall их убирает удаление самого
драйвера HidHide (или переустановка FlyStation и штатная остановка). Пользовательские
профили/паттерны в `%APPDATA%\flystation` при удалении сохраняются.

`profiles\` в пакете — **образцы**: демон читает профили из `%APPDATA%\flystation\profiles`
(в пакете лежит README.txt с подсказкой). Скопируйте нужные туда — демон подхватит их сразу.
Профили/библиотека паттернов живут в тех же путях, что и на Linux (`dirs`: конфигурационная
директория пользователя); формат TOML идентичен — профили переносимы между ОС.

## Чеклист живой проверки (за владельцем)

- [x] W0: `smoke-test.ps1` проходит (сборка, тесты, GUI smoke).
- [x] W1: монитор ввода в UI (при запущенном демоне) или `flystation-cli.exe buttons`
      (демон остановлен) показывает кнопки/стики/триггеры/gyro подключённого пада;
      `info` отдаёт модель/прошивку/батарею (ответ 0xEC).
- [x] W2: профиль с `output_device = "xinput"` — в `joy.cpl`/игре виден виртуальный Xbox 360 пад
      и реагирует; Key-действия печатают, MouseButton кликают, gyro→mouse двигает курсор.
- [x] Вибро: «Отклик вибрации» в UI и паттерн из библиотеки трясут пад; игровой FF доходит до пада.
- [x] Горячая замена профиля и слоты работают; переподключение пада восстанавливает сессию.
- [x] W4: с установленным HidHide в режиме `xinput` физический пад исчезает из `joy.cpl`/игр
      (виден только виртуальный Xbox-пад), в `native` — снова виден; после остановки демона
      физический пад автоматически возвращается.

### Результаты живой проверки (2026-12-17, Windows 11 x64, Vader 4 Pro донгл)

- W0: smoke-test.ps1 — сборка, 403 теста, clippy `-D warnings`, fmt, GUI smoke — зелёные.
- W1: discovery по usage page `0xFFA0`; `info` → Vader 4 Pro, fw 6933, батарея 4, донгл;
  `dump --decoded` / `buttons` стримят ввод.
- W2: виртуальный Xbox 360 пад (ViGEmBus) виден в `joy.cpl` и XInput (index 0 CONNECTED);
  сквозной ремап A/B/X/Y, триггеры до 255, оба стика — подтверждены опросом XInput;
  M1→LeftShift, M3→ЛКМ, M4→ПКМ; gyro→mouse двигает курсор (активация M1).
- Вибрация: IPC `rumble 200 200 --secs 2` — владелец подтвердил отчётливую вибрацию обоих моторов.
- Горячая замена профиля (`apply` без перезапуска демона) работает.
- W3: все 4 канала вибрации раздельны (L/R рукоятки, LT/RT триггеры); игровой FF через
  `XInputSetState` доходит до пада и авто-останавливается; превью паттерна (IPC/UI) работает.
  Исправлен краш UI при создании окна (present mode Mailbox → AutoVsync).
- W4: интеграция HidHide проверена на железе (HidHide 1.5.230). В `xinput` не-whitelisted процесс
  получает ACCESS_DENIED при открытии физического HID-устройства (пад скрыт), демон читает его
  (whitelist); в `native` — OPEN OK (виден); горячая замена профиля переключает скрытие.
  Используется persistent blacklist (session-blacklist IOCTL есть только в master, не в 1.5.230),
  с сохранением/восстановлением blacklist/active/inverse и очисткой остатков после краша.
  412 тестов, clippy/fmt чисто.
- Остатки W2: GUIDE-бит подтверждён вживую (HOME → wButtons=0x0400, XInputGetStateEx);
  слоты профилей работают (BACK+START → slot-a, BACK+RB → slot-b); переподключение пада
  после пробуждения восстанавливает сессию без перезапуска демона.
- W5: WM_DEVICECHANGE hotplug проверен вживую — вынимание/вставка пада даёт события по всем
  4 HID-интерфейсам, сессия перезапускается за ~120 мс (вместо polling 1 с), отключение
  завершает сессию сразу. 413 тестов, clippy/fmt чисто.
- W6: инсталлятор Inno Setup + portable ZIP собраны и проверены локально (тихая установка
  /VERYSILENT → файлы в %ProgramFiles%\FlyStation, uninstall чисто); CI job windows-package
  публикует артефакты. Драйверы ViGEmBus/HidHide ставятся только при отсутствии службы.
- UI без консольного окна: `windows_subsystem = "windows"` для flystation-ui; проверено
  вживую (запуск как из Explorer → 0 новых conhost, демон не задет). PE-проверка в smoke.
- W7a: XInput-сессия проверена вживую (Vader 4 Pro, XInput-режим через донгл): слот 0
  читается на ~413–425 Гц (p50=7 мкс), A/B/X/Y/GUIDE/LT-цифровой/стики/триггеры проходят
  end-to-end, виртуальный пад зеркалит ввод (A: 0x1000 в обоих слотах), IPC-вибрация и
  игровой FF через виртуальный пад подтверждены владельцем (два срабатывания).
  Переключение режимов XInput↔DInput: 3 перехода за ~620 мс каждый, приоритет V1→XInput.
  Найден и исправлен баг: get_user_index ViGEm ≠ слот XInput → циклический перезапуск
  сессии; заменено на probe-отчёт.
- W7b: Switch Pro проверен вживую (Vader 4 Pro в Switch-режиме по Bluetooth): сессия
  481 Гц, инициализация/калибровка прошли, все кнопки + D-pad + стики (полный масштаб) +
  триггеры (255) + gyro (195°/с, IMU), виртуальный пад зеркалит ввод (все биты 0x0001–0x8000,
  |LX|=32735), HidHide объективно скрыл пад (не-whitelisted open → ACCESS_DENIED),
  IPC-вибрация и игровой FF подтверждены владельцем (два срабатывания). 426 тестов.
- Исправлено по итогам: порядок `target_add`/`register_notification` в ViGEm (INVALID_TARGET),
  DLL без экспортов (`VIGEM_DYNAMIC`/`VIGEM_EXPORTS` + dumpbin-guard), путь логов на Windows
  (`%LOCALAPPDATA%` вместо CWD), опечатка `xbox360`→`xinput` в docs/smoke.

## W7a — XInput-сессия (проверено на железе 2026-12-17)

В XInput-режиме пад — XUSB-устройство (`045e:028e`), НЕ HID: hidapi его не видит.
Демон читает его через XInput API (`platform::windows::xinput`):

- `xinput1_4.dll` грузится runtime (fallback `xinput1_3.dll`/`xinput9_1_0.dll`);
  предпочитается `XInputGetStateEx` (ordinal 100) — только он отдаёт GUIDE-бит.
- Скан слотов 0–3 (`XInputGetCapabilities`, subtype GAMEPAD). Собственный виртуальный
  ViGEm-пад определяется **probe-отчётом** (характерные значения стиков без кнопок,
  сразу после создания пада): какой слот его отражает — тот и виртуальный.
  ⚠️ `vigem_target_x360_get_user_index` для этого НЕ пригоден: он возвращает внутренний
  индекс шины (0 для первого таргета), а не слот XInput — при физическом паде в слоте 0
  виртуальный занимает слот 1, но get_user_index говорит 0 (проверено вживую).
  Если probe совпал со слотом ввода (гонка переподключения) — сессия перезапускается.
- Конверсия `XINPUT_GAMEPAD → DeviceState` — чистый `platform::xusb::xusb_to_state`
  (инверсия осей Y, D-pad→hat+цифровые биты, цифровые LT/RT при ≥128 как на Linux).
- Вывод — тот же движок/профили: ViGEm/SendInput; вибрация через `XInputSetState`
  (2 мотора, триггерные каналы сворачиваются в основные), игровой FF с виртуального пада.
- Отключение определяется по `ERROR_DEVICE_NOT_CONNECTED` (1167) / `ERROR_BAD_ARGUMENTS`
  (160 для несуществующего слота) — сессия завершается сразу, без 3-с таймаута.
- ⚠️ Stall-детекта «зависшего, но подключённого» устройства нет: в XInput packet number
  не меняется, пока контроллер idle, — отличить зависание от простоя нельзя. Сессия
  завершается только по `ERROR_DEVICE_NOT_CONNECTED` (у HID-сессий есть stall-таймаут).
- ⚠️ `find_slot(None)` берёт первый подключённый GAMEPAD-слот: если физического Flydigi
  нет, а в системе есть чужой виртуальный пад (Steam Input/DS4Windows), сессия может
  открыться на нём. Собственный виртуальный пад демона исключается (между сессиями его
  нет), чужие — нет.
- Приоритет сессий: Flydigi V1 (DInput) → XInput. Нет device-info/конфига (XInput их не
  несёт), нет HidHide (XInput не HID), нет host-polling децимации.

⚠️ **Ограничение**: HidHide скрывает только HID-устройства. XInput-пад скрыть нельзя —
в режиме xinput→xinput игра видит И физический, И виртуальный пад (двойной ввод).
Режимы native и вывод на клавиши/мышь этим не затронуты.

## W7b — Switch Pro сессия (проверено на железе 2026-12-18)

В Switch-режиме пад эмулирует Nintendo Switch Pro Controller (`057e:2009`, HID).
Демон читает его через hidapi (приоритет сессий: Flydigi V1 → Switch Pro → XInput,
как на Linux):

- Инициализация зеркалит Linux-последовательность: USB handshake/baud/no-timeout
  (пропускается на Bluetooth — нет ответа `0x81`), включение вибрации и IMU,
  player LED, калибровка стиков из SPI (пользовательская поверх заводской),
  режим репортов `0x30` (стандартный полный с IMU).
- Ввод — `switch::parse_input_calibrated` (стики с калибровкой, gyro/accel из IMU):
  gyro→мышь работает через движок.
- Вибрация — HD-rumble репорт `0x10` с счётчиком пакетов, освежение каждые 50 мс
  (моторы авто-останавливаются, паритет с Linux); игровой FF с виртуального пада.
- HidHide скрывает `HID\VID_057E&PID_2009` в виртуальных режимах (HidHideManager
  генерализован под семейства Flydigi/Switch; очистка остатков после краша покрывает оба).
- Hotplug WM_DEVICECHANGE расширен на `057e:2009` — мгновенное отключение.
- Конфиг/LED-операции Flydigi отклоняются: у Switch Pro нет Flydigi-конфига. Для Flydigi V1 операции включены (см. ограничения ниже).

## Известные ограничения W1–W4

- **HidHide интегрирован и проверен (W4)**: скрытие физического пада в виртуальных режимах
  работает с установленным HidHide (см. требования). Без драйвера демон предупреждает и
  продолжает работать — игры могут видеть И физический DInput-пад, И виртуальный Xbox-пад
  (двойной ввод). Используется persistent blacklist с восстановлением при native/штатном выходе.
  ⚠️ При force-kill демона (TerminateProcess) Drop не выполняется — пад остаётся скрытым до
  следующего запуска демона, который очищает остатки Flydigi из blacklist. Штатная остановка
  (кнопка UI / `flystation-cli.exe stop`, IPC `Shutdown`) выполняет Drop и возвращает пад сразу.
- **Config/LED/sleep для Flydigi V1 на Windows включены** с той же safety-моделью, что на Linux
  (бэкап, журнал намерения, read-back, откат при несовпадении). Проверено на Vader 4 Pro
  2027-01-01: чтение LED-блоба 500 Б и основного конфига 840 Б, запись LED steady `#00FF00`
  с яркостью 80 и read-back, чтение таймера сна и запись 5 → 6 → 5 минут с read-back.
  Владелец визуально подтвердил ровную зелёную подсветку и сохранение цвета после
  выключения/включения пада. Реальный сон тоже проверен: при таймере 1 минута пад
  отключился после бездействия, после пробуждения переподключился, значение 1 минута
  сохранилось, затем таймер возвращён на 5 минут.
- **Физическая мышь не читается** (Raw Input не портирован): mouse→stick пропущен.
- **SendInput и UIPI**: инъекция клавиатуры/мыши в окна elevated-процессов (запущенных
  от администратора) молча блокируется Windows, если FlyStation не запущен с теми же
  правами. Все инъекции тегируются `FLYSTATION_INPUT_TAG` (`0x464C5953`, «FLYS») в
  dwExtraInfo — для будущей фильтрации своего ввода через Raw Input.
- **XInput: нет stall-детекта** («завис, но подключён» неотличим от idle — packet number
  не меняется в простое); `find_slot` может выбрать чужой виртуальный пад
  (Steam Input/DS4Windows). Подробно в разделе W7a.
- **Сессии Sony на Windows реализованы, но не проверены на железе.** DualShock 4,
  DualSense и DualSense Edge читаются через hidapi (USB/Bluetooth, CRC32 для Bluetooth),
  перечисляются в списке устройств, скрываются через HidHide в виртуальных режимах и
  получают classic-rumble output report. У владельца нет Sony-контроллера, поэтому статус
  остаётся experimental до живой проверки. XInput (W7a) и Switch Pro (W7b) проверены на железе.
  На Windows читаются Flydigi V1 (Vader 4 Pro, Vader 2/2 Pro и совместимые через
  донгл/USB), XInput-пады, Switch Pro (в т.ч. по Bluetooth) и Sony.
- **Кнопки M1–M4/C/Z/CAPTURE** не представимы в Xbox 360-репорте — маппьте их на клавиши/мышь.
  GUIDE передаётся расширенным битом ViGEm (0x0400) — проверено на железе (2026-12-17):
  HOME-кнопка даёт wButtons=0x0400 в XInputGetStateEx.
- **Hotplug — WM_DEVICECHANGE (W5)**: мгновенные события подключения/отключения пада
  (message-only окно + RegisterDeviceNotification на HID-интерфейсы); polling остаётся fallback.
- Виртуальные пады других стандартов (XboxOne/DS4/SwitchPro) — честная ошибка `Unsupported`.

## Архитектура (что во что отображается)

| Linux | Windows |
|---|---|
| hidraw-чтение vendor-интерфейса | hidapi `windows-native` (hid.dll, чистый Rust) |
| hidraw-чтение Switch Pro + инициализация | hidapi + та же последовательность (W7b) |
| evdev-чтение Sony (hid-playstation) | hidapi + разбор HID-репортов DS4/DualSense (experimental) |
| evdev-чтение XInput-пада (xpad) | XInput API (xinput1_4.dll, W7a) |
| uinput Xbox 360 пад | ViGEmBus через ViGEmClient.dll (runtime LoadLibrary, libloading) |
| evdev клавиатура/мышь | SendInput (таблица evdev→VK: `platform::win_keymap`) |
| udev-отвязка (скрытие пада) | HidHide (W4), нужен установленный драйвер |
| udev hotplug | WM_DEVICECHANGE (W5) + polling-fallback |
| Unix-socket IPC | named pipe (`flystation_ipc::pipe`) |
| systemd user service | автозапуск демоном из UI; инсталлятор Inno Setup (W6) |

Конверсия `DeviceState → XUSB_REPORT` — чистый модуль `platform::xusb` (тестируется на любой ОС):
оси Y инвертированы (evdev вниз → XInput вверх), D-pad из hat+цифровых битов, триггеры аналоговые
с цифровым fallback. ViGEmClient не thread-safe — все вызовы сериализованы мьютексом клиента;
FF-нотификации приходят в `Arc<Mutex<Option<RumbleCommand>>>` и забираются `poll_ff`.

## Дальше (после W7)

W7a/W7b проверены на железе; config/LED/sleep для Flydigi V1 включены и проверены
read-back. Далее — Raw Input (физическая мышь, mouse→stick) и живая проверка Sony-сессий,
когда появится Sony-контроллер. Предупреждение SmartScreen для unsigned-бинарников
принято как рабочее состояние. См. [NEXT_STEPS.md](./NEXT_STEPS.md).
