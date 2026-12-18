# FlyStation — ближайшие шаги и оценка переноса на Windows

> Статус после v0.1.1-alpha (2026-12-16), аудита Windows-порта 2026-12-18 и
> исправлений этапов A/B/C (см. [FIXES.txt](../FIXES.txt) и AUDIT-2026-12-18.md).
> Английская версия: [NEXT_STEPS.en.md](./NEXT_STEPS.en.md).

## 1. Перенос на Windows (фаза 9) — выполнен (W0–W7b)

Архитектура изначально проектировалась под это: ядро (`flydigi-proto`,
`input-engine`, `vdev`) не зависит от ОС, всё ОС-специфичное живёт за PAL
(`platform`). Windows PAL реализован (hidapi `windows-native`, ViGEmBus,
SendInput, XInput API, HidHide, named-pipe IPC, WM_DEVICECHANGE hotplug);
этапы W0–W7b проверены на железе (Windows 11, Vader 4 Pro, 2026-12-17/18).
Аудит 2026-12-18 закрыт исправлениями этапов A/B/C — журнал в FIXES.txt.
Подробный статус и инструкции: [WINDOWS.md](./WINDOWS.md).

### Что во что отображается (реализовано)

| Механизм Linux | Замена на Windows |
|---|---|
| uinput Xbox 360 пад / uhid Switch Pro | **ViGEmBus** Xbox 360 (W2); DS4/SwitchPro-вывод — честный `Unsupported` |
| evdev инъекция клавиатуры/мыши | **SendInput** (тег `FLYSTATION_INPUT_TAG` в dwExtraInfo) |
| hidraw-чтение vendor-интерфейса Flydigi | hidapi `windows-native` (hid.dll, usage page `0xFFA0`, W1) |
| udev-отвязка + root-помощник (скрытие пада) | драйвер **HidHide** (W4, persistent blacklist + whitelist) |
| udev-монитор hotplug | **WM_DEVICECHANGE** (W5) + polling-fallback |
| Unix-socket NDJSON IPC | **Named pipe** (имя из SID пользователя, DACL + проверка SID сервера) |
| systemd user service / AppImage | автозапуск демона из UI + инсталлятор Inno Setup / portable ZIP (W6) |

### Предварительные требования на тестовом ПК
- Драйвер **ViGEmBus** (виртуальный геймпад). Подписанный драйвер; ставится один раз.
- Драйвер **HidHide** (скрытие физического Flydigi от игр в виртуальных режимах).
- Пад Flydigi в **режиме DInput** (донгл 2.4G `04b4:2412`) — путь V1-протокола,
  проверенный на железе в Linux. Режим XInput на Windows и так работает нативно.

### Этапы (W0–W7b выполнены и проверены на железе)
1. **W0 — сборка и smoke-тест GUI — ПРОВЕРЕНО**: workspace собирается под
   `x86_64-pc-windows-msvc`; headless GUI smoke `--smoke` (мок `FLYSTATION_UI_MOCK=1`);
   CI гоняет тесты/clippy/smoke на windows-latest. Скрипт: `packaging/windows/smoke-test.ps1`.
2. **W1 — чтение пада — ПРОВЕРЕНО на Windows 11 (2026-12-17)**: Windows-сессия демона читает
   vendor-интерфейс Flydigi через hidapi (`windows-native`, чистый Rust); разбор `flydigi-proto`
   переиспользован; живой тестер/монитор работают через named-pipe IPC.
3. **W2 — виртуальный вывод — ПРОВЕРЕНО на Windows 11 (2026-12-17)**: пад Xbox 360 через
   ViGEmBus (ViGEmClient.dll, runtime-загрузка) + клавиатура/мышь SendInput за трейтами PAL;
   ремаппинг end-to-end. Подробно: [WINDOWS.md](./WINDOWS.md).
4. **W3 — вибрация и FF — ПРОВЕРЕНО на Windows 11 (2026-12-17, Vader 4 Pro)**: базовый путь
   (ViGEm-нотификации → микшер → V1 0x0F с освежением 50 мс) подтверждён на железе; 4 канала
   раздельны, игровой FF доходит и авто-останавливается, превью паттерна/UI работают.
5. **W4 — скрытие физического пада — ПРОВЕРЕНО на Windows 11 (2026-12-17, HidHide 1.5.230)**:
   интеграция HidHide (persistent blacklist + whitelist демона/CLI, родной vs виртуальные режимы);
   скрытие/возврат подтверждены объективно (ACCESS_DENIED vs OPEN OK).
6. **W5 — hotplug + IPC — ПРОВЕРЕНО на Windows 11 (2026-12-17)**: named-pipe IPC и автозапуск
   демона из UI сделаны (в W1); WM_DEVICECHANGE hotplug реализован и проверен вживую
   (переподключение ~120 мс, polling-fallback).
7. **W6 — упаковка — ГОТОВО (2026-12-17)**: инсталлятор Inno Setup + portable ZIP
   (packaging/windows/package.ps1, build-installer.ps1, flystation.iss); драйверы
   ViGEmBus/HidHide ставятся при отсутствии службы; CI job windows-package публикует
   артефакты. Тихая установка/удаление проверены локально.
8. **W7 — XInput и Switch Pro сессии на Windows — ГОТОВО, проверено на железе**
   (одобрено владельцем 2026-12-17, проверено 2026-12-17/18): W7a XInput
   (platform::windows::xinput + xusb_to_state + probe-идентификация виртуального пада);
   W7b Switch Pro (hidapi-сессия: инициализация/калибровка, HidHide для 057e:2009,
   hotplug; проверено по Bluetooth). Ограничение: XInput-пад нельзя скрыть HidHide
   (не HID) — двойной ввод в xinput→xinput.

Риски/ограничения: ViGEmBus/HidHide — сторонние драйверы (трение при установке,
подпись драйверов; ViGEm архивирован/EOL, но работает на Windows 11); вывод
виртуального Switch Pro на Windows требует иного подхода, чем uhid (ViGEmBus DS4
или кастомный HID) — чтение Switch Pro уже сделано (W7b); запись конфигурации
Flydigi на Windows отключена до проверки на железе (модель безопасности та же,
что для непроверенных моделей на Linux).

## 2. Полировка Linux (остатки аудита/PLAN)

- Streamlined-режим LED на Vader 2; CLI `led steady/streamlined` для V1.
- Калибровка gyro для Vader 2.
- Редактирование лимитов моторов V1 в UI/CLI (сейчас правится сырым config-блобом).
- **Привязки вибрации на аналоговых триггерах Vader 2**: цифровые биты `RT`/`LT`
  парсятся только у Vader 4 Pro; на Vader 2 аналоговый триггер не даёт фронт. Добавить
  аналоговый порог/зону, чтобы привязки вибрации на триггерах работали на V2.
- Живая проверка полного UI-цикла паттернов вибрации и превью на Vader 4 Pro / Vader 2
  (бэкенд уже проверен).
- Apex 4 / Vader 3 Pro / Sony: поднять с experimental после подтверждения тестером.

## 3. Паттерны вибрации — продолжение

- Экспорт/импорт со встроенными паттернами (переносимость между машинами без общей
  библиотеки).
- Опционально: захват паттерна из живого игрового FF (текущий дизайн — ручной
  конструктор шагов по решению владельца).

## 4. Дистрибуция и качество

- AppImage — текущий формат (воспроизводимый `packaging/build-appimage.sh`).
- Windows: инсталлятор Inno Setup + portable ZIP готовы (W6, `packaging/windows/`).
- Позже: PKGBUILD/AUR, Flatpak.
- Сохранять модель безопасности: без записи config-блобов на непроверенных моделях;
  каждое изменение — тесты + clippy `-D warnings` + fmt + FIXES.txt + коммит.

## Предлагаемый порядок

1. Завершить текущий ре-релиз (v0.1.1-alpha) — выполнено.
2. Windows W0–W7b — выполнено и проверено на железе (2026-12-17/18).
3. Аудит Windows-порта 2026-12-18 — исправления этапов A/B/C внесены (FIXES.txt).
   За владельцем: живой чеклист регресса на Win11 (стресс смены профиля
   xinput↔native под игровым FF, скрытие/возврат с двумя падами, остановка
   демона из UI/CLI, повторный `packaging/windows/smoke-test.ps1`) и пересборка
   Windows-релизных ассетов; на Linux — живой регресс Vader 4 Pro после
   рефакторинга session-цикла.
4. Параллельно закрыть мелкие пункты полировки Linux (вибро на триггерах V2, LED,
   калибровка gyro) и живо проверить UI паттернов вибрации.
5. Далее по Windows: Raw Input (физическая мышь, mouse→stick), подпись кода,
   Sony-сессии.
