# FlyStation v0.1.1-alpha

Early alpha. Linux x86_64 AppImage bundles the GUI, daemon and CLI. 439 automated
tests; clippy/fmt clean. Hardware-verified paths are listed in the README; other
device paths are experimental. Device-config writes follow a backup → write →
read-back → rollback safety model. Use at your own risk.

## Highlights since v0.1.0-alpha

- **Rumble patterns** (new): a step constructor (strength / duration / pause),
  looping, and binding a pattern **on top of any button mapping** (e.g. trigger →
  left-click + weapon recoil). Global library shared across profiles,
  `while_held` / `toggle` modes, live preview ("Listen" / "Stop"), and a browseable
  library panel with per-pattern step previews. Example: `profiles/fps.toml`.
- **Vader 2 / 2 Pro rumble fix**: V1 motors auto-stop, so the daemon now refreshes
  the `0x0F` rumble command every 50 ms while active — strength and duration are
  adjustable and sustained (hardware-verified).
- **Rumble library assignment fix**: applying a profile that references a library
  pattern no longer fails with "pattern not found" — library references are
  resolved before validation in the daemon, CLI and UI.
- **English documentation**: every document now has an English version (`.en.md`
  alongside the Russian originals); code comments translated to English.
- **Reproducible AppImage build**: `packaging/build-appimage.sh`.
- CI loopback fixes, config writability / restore validation hardening.

## Download

`FlyStation-0.1.1-alpha-x86_64.AppImage` (asset below).

```bash
chmod +x FlyStation-0.1.1-alpha-x86_64.AppImage
./FlyStation-0.1.1-alpha-x86_64.AppImage
```

Needs a desktop session (X11/Wayland client libraries come from the host). For
full functionality install the contrib files once (udev rule, root helper,
environment.d) — see the README. The AppImage does not install system integration.

---

# FlyStation v0.1.1-alpha (русский)

Ранняя альфа. AppImage для Linux x86_64 содержит GUI, демон и CLI. 439 автотестов;
clippy/fmt чистые. Проверенные на железе пути перечислены в README; остальные
пути устройств — experimental. Запись конфигурации устройства идёт по модели
безопасности backup → write → read-back → rollback. Используйте на свой риск.

## Главное относительно v0.1.0-alpha

- **Паттерны вибрации** (новое): конструктор шагов (сила / длительность / пауза),
  зацикливание и привязка паттерна **поверх любого маппинга кнопки** (например,
  триггер → ЛКМ + отдача оружия). Общая библиотека для всех профилей, режимы
  «пока зажато» / toggle, живое превью («Прослушать» / «Стоп»), панель просмотра
  библиотеки с превью шагов каждого паттерна. Пример: `profiles/fps.toml`.
- **Фикс вибрации Vader 2 / 2 Pro**: моторы V1 авто-останавливаются, поэтому демон
  освежает команду `0x0F` каждые 50 мс пока вибрация активна — сила и длительность
  регулируются и держатся (проверено на железе).
- **Фикс назначения библиотечного паттерна**: применение профиля со ссылкой на
  библиотечный паттерн больше не падает с «паттерн не найден» — ссылки на
  библиотеку разрешаются до валидации в демоне, CLI и UI.
- **Документация на английском**: у каждого документа есть английская версия
  (`.en.md` рядом с русским оригиналом); комментарии кода переведены на английский.
- **Воспроизводимая сборка AppImage**: `packaging/build-appimage.sh`.
- Фиксы CI loopback, ужесточение проверки записи/восстановления конфигурации.

## Загрузка

`FlyStation-0.1.1-alpha-x86_64.AppImage` (ассет ниже).

```bash
chmod +x FlyStation-0.1.1-alpha-x86_64.AppImage
./FlyStation-0.1.1-alpha-x86_64.AppImage
```

Нужна графическая сессия (клиентские библиотеки X11/Wayland берутся из хоста).
Для полной функциональности установите contrib-файлы (udev-правило, root-помощник,
environment.d) — см. README. AppImage не устанавливает системную интеграцию.
