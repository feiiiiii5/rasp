use std::io::{IsTerminal, Write};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::style::{Style, timing};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Stdout,
    Stderr,
}

static STARTED: Mutex<Option<Instant>> = Mutex::new(None);
static LINE: Mutex<Option<(String, Place)>> = Mutex::new(None);

pub(crate) fn start() {
    if let Ok(mut started) = STARTED.lock() {
        *started = Some(Instant::now());
    }
}

fn set(label: String, place: Place) {
    if let Ok(mut line) = LINE.lock() {
        *line = Some((label, place));
    }
}

pub(crate) fn say(label: impl Into<String>) {
    set(label.into(), Place::Stdout);
}

pub(crate) fn say_beside_data(label: impl Into<String>) {
    set(label.into(), Place::Stderr);
}

pub(crate) fn finish() {
    let Some((label, place)) = LINE.lock().ok().and_then(|mut line| line.take()) else {
        return;
    };
    let elapsed = STARTED
        .lock()
        .ok()
        .and_then(|started| *started)
        .map_or_else(Duration::default, |started| started.elapsed());
    match place {
        Place::Stdout => {
            let line = timing(Style::stdout(), &label, elapsed);
            drop(writeln!(std::io::stdout().lock(), "{line}"));
        }
        Place::Stderr => {
            let stderr = std::io::stderr();
            if stderr.is_terminal() {
                let line = timing(Style::detect(true), &label, elapsed);
                drop(writeln!(stderr.lock(), "{line}"));
            }
        }
    }
}
