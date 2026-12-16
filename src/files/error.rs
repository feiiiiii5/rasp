use std::fmt::Display;
use std::io;

use crate::files::sanitize::write_sanitized;

macro_rules! print_error {
    ($fmt:literal, $($arg:expr),*) => {
        {
            use std::io::Write as _;
            drop(writeln!(std::io::stderr().lock(), concat!("[rasp error]: ", $fmt), $($crate::files::error::SanitizeErr::sanitize($arg)),*));
        }
    }
}

pub(crate) trait SanitizeErr {
    type Sanitized: Display;

    fn sanitize(self) -> Self::Sanitized;
}

impl SanitizeErr for &str {
    type Sanitized = Self;

    fn sanitize(self) -> Self {
        self
    }
}

impl SanitizeErr for io::Error {
    type Sanitized = SanitizedError<Self>;

    fn sanitize(self) -> Self::Sanitized {
        SanitizedError(self)
    }
}

impl SanitizeErr for ignore::Error {
    type Sanitized = SanitizedError<Self>;

    fn sanitize(self) -> Self::Sanitized {
        SanitizedError(self)
    }
}

pub(crate) struct SanitizedError<E>(E);

impl<E: std::error::Error> Display for SanitizedError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let raw = self.0.to_string();
        write_sanitized(f, &raw)
    }
}
