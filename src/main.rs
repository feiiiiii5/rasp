mod cli;
mod comments;
mod config;
mod diagnostic;
mod engine;
mod lang;
mod output;
mod progress;
mod rules;
mod style;

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    match cli::run() {
        Ok(code) => code,
        Err(error) => {
            let mut err = std::io::stderr().lock();
            drop(writeln!(err, "rasp: {error:#}"));
            ExitCode::from(2)
        }
    }
}
