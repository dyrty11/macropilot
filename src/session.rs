//! Запуск макроса или записи в отдельном потоке, чтобы окно не зависало.

use crate::input_win::{record, spawn_stop_watcher, WinInput};
use crate::model::Macro;
use crate::record::Raw;
use crate::runner::{run_progress, sleep_ms, Report, Stop};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

pub struct RunSession {
    pub stop: Stop,
    /// Сколько секунд осталось до старта (0, когда макрос уже идёт).
    pub countdown: Arc<AtomicU64>,
    /// Сколько действий выполнено.
    pub steps: Arc<AtomicU64>,
    handle: JoinHandle<Result<Report, String>>,
}

impl RunSession {
    pub fn start(m: Macro, delay_secs: u64, stop_vk: u16, window: Option<String>, limit_secs: u64) -> RunSession {
        let stop = Stop::new();
        let countdown = Arc::new(AtomicU64::new(delay_secs));
        let steps = Arc::new(AtomicU64::new(0));
        spawn_stop_watcher(stop_vk, stop.clone());
        let (s, c, p) = (stop.clone(), countdown.clone(), steps.clone());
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
            r
        });
        RunSession { stop, countdown, steps, handle }
    }
    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }
    pub fn finish(self) -> Result<Report, String> {
        self.handle.join().unwrap_or_else(|_| Err("поток макроса завершился с ошибкой".into()))
    }
}

pub struct RecordSession {
    pub stop: Stop,
    handle: JoinHandle<Vec<Raw>>,
}

impl RecordSession {
    pub fn start(stop_vk: u16) -> RecordSession {
        let stop = Stop::new();
        spawn_stop_watcher(stop_vk, stop.clone());
        let s = stop.clone();
        let handle = std::thread::spawn(move || {
            let ev = record(&s, stop_vk);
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
