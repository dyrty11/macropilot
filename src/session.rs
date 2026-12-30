//! Запуск макроса или записи в отдельном потоке, чтобы окно не зависало.
//! `Hub` держит запущенный макрос и сам реагирует на клавиши запуска, не завися от окна:
//! так горячие клавиши работают, даже когда окно свёрнуто или спрятано в трей.

use crate::i18n::tr;
use crate::input_win::{record, spawn_stop_watcher, WinInput};
use crate::model::Macro;
use crate::record::Raw;
use crate::runner::{run_progress, sleep_ms, Progress, Report, Stop};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

pub struct RunSession {
    pub stop: Stop,
    /// Сколько секунд осталось до старта (0, когда макрос уже идёт).
    pub countdown: Arc<AtomicU64>,
    pub progress: Arc<Progress>,
    handle: JoinHandle<Result<Report, String>>,
}

impl RunSession {
    pub fn start(m: Macro, delay_secs: u64, stop_vk: u16, window: Option<String>, limit_secs: u64, notify: Option<String>) -> RunSession {
        let stop = Stop::new();
        let countdown = Arc::new(AtomicU64::new(delay_secs));
        let progress = Arc::new(Progress::default());
        spawn_stop_watcher(stop_vk, stop.clone());
        let (s, c, p) = (stop.clone(), countdown.clone(), progress.clone());
        let handle = std::thread::spawn(move || {
            while c.load(Ordering::Relaxed) > 0 {
                if !sleep_ms(1000, &s) {
                    return Ok(Report { stopped: true, ..Report::default() });
                }
                c.fetch_sub(1, Ordering::Relaxed);
            }
            crate::runner::spawn_limit(&s, limit_secs);
            let mut rng = fastrand::Rng::new();
            let r = run_progress(&m, &mut WinInput { window }, &s, &mut rng, &p);
            s.trigger(); // остановить следящий поток
            if let Some(name) = notify {
                if let Some((title, body)) = crate::runner::finish_note(&name, &r) {
                    crate::sys_win::notify(&title, &body);
                }
            }
            r
        });
        RunSession { stop, countdown, progress, handle }
    }
    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }
    pub fn finish(self) -> Result<Report, String> {
        self.handle.join().unwrap_or_else(|_| Err(tr("поток макроса завершился с ошибкой", "the macro thread ended with an error").into()))
    }
}

/// Общее состояние запуска. Окно обновляет настройки, поток клавиш вызывает `hit`.
#[derive(Default)]
pub struct Hub {
    pub run: Option<RunSession>,
    /// Макрос, который запускает общая клавиша старта (тот, что открыт в окне).
    pub start: Option<Macro>,
    pub start_vk: u16,
    pub stop_vk: u16,
    /// Макросы со своей клавишей запуска.
    pub by_key: Vec<(u16, Macro)>,
    pub delay: u64,
    pub window: Option<String>,
    pub limit_secs: u64,
    /// Показывать уведомление Windows, когда макрос закончил сам.
    pub notify: bool,
    /// Итог последнего завершившегося запуска, для строки состояния.
    pub finished: Option<Result<Report, String>>,
}

impl Hub {
    /// Забирает итог, если макрос закончил.
    pub fn reap(&mut self) {
        if self.run.as_ref().is_some_and(RunSession::is_finished) {
            if let Some(r) = self.run.take() {
                self.finished = Some(r.finish());
            }
        }
    }

    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    pub fn launch(&mut self, m: Macro) -> Result<(), String> {
        m.validate()?;
        self.finished = None;
        let note = self.notify.then(|| m.name.clone());
        self.run = Some(RunSession::start(m, self.delay, self.stop_vk, self.window.clone(), self.limit_secs, note));
        Ok(())
    }

    /// Нажата клавиша запуска: остановить идущий макрос или запустить нужный.
    pub fn hit(&mut self, vk: u16) {
        self.reap();
        if let Some(r) = &self.run {
            r.stop.trigger();
            return;
        }
        let m = if vk == self.start_vk { self.start.clone() } else { self.by_key.iter().find(|(k, _)| *k == vk).map(|(_, m)| m.clone()) };
        if let Some(m) = m {
            if let Err(e) = self.launch(m) {
                self.finished = Some(Err(e));
            }
        }
    }
}

pub struct RecordSession {
    pub stop: Stop,
    handle: JoinHandle<Vec<Raw>>,
}

impl RecordSession {
    pub fn start(stop_vk: u16, mouse_path: bool) -> RecordSession {
        let stop = Stop::new();
        spawn_stop_watcher(stop_vk, stop.clone());
        let s = stop.clone();
        let handle = std::thread::spawn(move || {
            let ev = record(&s, stop_vk, mouse_path);
            s.trigger();
            ev
        });
        RecordSession { stop, handle }
    }
    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }
    pub fn finish(self) -> Vec<Raw> {
        self.handle.join().unwrap_or_default()
    }
}
