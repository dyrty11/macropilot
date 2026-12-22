use macropilot::keys::{all_names, parse_key};
use macropilot::model::{Macro, Ms};
use macropilot::runner::afk_macro;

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

const HELP: &str = "MacroPilot: макросы для Windows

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

fn range(s: &str, scale: u64) -> Result<Ms, String> {
    let bad = || format!("не понял число или диапазон «{s}» (пример: 30 или 30-60)");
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
                    let v = it.next().ok_or(format!("после --{name} нужно значение"))?;
                    o.flags.push((name.to_string(), Some(v.clone())));
                } else if matches!(name, "wiggle" | "yes") {
                    o.flags.push((name.to_string(), None));
                } else {
                    return Err(format!("неизвестный параметр --{name}"));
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
    println!("Макрос «{}». Стоп: {} или Ctrl+C.", m.name, stop_key.to_uppercase());
    for left in (1..=delay).rev() {
        println!("Старт через {left}...");
        if !sleep_ms(1000, &stop) {
            println!("Остановлено до старта.");
            return Ok(());
        }
    }
    println!("Работаю.");
    macropilot::runner::spawn_limit(&stop, minutes * 60);
    let mut rng = fastrand::Rng::new();
    let report = run(m, &mut WinInput { window }, &stop, &mut rng)?;
    println!("{}: кругов {}, действий {}.", if report.stopped { "Остановлено" } else { "Готово" }, report.rounds, report.steps);
    Ok(())
}

#[cfg(not(any(windows, feature = "typecheck")))]
fn execute(_m: &Macro, _delay: u64, _stop_key: &str, _window: Option<String>, _minutes: u64) -> Result<(), String> {
    Err("MacroPilot работает только в Windows".into())
}

fn minutes(o: &Opts) -> Result<u64, String> {
    o.get("minutes").map(|m| m.parse().map_err(|_| "--minutes: нужно целое число минут".to_string())).transpose().map(|m| m.unwrap_or(0))
}

fn go() -> Result<(), String> {
    if let Some(dir) = macropilot::update::install_dir() {
        macropilot::update::cleanup_old(&dir);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        println!("{HELP}");
        return Ok(());
    };
    let rest = &args[1..];
    match cmd.as_str() {
        "help" | "--help" | "-h" => println!("{HELP}"),
        "version" | "--version" | "-V" => println!("MacroPilot {}", macropilot::update::VERSION),
        "update" => {
            let o = Opts::parse(rest, &[])?;
            println!("Установлена версия {}. Проверяю GitHub...", macropilot::update::VERSION);
            match macropilot::update::check()? {
                None => println!("Это последняя версия."),
                Some(rel) => {
                    println!("Доступна версия {}.\n{}", rel.version, rel.notes.trim());
                    if o.has("yes") {
                        let done = macropilot::update::install(&rel)?;
                        println!("Обновлено: {}. Запустите программу заново.", done.join(", "));
                    } else {
                        println!("Чтобы поставить: macropilot update --yes");
                    }
                }
            }
        }
        "keys" => println!("{}", all_names().join(" ")),
        "example" => println!("{EXAMPLE}"),
        "run" => {
            let o = Opts::parse(rest, &["times", "delay", "stop", "window", "minutes"])?;
            let path = o.rest.first().ok_or("укажите файл макроса: macropilot run макрос.json")?;
            let text = std::fs::read_to_string(path).map_err(|e| format!("не открыть {path}: {e}"))?;
            let mut m = Macro::from_json(&text)?;
            if let Some(t) = o.get("times") {
                m.repeat = t.parse().map_err(|_| "--times: нужно целое число".to_string())?;
            }
            let delay = o.get("delay").map(|d| d.parse().map_err(|_| "--delay: нужно целое число секунд".to_string())).transpose()?;
            execute(&m, delay.unwrap_or(3), o.get("stop").unwrap_or("f8"), o.get("window").map(str::to_string), minutes(&o)?)?;
        }
        "afk" => {
            let o = Opts::parse(rest, &["key", "every", "hold", "delay", "stop", "window", "minutes", "wiggle-px"])?;
            let key = o.get("key").unwrap_or("space");
            let key = if key == "none" { "" } else { key };
            let px: u32 = match o.get("wiggle-px") {
                Some(v) => v.parse().ok().filter(|n| (1..=200).contains(n)).ok_or("--wiggle-px: нужно число от 1 до 200")?,
                None if o.has("wiggle") => 12,
                None => 0,
            };
            if key.is_empty() && px == 0 {
                return Err("нужна клавиша (--key) или движение мыши (--wiggle)".into());
            }
            if !key.is_empty() {
                parse_key(key)?;
            }
            let every = range(o.get("every").unwrap_or("30-60"), 1000)?;
            let hold = range(o.get("hold").unwrap_or("50-120"), 1)?;
            if every.max() == 0 {
                return Err("--every: интервал должен быть больше нуля".into());
            }
            let delay = o.get("delay").map(|d| d.parse().map_err(|_| "--delay: нужно целое число секунд".to_string())).transpose()?;
            let m = afk_macro(key, every, hold, px);
            execute(&m, delay.unwrap_or(3), o.get("stop").unwrap_or("f8"), o.get("window").map(str::to_string), minutes(&o)?)?;
        }
        other => return Err(format!("неизвестная команда «{other}», справка: macropilot help")),
    }
    Ok(())
}

fn main() {
    if let Err(e) = go() {
        eprintln!("Ошибка: {e}");
        std::process::exit(1);
    }
}
