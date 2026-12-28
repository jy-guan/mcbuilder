//! How far a long command has got, on standard error: a bar on a terminal, and
//! otherwise a line now and then.

use std::io::{self, IsTerminal};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use indicatif::{ProgressBar, ProgressStyle};

use crate::output::complain;
use crate::text::count;

/// The least time between lines when there is no terminal.
const BETWEEN: Duration = Duration::from_secs(10);

pub(crate) struct Progress {
    shown: Shown,
}

enum Shown {
    Bar(ProgressBar),
    Lines {
        /// What is counted, and how many there are to be, if known.
        what: &'static str,
        total: Option<u64>,
        done: AtomicU64,
        last: Mutex<Instant>,
    },
}

impl Progress {
    /// Counts `what`, up to `total` if that is known.
    pub fn new(what: &'static str, total: Option<u64>) -> Self {
        let shown = if io::stderr().is_terminal() {
            let (bar, template) = match total {
                Some(total) => (
                    ProgressBar::new(total),
                    "{wide_bar} {human_pos}/{human_len} {msg}, {eta} left",
                ),
                None => (
                    ProgressBar::new_spinner(),
                    "{spinner} {human_pos} {msg}, {elapsed}",
                ),
            };
            let style = ProgressStyle::with_template(template).expect("a valid template");
            Shown::Bar(bar.with_style(style).with_message(what))
        } else {
            Shown::Lines {
                what,
                total,
                done: AtomicU64::new(0),
                last: Mutex::new(Instant::now()),
            }
        };
        Self { shown }
    }

    /// Counts `more`.
    pub fn add(&self, more: u64) {
        match &self.shown {
            Shown::Bar(bar) => bar.inc(more),
            Shown::Lines { done, .. } => {
                let now = done.fetch_add(more, Ordering::Relaxed) + more;
                self.line(now);
            }
        }
    }

    /// Says that `now` have been counted.
    pub fn set(&self, now: u64) {
        match &self.shown {
            Shown::Bar(bar) => bar.set_position(now),
            Shown::Lines { done, .. } => {
                done.store(now, Ordering::Relaxed);
                self.line(now);
            }
        }
    }

    fn line(&self, now: u64) {
        let Shown::Lines {
            what, total, last, ..
        } = &self.shown
        else {
            return;
        };
        // Whoever holds it is printing a line.
        let Ok(mut last) = last.try_lock() else {
            return;
        };
        if last.elapsed() < BETWEEN {
            return;
        }
        *last = Instant::now();
        match total {
            Some(total) => complain!("{} of {} {what}", count(now), count(*total)),
            None => complain!("{} {what}", count(now)),
        }
    }

    /// Takes the bar away.
    pub fn finish(&self) {
        if let Shown::Bar(bar) = &self.shown {
            bar.finish_and_clear();
        }
    }
}
