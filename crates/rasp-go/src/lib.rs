mod ast;
mod check;
mod comment_text;
mod constraint;
mod doc;
mod error;
mod imports;
mod literal;
mod parser;
mod pdqsort;
mod printer;
mod scanner;
mod simplify;
mod source;
mod tabwriter;
mod token;
mod unicode;
mod vet;
mod walk;

use std::borrow::Cow;
use std::{mem, thread};

pub use error::{FormatError, SyntaxError};
pub use vet::{Finding, Source, vet};

use check::Fingerprint;
use parser::ParseFailure;
use source::{Lines, Pos};

const SHALLOW_NESTING: usize = 200;
const DEEPEST_NESTING: usize = 100_000;
const DEEP_STACK: usize = 1 << 30;
const MAX_PASSES: usize = 10;

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub simplify: bool,
}

struct Previous<'s> {
    source: Cow<'s, str>,
    fingerprint: Fingerprint,
    body: Pos,
}

fn settle(source: &str, options: Options, limit: usize) -> Result<String, ParseFailure> {
    let mut current = Cow::Borrowed(source);
    let mut previous: Option<Previous<'_>> = None;
    for _ in 0..MAX_PASSES {
        let mut lines = Lines::new(&current);
        let mut file = match parser::parse_file(&current, &lines, limit) {
            Err(ParseFailure::Error(_)) if previous.is_some() => {
                return Err(FormatError::Unsafe.into());
            }
            parsed => parsed?,
        };
        let body = check::body_start(&file);
        imports::sort_imports(&mut file, &mut lines);
        if options.simplify {
            simplify::simplify(&mut file);
        }
        let output = printer::print_file(&file, &lines, current.len());
        let settled = output == *current;
        if settled && previous.is_none() {
            return Ok(output);
        }
        let fingerprint = check::fingerprint(&file);
        if let Some(before) = &previous
            && (before.fingerprint != fingerprint
                || !check::same_tokens(
                    (&before.source, before.body),
                    (&current, body),
                    options.simplify,
                ))
        {
            return Err(FormatError::Unsafe.into());
        }
        if settled {
            return Ok(output);
        }
        previous = Some(Previous {
            source: mem::replace(&mut current, Cow::Owned(output)),
            fingerprint,
            body,
        });
    }
    Err(FormatError::Unstable.into())
}

fn settle_on_deep_stack(source: &str, options: Options) -> Result<String, ParseFailure> {
    thread::scope(|scope| {
        thread::Builder::new()
            .stack_size(DEEP_STACK)
            .spawn_scoped(scope, || settle(source, options, DEEPEST_NESTING))
            .ok()
            .and_then(|worker| worker.join().ok())
            .unwrap_or_else(|| Err(FormatError::TooDeep.into()))
    })
}

pub fn format(source: &str, options: Options) -> Result<String, FormatError> {
    let result = match settle(source, options, SHALLOW_NESTING) {
        Err(ParseFailure::TooDeep(_)) => settle_on_deep_stack(source, options),
        result => result,
    };
    result.map_err(|failure| match failure {
        ParseFailure::Error(error) => error,
        ParseFailure::TooDeep(error) => FormatError::Syntax(error),
    })
}
