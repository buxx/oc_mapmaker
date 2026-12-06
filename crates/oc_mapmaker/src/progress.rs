//! Progress reporting and cancellation shared between worker thread and GUI (or terminal).

use std::{
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Debug, Default, Clone)]
pub struct State {
    pub step: String,
    pub fraction: f32,
    pub logs: Vec<String>,
}

/// Error returned when the user stopped the generation.
#[derive(Debug, Clone, Copy)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "stopped by user")
    }
}

impl std::error::Error for Cancelled {}

#[derive(Debug, Default, Clone)]
pub struct Progress {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
}

impl Progress {
    pub fn log(&self, message: impl Into<String>) {
        let message = message.into();
        tracing::info!("{message}");
        self.state.lock().expect("not poisoned").logs.push(message);
    }

    /// Start a new step. Fails with [`Cancelled`] if the user asked to stop.
    pub fn step(&self, step: impl Into<String>, fraction: f32) -> Result<(), Cancelled> {
        self.check()?;
        let step = step.into();
        tracing::info!("[{:>3.0}%] {step}", fraction * 100.0);
        let mut state = self.state.lock().expect("not poisoned");
        state.logs.push(format!("» {step}"));
        state.step = step;
        state.fraction = fraction;
        Ok(())
    }

    pub fn snapshot(&self) -> State {
        self.state.lock().expect("not poisoned").clone()
    }

    /// Ask the worker to stop as soon as possible.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Shared flag set by [`Progress::cancel`].
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub fn check(&self) -> Result<(), Cancelled> {
        if self.is_cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }

    /// Sleep, waking up early (with [`Cancelled`]) if the user asks to stop.
    pub fn sleep(&self, duration: Duration) -> Result<(), Cancelled> {
        let end = Instant::now() + duration;
        loop {
            self.check()?;
            let now = Instant::now();
            if now >= end {
                return Ok(());
            }
            std::thread::sleep((end - now).min(Duration::from_millis(100)));
        }
    }
}
