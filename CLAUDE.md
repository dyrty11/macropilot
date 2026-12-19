# Контекст проекта: MacroPilot

Макросы для Windows (Rust, MIT), владелец dyrty11. Язык общения: русский, коротко. Делать и выпускать, небольшими этапами.

## Устройство
- `src/lib.rs`: `keys` (имена клавиш), `model` (JSON-макрос), `runner` (выполнение через трейт `Input`, остановка `Stop`), `editor` (строки для окна), `store` (макросы в `%APPDATA%\MacroPilot\macros`), `record` (события → шаги). Эти модули работают без Windows и покрыты тестами.
- Только Windows: `input_win` (SendInput скан-кодами, опрос F8 через GetAsyncKeyState, запись опросом, `Hotkey`, заголовок активного окна), `session` (потоки запуска и записи).
- `src/main.rs`: консоль (`run`, `afk`, `keys`, `example`). `src/bin/macropilot-gui`: окно на egui/eframe 0.38 (glow).
- Аварийная остановка обязательна: любой новый запуск макроса идёт с `Stop` и опросом стоп-клавиши; зажатые клавиши отпускает `Guard` в `runner`.
- Горячие клавиши: `Hotkeys` в `input_win` опрашивает набор клавиш (старт F9 + `hotkey` каждого сохранённого макроса); `Macro::validate` не даёт задать клавишу запуска, которую макрос сам нажимает.
- Если макрос привязан к окну, `Input::active()` ставит его на паузу.

## Проверка без Windows (песочница Claude)
- Логика: `cargo test --lib --no-default-features`.
- Типы Windows-части и окна: `cargo check --features typecheck` (запускать программу так нельзя).
- Настоящую сборку и тесты на Windows делает GitHub Actions (`build`, артефакт `macropilot-windows`); релиз по кнопке (`release`, ввод версии).
- Оформление окна можно смотреть на снимке: Xvfb + mesa есть в песочнице. Нужна заглушка Windows-функций (небольшой C-файл с GetAsyncKeyState, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowTextW, MapVirtualKeyW, SendInput, SetConsoleCtrlHandler), сборка `RUSTFLAGS="-C link-arg=stub.o" CARGO_TARGET_DIR=/другая/папка cargo build --features typecheck --bin macropilot-gui`, запуск `DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1`, снимок `import -window root`. Вкладку выбирает `MACROPILOT_TAB=afk|click`.
- В окне не использовать значки Юникода (▶ ■ ↑ ↓): во встроенном шрифте их нет, получаются квадратики. Только текст. Шрифт Segoe UI подключается из `C:\Windows\Fonts`, если есть.
- Из песочницы нельзя: менять настройки репозитория, скачивать артефакты Actions, пушить теги. Релиз можно запустить через `gh api -X POST repos/dyrty11/macropilot/actions/workflows/release.yml/dispatches -f ref=main -f inputs[version]=X.Y.Z`.

## Правила
- Обходов античита не делаем (скрытие процесса, подмена ввода под драйвер и т. п.). Случайные паузы и диапазоны времени есть, это обычная функция. В README честно сказано про риск бана в онлайн-играх.
- Стиль окна: чёрный фон, карточки `#1c1c1e`, синий `#2d6ee6`, оранжевый `#ffa64b`, круглые углы (как на dyrty11.github.io).
- После значимого обновления обновлять этот файл, README и память Claude (`/areas/macro-app.md`), а на сайте dyrty11.github.io добавить проект (`projects.json`) и запись через `scripts/add-update.py`.

## Не сделано
- Значок в трее, автозапуск, проверка на настоящей Windows (владелец проверяет сам).
