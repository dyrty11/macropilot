# Контекст проекта: MacroPilot

Макросы для Windows (Rust, MIT), владелец dyrty11. Язык общения: русский, коротко. Делать и выпускать, небольшими этапами.

## Устройство
- `src/lib.rs`: `keys` (имена клавиш), `model` (JSON-макрос), `runner` (выполнение через трейт `Input`, остановка `Stop`), `editor` (строки для окна), `store` (макросы в `%APPDATA%\MacroPilot\macros`), `record` (события → шаги), `update` (обновления). Эти модули работают без Windows и покрыты тестами.
- Только Windows: `input_win` (SendInput скан-кодами, опрос F8 через GetAsyncKeyState, запись опросом, `Hotkey`, заголовок активного окна), `session` (потоки запуска и записи).
- `src/main.rs`: консоль (`run`, `afk`, `keys`, `example`). `src/bin/macropilot-gui`: окно на egui/eframe 0.38 (glow).
- Аварийная остановка обязательна: любой новый запуск макроса идёт с `Stop` и опросом стоп-клавиши; зажатые клавиши отпускает `Guard` в `runner`.
- Горячие клавиши: `Hotkeys` в `input_win` опрашивает набор клавиш (старт F9 + `hotkey` каждого сохранённого макроса); `Macro::validate` не даёт задать клавишу запуска, которую макрос сам нажимает.
- Обновления: `update.rs` (GitHub API → релиз с zip и `.sha256`, проверка SHA-256, распаковка только своих exe, замена через переименование в `.old`, `cleanup_old` при запуске). HTTP через ureq (на Windows native-tls/schannel, иначе rustls). Адреса загрузки принимаются только с `https://github.com/dyrty11/macropilot/releases/download/`. Путь к exe запоминается при старте (`exe_path`), иначе после переименования Windows отдаёт `.old`. Релиз обязан содержать `-windows.zip` и `-windows.zip.sha256` (workflow `release` их делает; описание берёт из `CHANGELOG.md`, раздел `## X.Y.Z`). При новом релизе дописывать CHANGELOG.
- Запуск: `session::Hub` (общее состояние) принимает нажатия клавиш запуска в потоке `Hotkeys`, без окна: окно может быть свёрнуто или в трее и не рисовать кадры. Окно только пишет в Hub актуальные настройки (`sync_hub`) и читает ход выполнения (`Progress`). Спрятанное окно показывается напрямую через WinAPI (`sys_win::show_main_window`), а не командой egui.
- `sys_win`: автозапуск (реестр HKCU Run), проверка и запрос прав администратора, показ окна. `settings`: настройки окна в `%APPDATA%\MacroPilot\settings.json`. Трей: `src/bin/macropilot-gui/tray.rs` (tray-icon, только Windows, на Linux проверить нельзя, его проверяет CI).
- Шаг `wait_color` (`model::ColorWait`): цвет пикселя читает `Input::pixel` (`input_win::pixel_at`, GetPixel), опрос раз в 100 мс, останавливается `Stop`. Запись мыши: `record(stop, vk, mouse_path)`, движение опросом (≥8 px и ≥50 мс), колесо через хук WH_MOUSE_LL в `input_win::wheel` (только читает).
- Шаги: `key` принимает сочетания через плюс (`parse_combo`), `type` печатает текст через `KEYEVENTF_UNICODE`.
- Если макрос привязан к окну, `Input::active()` ставит его на паузу.

- Установщик: `installer/` (отдельный пакет `pilot-setup`, не в workspace), один код для MacroPilot и FilePilot (`INSTALLER_APP`). Описание, флаги, устройство и проверка в `installer/README.md`. Его собирают `build.yml` (job `installer`) и `release.yml` (в релиз кладётся `MacroPilotSetup.exe` и `.sha256`). Логика (`plan.rs`, `archive.rs`, `worker.rs`) через трейт `Sys` проверяется тестами без Windows: `cd installer && cargo test --lib --no-default-features`. Проверка окна: Xvfb + заглушки (список в `installer/README.md`) и `PILOT_DEMO=...`.
- FilePilot получает свой установщик через workflow `installer.yml` в репозитории dyrty11/filepilot: он берёт исходники из этого репозитория (закреплённый коммит), собирает `FilePilotInstaller.exe` и кладёт в релиз рядом с прежним `FilePilotSetup.exe` на Inno Setup. Прежний не заменён: встроенное обновление FilePilot запускает именно его (регулярка `FilePilotSetup-X.Y.Z.exe`, флаги `/SILENT /CLOSEAPPLICATIONS /NORESTART /RELAUNCH=1`); менять после проверки владельцем на Windows.

- Анти-АФК: `afk_macro(key, every, hold, wiggle_px)`; мышь идёт квадратом мелкими шагами (4 шага по `wiggle_px/4`, суммы по осям нулевые) и возвращается на место; пустая клавиша = только мышь. 2 пикселя (до 0.9.2) терялись.
- Кнопка «Нажать клавишу» (`keys::capturable/pressed_name/modifiers_name`, опрос `input_win::pressed_keys`, `Capture`/`Target` в `app.rs`): вписывает клавишу или сочетание нажатием; пока ждём, `Hotkeys` очищены.
- Версии 0.9.1–0.9.2: установщик без белых уголков и со значком программы; сведения о файле (издатель dyrty11) в exe и установщике; в README объяснён SmartScreen (без платной подписи убрать нельзя).

- Шаг `find_image` (`model::FindImage`, `image::{Image, find}`): образец хранится в макросе как `{w,h,data}` (сырые RGB в base64, 4..256 пикселей, свой base64 без зависимостей); поиск `image::find` по снимку (опорные точки + до 5% непохожих пикселей, допуск по умолчанию 16). Снимок: `Input::grab`/`screen_rect` (на Windows `input_win::grab_screen` через BitBlt|CAPTUREBLT и GetDIBits, `grab_around_cursor` для кнопки «Взять образец»). Runner опрашивает раз в 250 мс, как `wait_color`, потом наводит мышь и кликает. Строка редактора использует поля `image`, `click`, `region`, `size`, смещение клика лежит в `x`,`y`. Версия 0.12.0. В окне не проверено на Windows.
- Шаг `while_color` (`model::WhileColor`: x, y, color, tol, `body`, `absent`, `max`): цикл «пока», тело идёт следующими `body` шагами. В `runner::run_progress` стек `loops` (конец тела, начало, проходов): в конце тела прыжок на проверку условия с паузой 20 мс; `max` ограничивает проходы. `Macro::validate` проверяет, что вложенный блок лежит внутри внешнего (`block_end`). Версия 0.11.0.
- Шаг `if_color` (`model::IfColor`: x, y, color, tol, `then`, `else`, `absent`): плоские блоки, шаги ветки идут сразу за условием (`then` штук, затем `else` штук), вложение через счёт шагов (в счёт входят тела вложенных условий). Выполнение в `runner::run_progress` (`check_color`, список `jumps` пропускает «иначе» после выполненного «то»); валидация в `Macro::validate`; в окне глубина строк `editor::depths` (отступ 28 px). Версия 0.10.0.

- Английский интерфейс (0.13.0): `src/i18n.rs` (`tr(ru, en)`, макрос `trf!` для `format!`, `resolve("auto"|"ru"|"en")`, язык системы через GetUserDefaultUILanguage); настройка `language` в `settings.json`, выбор в «Программа». Новые подписи окна, ошибки в `model`/`keys`/`update`/`store` писать сразу парой `tr("ru", "en")`. Консоль (`src/main.rs`) не переведена. В тестах язык русский по умолчанию.

## Проверка без Windows (песочница Claude)
- Логика: `cargo test --lib --no-default-features`.
- Перед коммитом: `cargo fmt` (rustfmt.toml, ширина 160) и `cargo clippy --features typecheck --all-targets -- -D warnings`.
- Типы Windows-части и окна: `cargo check --features typecheck` (запускать программу так нельзя).
- Настоящую сборку и тесты на Windows делает GitHub Actions (`build`: fmt, clippy без блокировки, тесты, артефакт `macropilot-windows`); релиз по кнопке (`release`, ввод версии).
- Оформление окна можно смотреть на снимке: Xvfb + mesa есть в песочнице. Нужна заглушка Windows-функций (небольшой C-файл с GetAsyncKeyState, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowTextW, MapVirtualKeyW, SendInput, SetConsoleCtrlHandler; с 0.7 ещё CloseHandle, FindWindowW, GetCurrentProcess, GetTokenInformation, OpenProcessToken, Reg*, ShellExecuteW, ShowWindow; с 0.8 GetDC, GetPixel, ReleaseDC, GetModuleHandleW, GetCurrentThreadId, PostThreadMessageW, SetWindowsHookExW, CallNextHookEx, GetMessageW, TranslateMessage, DispatchMessageW, UnhookWindowsHookEx), сборка `RUSTFLAGS="-C link-arg=stub.o" CARGO_TARGET_DIR=/другая/папка cargo build --features typecheck --bin macropilot-gui`, запуск `DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1`, снимок `import -window root`. Вкладку выбирает `MACROPILOT_TAB=afk|click`, окно обновления без сети: `MACROPILOT_FAKE_UPDATE=1`. На Linux в песочнице настоящую проверку обновления не проверить (прокси подменяет сертификат).
- Левая панель окна с фиксированной шириной (`exact_size`), ширина кнопок считается один раз с запасом: иначе панель растёт каждый кадр (баг 0.7.0). Проверять наведением мыши (python-xlib, XTEST) в Xvfb.
- В окне не использовать значки Юникода (▶ ■ ↑ ↓): во встроенном шрифте их нет, получаются квадратики. Только текст. Шрифт Segoe UI подключается из `C:\Windows\Fonts`, если есть.
- Из песочницы нельзя: менять настройки репозитория, скачивать артефакты Actions, пушить теги. Релиз можно запустить через `gh api -X POST repos/dyrty11/macropilot/actions/workflows/release.yml/dispatches -f ref=main -f inputs[version]=X.Y.Z`.

## Правила
- Обходов античита не делаем (скрытие процесса, подмена ввода под драйвер и т. п.). Случайные паузы и диапазоны времени есть, это обычная функция. В README честно сказано про риск бана в онлайн-играх.
- Стиль окна: чёрный фон, карточки `#1c1c1e`, синий `#2d6ee6`, оранжевый `#ffa64b`, круглые углы (как на dyrty11.github.io).
- После значимого обновления обновлять этот файл, README и память Claude (`/areas/macro-app.md`), а на сайте dyrty11.github.io добавить проект (`projects.json`) и запись через `scripts/add-update.py`.

## Не сделано
- Проверка на настоящей Windows (владелец проверяет сам; трей, автозапуск и запись видны только там).
- Условия не по цвету (только `if_color`), перевод консоли `macropilot` на английский, подпись exe.
- Страница MacroPilot на сайте dyrty11.github.io.
