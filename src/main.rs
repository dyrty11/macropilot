use macropilot::i18n::tr;
use macropilot::keys::{all_names, parse_key};
use macropilot::model::{Macro, Ms};
use macropilot::runner::afk_macro;
use macropilot::trf;

const EXAMPLE: &str = r#"{
  "name": "пример",
  "repeat": 0,
  "steps": [
    { "key": "w", "hold": [80, 160] },
    { "wait": [20000, 40000] },
    { "click": "left", "hold": 60 },
    { "move": [10, 0] },
    { "key": "e", "times": 3, "every": 120 }
  ]
}"#;

const HELP_RU: &str = "MacroPilot: макросы для Windows

  macropilot run макрос.json [--times N] [--delay СЕК] [--stop КЛАВИША] [--window ТЕКСТ] [--minutes N]
      выполнить макрос из файла (--times заменяет repeat, 0 значит без конца)
  macropilot afk [--key space] [--every 30-60] [--hold 50-120] [--wiggle] [--wiggle-px 12] [--delay СЕК] [--stop КЛАВИША] [--window ТЕКСТ] [--minutes N]
      анти-АФК: раз в случайные 30-60 секунд нажать клавишу
  macropilot update [--yes]
      проверить обновление на GitHub; с --yes скачать, сверить SHA-256 и поставить
  macropilot version    номер версии
  macropilot keys       список имён клавиш
  macropilot example    пример макроса

--minutes N: остановиться через N минут.
--window Название: нажимать только пока заголовок активного окна содержит этот текст,
в остальное время макрос ждёт. Нужно, чтобы клавиши не уходили в браузер или чат.

Остановка: клавиша F8 (меняется через --stop) работает в любом окне, в том числе в игре.
Ещё работает Ctrl+C в консоли. При остановке зажатые клавиши и кнопки мыши отпускаются.
Перед стартом идёт отсчёт (по умолчанию 3 секунды), чтобы переключиться в нужное окно.";

const HELP_EN: &str = "MacroPilot: macros for Windows

  macropilot run macro.json [--times N] [--delay SEC] [--stop KEY] [--window TEXT] [--minutes N]
      run a macro from a file (--times replaces repeat, 0 means endless)
  macropilot afk [--key space] [--every 30-60] [--hold 50-120] [--wiggle] [--wiggle-px 12] [--delay SEC] [--stop KEY] [--window TEXT] [--minutes N]
      anti-AFK: press a key every random 30-60 seconds
  macropilot update [--yes]
      check GitHub for an update; with --yes download, verify SHA-256 and install
  macropilot version    version number
  macropilot keys       list of key names
  macropilot example    sample macro

--minutes N: stop after N minutes.
--window Title: press keys only while the active window title contains this text,
otherwise the macro waits. Keeps keys from going to a browser or a chat.

Stop: the F8 key (change it with --stop) works in any window, including a game.
Ctrl+C in the console works too. On stop, held keys and mouse buttons are released.
Before the start there is a countdown (3 seconds by default) so you can switch to the right window.";

fn help() -> &'static str {
    tr(HELP_RU, HELP_EN)
}

fn range(s: &str, scale: u64) -> Result<Ms, String> {
    let bad = || trf!("не понял число или диапазон «{s}» (пример: 30 или 30-60)", "cannot read the number or range \"{s}\" (example: 30 or 30-60)");
    let num = |t: &str| t.trim().parse::<f64>().map(|v| (v * scale as f64) as u64).map_err(|_| bad());
    match s.split_once('-') {
        Some((a, b)) => Ok(Ms::Range([num(a)?, num(b)?])),
        None => Ok(Ms::Fixed(num(s)?)),
    }
}

struct Opts {
    rest: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

impl Opts {
    fn parse(args: &[String], with_value: &[&str]) -> Result<Opts, String> {
        let mut o = Opts { rest: vec![], flags: vec![] };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if let Some(name) = a.strip_prefix("--") {
                if with_value.contains(&name) {
                    let v = it.next().ok_or_else(|| trf!("после --{name} нужно значение", "--{name} needs a value"))?;
                    o.flags.push((name.to_string(), Some(v.clone())));
                } else if matches!(name, "wiggle" | "yes") {
                    o.flags.push((name.to_string(), None));
                } else {
                    return Err(trf!("неизвестный параметр --{name}", "unknown option --{name}"));
                }
            } else {
                o.rest.push(a.clone());
            }
        }
        Ok(o)
    }
    fn get(&self, name: &str) -> Option<&str> {
        self.flags.iter().find(|(n, _)| n == name).and_then(|(_, v)| v.as_deref())
    }
    fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|(n, _)| n == name)
    }
}

#[cfg(any(windows, feature = "typecheck"))]
fn execute(m: &Macro, delay: u64, stop_key: &str, window: Option<String>, minutes: u64) -> Result<(), String> {
    use macropilot::input_win::{install_ctrl_c, spawn_stop_watcher, WinInput};
    use macropilot::runner::{run, sleep_ms, Stop};
    let stop_vk = parse_key(stop_key)?.vk;
    let stop = Stop::new();
    install_ctrl_c(stop.clone());
    spawn_stop_watcher(stop_vk, stop.clone());
    println!("{}", trf!("Макрос «{}». Стоп: {} или Ctrl+C.", "Macro \"{}\". Stop: {} or Ctrl+C.", m.name, stop_key.to_uppercase()));
    for left in (1..=delay).rev() {
        println!("{}", trf!("Старт через {left}...", "Starting in {left}..."));
        if !sleep_ms(1000, &stop) {
            println!("{}", tr("Остановлено до старта.", "Stopped before the start."));
            return Ok(());
        }
    }
    println!("{}", tr("Работаю.", "Running."));
    macropilot::runner::spawn_limit(&stop, minutes * 60);
    let mut rng = fastrand::Rng::new();
    let report = run(m, &mut WinInput { window }, &stop, &mut rng)?;
    println!(
        "{}",
        trf!(
            "{}: кругов {}, действий {}.",
            "{}: rounds {}, actions {}.",
            if report.stopped { tr("Остановлено", "Stopped") } else { tr("Готово", "Done") },
            report.rounds,
            report.steps
        )
    );
    Ok(())
}

#[cfg(not(any(windows, feature = "typecheck")))]
fn execute(_m: &Macro, _delay: u64, _stop_key: &str, _window: Option<String>, _minutes: u64) -> Result<(), String> {
    Err(tr("MacroPilot работает только в Windows", "MacroPilot only works on Windows").into())
}

fn minutes(o: &Opts) -> Result<u64, String> {
    o.get("minutes")
        .map(|m| m.parse().map_err(|_| tr("--minutes: нужно целое число минут", "--minutes: a whole number of minutes is needed").to_string()))
        .transpose()
        .map(|m| m.unwrap_or(0))
}

fn go() -> Result<(), String> {
    // Язык консоли: MACROPILOT_LANG=ru|en, иначе как в настройках окна, иначе по системе.
    let setting = std::env::var("MACROPILOT_LANG").unwrap_or_else(|_| macropilot::settings::load(&macropilot::settings::default_path()).language);
    macropilot::i18n::set_en(macropilot::i18n::resolve(&setting));
    if let Some(dir) = macropilot::update::install_dir() {
        macropilot::update::cleanup_old(&dir);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        println!("{}", help());
        return Ok(());
    };
    let rest = &args[1..];
    match cmd.as_str() {
        "help" | "--help" | "-h" => println!("{}", help()),
        "version" | "--version" | "-V" => println!("MacroPilot {}", macropilot::update::VERSION),
        "update" => {
            let o = Opts::parse(rest, &[])?;
            println!("{}", trf!("Установлена версия {}. Проверяю GitHub...", "Installed version {}. Checking GitHub...", macropilot::update::VERSION));
            match macropilot::update::check()? {
                None => println!("{}", tr("Это последняя версия.", "This is the latest version.")),
                Some(rel) => {
                    println!("{}", trf!("Доступна версия {}.\n{}", "Version {} is available.\n{}", rel.version, rel.notes.trim()));
                    if o.has("yes") {
                        let done = macropilot::update::install(&rel)?;
                        println!("{}", trf!("Обновлено: {}. Запустите программу заново.", "Updated: {}. Start the program again.", done.join(", ")));
                    } else {
                        println!("{}", tr("Чтобы поставить: macropilot update --yes", "To install: macropilot update --yes"));
                    }
                }
            }
        }
        "keys" => println!("{}", all_names().join(" ")),
        "example" => println!("{EXAMPLE}"),
        "run" => {
            let o = Opts::parse(rest, &["times", "delay", "stop", "window", "minutes"])?;
            let path = o.rest.first().ok_or(tr("укажите файл макроса: macropilot run макрос.json", "give a macro file: macropilot run macro.json"))?;
            let text = std::fs::read_to_string(path).map_err(|e| trf!("не открыть {path}: {e}", "cannot open {path}: {e}"))?;
            let mut m = Macro::from_json(&text)?;
            if let Some(t) = o.get("times") {
                m.repeat = t.parse().map_err(|_| tr("--times: нужно целое число", "--times: a whole number is needed").to_string())?;
            }
            let delay = o
                .get("delay")
                .map(|d| d.parse().map_err(|_| tr("--delay: нужно целое число секунд", "--delay: a whole number of seconds is needed").to_string()))
                .transpose()?;
            execute(&m, delay.unwrap_or(3), o.get("stop").unwrap_or("f8"), o.get("window").map(str::to_string), minutes(&o)?)?;
        }
        "afk" => {
            let o = Opts::parse(rest, &["key", "every", "hold", "delay", "stop", "window", "minutes", "wiggle-px"])?;
            let key = o.get("key").unwrap_or("space");
            let key = if key == "none" { "" } else { key };
            let px: u32 = match o.get("wiggle-px") {
                Some(v) => v
                    .parse()
                    .ok()
                    .filter(|n| (1..=200).contains(n))
                    .ok_or(tr("--wiggle-px: нужно число от 1 до 200", "--wiggle-px: a number from 1 to 200 is needed"))?,
                None if o.has("wiggle") => 12,
                None => 0,
            };
            if key.is_empty() && px == 0 {
                return Err(tr("нужна клавиша (--key) или движение мыши (--wiggle)", "a key (--key) or mouse movement (--wiggle) is needed").into());
            }
            if !key.is_empty() {
                parse_key(key)?;
            }
            let every = range(o.get("every").unwrap_or("30-60"), 1000)?;
            let hold = range(o.get("hold").unwrap_or("50-120"), 1)?;
            if every.max() == 0 {
                return Err(tr("--every: интервал должен быть больше нуля", "--every: the interval must be greater than zero").into());
            }
            let delay = o
                .get("delay")
                .map(|d| d.parse().map_err(|_| tr("--delay: нужно целое число секунд", "--delay: a whole number of seconds is needed").to_string()))
                .transpose()?;
            let m = afk_macro(key, every, hold, px);
            execute(&m, delay.unwrap_or(3), o.get("stop").unwrap_or("f8"), o.get("window").map(str::to_string), minutes(&o)?)?;
        }
        other => return Err(trf!("неизвестная команда «{other}», справка: macropilot help", "unknown command \"{other}\", help: macropilot help")),
    }
    Ok(())
}

fn main() {
    if let Err(e) = go() {
        eprintln!("{}: {e}", tr("Ошибка", "Error"));
        std::process::exit(1);
    }
}
