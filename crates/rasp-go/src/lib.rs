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
mod rewrite;
mod scanner;
mod simplify;
mod source;
mod swar;
mod token;
mod unicode;
mod vet;
mod walk;

use std::borrow::Cow;
use std::{mem, thread};

pub use error::{FormatError, SyntaxError};
pub use vet::{Finding, Source, vet};

use parser::ParseFailure;
use printer::Mode;
use rewrite::{Request, rewrite};

const SHALLOW_NESTING: usize = 200;
const DEEPEST_NESTING: usize = 100_000;
const DEEP_STACK: usize = 1 << 30;
const MAX_PASSES: usize = 10;

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub simplify: bool,
}

fn settle(source: &str, options: Options, limit: usize) -> Result<String, ParseFailure> {
    let request = Request {
        simplify: options.simplify,
        limit,
    };
    let first = rewrite(source, request, Mode::Aligned, false)?;
    if first.text == source {
        return Ok(first.text);
    }
    let mut fingerprint = rewrite::fingerprint(source, request)?;
    let mut before = (Cow::Borrowed(source), first.body);
    let mut current = first.text;
    for _ in 1..MAX_PASSES {
        let next = match rewrite(&current, request, Mode::Aligned, true) {
            Err(ParseFailure::Error(_)) => return Err(FormatError::Unsafe.into()),
            next => next?,
        };
        let is_same = next.fingerprint.as_ref() == Some(&fingerprint)
            && check::same_tokens(
                (&before.0, before.1),
                (&current, next.body),
                options.simplify,
            );
        if !is_same {
            return Err(FormatError::Unsafe.into());
        }
        if next.text == current {
            return Ok(next.text);
        }
        fingerprint = next.fingerprint.unwrap_or(fingerprint);
        before = (Cow::Owned(mem::replace(&mut current, next.text)), next.body);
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
