# FlyStation v0.3.5-alpha

Early alpha — **Linux x86_64 + Windows 11 x64 in one release**. This release
focuses on the GUI: a more readable light theme, complete Russian/English
localization, clearer notifications, and several everyday usability fixes.
The Windows binaries are **unsigned** (SmartScreen may warn). Use at your own
risk.

## What's new since v0.3.2-alpha

- **High-contrast light theme**. Cards are now crisp white on a cooler canvas,
  with darker primary/dim/muted text, stronger borders, and deeper accent,
  danger, warning, success, and info colors. A regression test checks the
  light-theme text and semantic colors against AA contrast targets. The dark
  theme palette is unchanged.
- **Complete RU/EN localization**. Page bodies, asynchronous errors, service
  messages, and the tray menu now follow the selected language. The saved
  language applies to the tray and the first rendered frame, and switching it
  updates the tray menu live.
- **Status-bar notifications**. Notifications now appear one at a time in the
  right side of the bottom status bar, slide in from below, slide out above,
  and cycle through the queue in order. Notifications with **Undo** or
  **Unmute** actions stay available for their full display time.
- **Single-instance GUI**. Launching FlyStation again shows and focuses the
  existing window. If the single-instance guard cannot start, the application
  still opens normally.
- **Sidebar and help polish**. The sidebar can be resized and collapsed, its
  icons were redrawn, draft **Save / Apply / Discard** actions stay visible,
  and contextual help tips were added across the interface. The layout preset
  buttons and gyro reset control were removed.
- **Numpad keys in mappings**. `KEY_KP0`–`KEY_KP9`, numpad dot, plus, minus,
  asterisk, slash, Enter, and NumLock are now available on Linux and Windows.
- **Tests and documentation** were expanded for the light-theme contrast,
  localization, notification queue, sidebar behavior, and single-instance
  launch. The workspace remains covered by **600+ automated tests**.
- **Dependency security fix**. The unused iced system-theme auto-detection
  was disabled, removing the vulnerable `zbus` 4.4 dependency chain, and the
  tray icon's `zbus` was updated to 5.19.2. This addresses
  RUSTSEC-2026-0724.

## Known limitations

- The Vader 4 Pro sleep timer from v0.3.2-alpha remains available. A Vader 2
  sleep-timer setting is still unavailable: the connected Vader 2 did not
  answer the known DInput status request, so FlyStation does not write a
  sleep value to it without a readable status and verified rollback path.
- Config, LED, and sleep-timer writes on Windows remain disabled until they
  are hardware-verified there.

## Downloads

- **Linux** — `FlyStation-0.3.5-alpha-x86_64.AppImage` (GUI + daemon + CLI).
- **Windows** — `FlyStation-windows-x64.zip` (portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, licenses,
  sample profiles, README) and `FlyStation-Setup-x64.exe` (Inno Setup
  installer: Start-menu shortcut, optional autostart, uninstaller; installs
  **ViGEmBus** when absent and **HidHide** when absent, with SHA256-verified
  driver installers; stops the running UI/daemon before upgrade/uninstall).

### Linux run

```bash
chmod +x FlyStation-0.3.5-alpha-x86_64.AppImage
./FlyStation-0.3.5-alpha-x86_64.AppImage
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

# FlyStation v0.3.5-alpha (русский)

Ранняя альфа — **Linux x86_64 + Windows 11 x64 в одном релизе**. Этот релиз
сосредоточен на интерфейсе: более читаемая светлая тема, полная локализация
RU/EN, понятные уведомления и несколько повседневных исправлений удобства.
Бинарники Windows **без подписи** (SmartScreen может предупреждать).
Используйте на свой риск.

## Что нового после v0.3.2-alpha

- **Контрастная светлая тема**. Карточки теперь чисто белые на более холодном
  фоне, основной/вторичный/приглушённый текст темнее, границы заметнее, а
  акцентный, опасный, предупреждающий, успешный и информационный цвета
  глубже. Регрессионный тест проверяет контраст текста и семантических
  цветов светлой темы по целям AA. Палитра тёмной темы сохранена.
- **Полная локализация RU/EN**. Тела страниц, асинхронные ошибки, сервисные
  сообщения и меню трея теперь следуют выбранному языку. Сохранённый язык
  применяется к трею и первому кадру интерфейса, а переключение языка сразу
  обновляет меню трея.
- **Уведомления в строке состояния**. Уведомления теперь показываются по
  одному в правой части нижней строки состояния, выезжают снизу, уходят
  вверх и проходят очередь по порядку. Уведомления с действиями
  **«Отменить»** или **«Снять паузу»** остаются доступны всё время показа.
- **Single-instance GUI**. Повторный запуск FlyStation показывает существующее
  окно и передаёт ему фокус. Если защиту от повторного запуска не удалось
  инициализировать, приложение всё равно открывается обычным образом.
- **Боковая панель и подсказки**. Ширину боковой панели можно менять, панель
  можно сворачивать, её иконки перерисованы, действия черновика
  **Сохранить / Применить / Сбросить** всегда видимы, а по интерфейсу добавлены
  контекстные подсказки. Кнопки пресетов раскладки и элемент сброса
  гироскопа убраны.
- **Клавиши цифрового блока в маппингах**. `KEY_KP0`–`KEY_KP9`, точка,
  плюс, минус, звёздочка, слэш, Enter цифрового блока и NumLock теперь
  доступны в Linux и Windows.
- **Тесты и документация** расширены для контраста светлой темы, локализации,
  очереди уведомлений, поведения боковой панели и single-instance запуска.
  Workspace по-прежнему покрыт **600+ автоматическими тестами**.
- **Исправление уязвимости зависимостей**. Отключено неиспользуемое
  автоопределение системной темы в iced, что убрало уязвимую цепочку
  `zbus` 4.4, а `zbus` значка в трее обновлён до 5.19.2. Это закрывает
  RUSTSEC-2026-0724.

## Известные ограничения

- Таймер сна Vader 4 Pro из v0.3.2-alpha по-прежнему доступен. Настройка
  таймера сна Vader 2 пока недоступна: подключённый Vader 2 не ответил на
  известный DInput-запрос статуса, поэтому FlyStation не записывает ему
  значение сна без читаемого статуса и проверенного пути отката.
- Запись конфига, LED и таймера сна на Windows остаётся отключённой до
  проверки на железе.

## Загрузка

- **Linux** — `FlyStation-0.3.5-alpha-x86_64.AppImage` (GUI + демон + CLI).
- **Windows** — `FlyStation-windows-x64.zip` (portable: `flystationd.exe`,
  `flystation-ui.exe`, `flystation-cli.exe`, `ViGEmClient.dll`, лицензии,
  примеры профилей, README) и `FlyStation-Setup-x64.exe` (инсталлятор Inno
  Setup: ярлык в Пуске, опциональный автозапуск, uninstall; ставит
  **ViGEmBus** и **HidHide**, если соответствующие службы отсутствуют, с
  SHA256-проверкой установщиков драйверов; останавливает работающие UI/демон
  перед обновлением/удалением).

### Запуск в Linux

```bash
chmod +x FlyStation-0.3.5-alpha-x86_64.AppImage
./FlyStation-0.3.5-alpha-x86_64.AppImage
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
