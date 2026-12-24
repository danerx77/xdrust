//! Kontekst zadania: anulowanie + raportowanie postępu i logów (z ograniczaniem częstotliwości).
use crate::error::{Error, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub stage: String,
    pub label: String,
    pub file: String,
    pub file_index: usize,
    pub file_count: usize,
    pub file_frac: f64,
    pub overall: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub level: Level,
    pub message: String,
    pub time: chrono::DateTime<chrono::Local>,
}

type ProgressFn = Box<dyn Fn(&Progress) + Send + Sync>;
type LogFn = Box<dyn Fn(&LogEntry) + Send + Sync>;

struct Inner {
    cancelled: AtomicBool,
    on_progress: Option<ProgressFn>,
    on_log: Option<LogFn>,
    last: Mutex<Instant>,
}

#[derive(Clone)]
pub struct Ctx {
    inner: Arc<Inner>,
}

impl Ctx {
    /// Kontekst bez raportowania (testy, CLI).
    pub fn headless() -> Self {
        Self::with(None, None)
    }
    pub fn with(on_progress: Option<ProgressFn>, on_log: Option<LogFn>) -> Self {
        Ctx {
            inner: Arc::new(Inner {
                cancelled: AtomicBool::new(false),
                on_progress,
                on_log,
                last: Mutex::new(Instant::now() - Duration::from_secs(1)),
            }),
        }
    }
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::SeqCst)
    }
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
    fn emit(&self, p: Progress, force: bool) {
        if let Some(f) = &self.inner.on_progress {
            if !force {
                let mut last = self.inner.last.lock().unwrap();
                if last.elapsed() < Duration::from_millis(80) {
                    return;
                }
                *last = Instant::now();
            }
            f(&p);
        }
    }
    /// Postęp z ograniczeniem częstotliwości (co ~80 ms).
    #[allow(clippy::too_many_arguments)]
    pub fn progress(&self, stage: &str, label: &str, file: &str, index: usize, count: usize, frac: f64, overall: f64) {
        self.emit(
            Progress {
                stage: stage.into(),
                label: label.into(),
                file: file.into(),
                file_index: index,
                file_count: count,
                file_frac: frac.clamp(0.0, 1.0),
                overall: overall.clamp(0.0, 1.0),
            },
            false,
        );
    }
    /// Postęp bez ograniczania (zmiana etapu).
    pub fn stage(&self, stage: &str, label: &str, overall: f64) {
        self.emit(Progress { stage: stage.into(), label: label.into(), overall, ..Default::default() }, true);
    }
    pub fn log(&self, level: Level, message: impl Into<String>) {
        if let Some(f) = &self.inner.on_log {
            f(&LogEntry { level, message: message.into(), time: chrono::Local::now() });
        }
    }
    pub fn info(&self, m: impl Into<String>) {
        self.log(Level::Info, m)
    }
    pub fn warn(&self, m: impl Into<String>) {
        self.log(Level::Warn, m)
    }
    pub fn error(&self, m: impl Into<String>) {
        self.log(Level::Error, m)
    }
    pub fn success(&self, m: impl Into<String>) {
        self.log(Level::Success, m)
    }
}
