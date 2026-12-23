//! Component value printing.
//!
//! Ports Prettier's
//! - `print/comma-separated-value-group.js`
//! - `print/parenthesized-value-group.js`
//! - `print/misc.js`
//!
//! onto oxc-css-parser's flat `ComponentValue` streams
//! (which mirror `postcss-values-parser` tokens,
//! commas and solidi appear as `Delimiter` components).

use std::borrow::Cow;

use cow_utils::CowUtils;
use smallvec::SmallVec;

use oxc_allocator::Allocator;
use oxc_css_parser::{
    ast::{
        BracketBlock, Calc, CalcOperatorKind, ComponentValue, Delimiter, DelimiterKind, Dimension,
        Function, FunctionName, ImportantAnnotation, InterpolableIdent, InterpolableStr,
        LessBinaryOperation, LessEscapedStr, LessOperationOperatorKind, LessParenthesizedOperation,
        Number, SassBinaryExpression, SassBinaryOperator, SassBinaryOperatorKind,
        SassInterpolatedIdent, SassInterpolatedIdentElement, SassUnaryOperatorKind, Str, Url,
        UrlValue,
    },
    token::{Token, TokenWithSpan},
};
use oxc_formatter_core::{
    Format, SourceText, arena_cow_str,
    builders::{
        FillBuilder, dedent, empty_line, group, hard_line_break, if_group_breaks, indent,
        soft_block_indent, soft_line_break, soft_line_break_or_space, space, text, token,
    },
    format_args,
    spec::{format_trimmed_number, normalize_string},
    write,
};
use oxc_span::Span;

use crate::{
    CssFormatOptions, CssVariant,
    comments::{self, BlockCommentAfter, FormatCommentBeforeContent, FormatLineCommentSuffix},
    context::CssFormatContext,
    format::to_span,
    print::{
        CssFormatter, block_comment_end, format_with, has_comments_between, is_glued, less,
        operator::operator_gaps,
        pair::{Frame, write_pair},
        scss,
        signed_division::sign_needs_its_space,
        statement,
    },
};

/// Prettier's `printNumber` + `printCssNumber` (trailing `.0` removal included).
/// Normalize a CSS number for printing.
///
/// Thin wrapper over [`format_trimmed_number`] with `keep_one_trailing_decimal_zero = false`,
/// the CSS policy (`x.00000` → `x`, vs JS's `x.0`).
pub(super) fn print_css_number(raw: &str) -> Cow<'_, str> {
    format_trimmed_number(raw, false)
}

/// Prettier's `css-units-list`: lowercase → canonical casing.
///
/// Three units need special casing (`q→Q`, `hz→Hz`, `khz→kHz`);
/// everything else is identity-mapped,
/// so the bulk lives in a `phf` set whose `get_key` hands back the matching `&'static str`.
fn canonical_unit(lowercased: &str) -> Option<&'static str> {
    static IDENTITY_UNITS: phf::Set<&'static str> = phf::phf_set! {
        "cap", "ch", "cm", "cqb", "cqh", "cqi", "cqmax", "cqmin", "cqw",
        "deg", "dpcm", "dpi", "dppx", "dvb", "dvh", "dvi", "dvmax", "dvmin", "dvw",
        "em", "ex", "fr", "grad", "ic", "in", "lh", "lvb", "lvh", "lvi", "lvmax", "lvmin", "lvw",
        "mm", "ms", "pc", "pt", "px", "rad", "rcap", "rch", "rem", "rex", "ric", "rlh",
        "s", "svb", "svh", "svi", "svmax", "svmin", "svw",
        "turn", "vb", "vh", "vi", "vmax", "vmin", "vw", "x",
    };
    match lowercased {
        "q" => Some("Q"),
        "hz" => Some("Hz"),
        "khz" => Some("kHz"),
        _ => IDENTITY_UNITS.get_key(lowercased).copied(),
    }
}

pub(super) fn write_number(number: &Number, f: &mut CssFormatter<'_, '_>) {
    let source = f.context().source_text();
    let raw = source.text_for(&to_span(number.span));
    let printed = print_css_number(raw);
    write!(f, text(arena_cow_str(&printed, f)));
    let is_dot_division = matches!(f.options().variant, CssVariant::Less)
        && raw.ends_with('.')
        && source.as_str().as_bytes().get(number.span.end as usize) == Some(&b'/');
    if is_dot_division {
        write!(f, ".");
    }
}

fn write_dimension<'a>(dimension: &Dimension<'a>, f: &mut CssFormatter<'_, 'a>) {
    write_number(&dimension.value, f);
    print_unit(without_escape_end(to_span(dimension.unit.span), f.context().source_text()), f);
}

fn write_hash<'a>(raw: &'a str, f: &mut CssFormatter<'_, 'a>) {
    write!(f, "#");
    if matches!(raw.len(), 3 | 4 | 6 | 8) && raw.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        let lower = raw.cow_to_ascii_lowercase();
        write!(f, text(arena_cow_str(&lower, f)));
    } else {
        write!(f, text(raw));
    }
}

fn write_token<'a>(tok: &TokenWithSpan<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    let span = to_span(tok.span);
    let bytes = source.as_str().as_bytes();
    let is_word_byte = |at: u32| {
        bytes.get(at as usize).is_some_and(|b| b.is_ascii_alphanumeric() || b"._%".contains(b))
    };
    match &tok.token {
        Token::Number(_) | Token::Dimension(_) | Token::Percentage(_)
            if is_word_byte(tok.span.start.wrapping_sub(1)) || is_word_byte(tok.span.end) =>
        {
            write_verbatim_value(span, f);
        }
        Token::Number(_) => {
            write!(f, text(arena_cow_str(&print_css_number(source.text_for(&span)), f)));
        }
        Token::Dimension(_) => {
            let dimension = tok.dimension(source.as_str()).unwrap();
            write!(f, text(arena_cow_str(&print_css_number(dimension.value.raw), f)));
            let unit_start = span.end - u32::try_from(dimension.unit.raw.len()).unwrap();
            print_unit(without_escape_end(Span::new(unit_start, span.end), source), f);
        }
        Token::Percentage(_) => {
            let percentage = tok.percentage(source.as_str()).unwrap();
            write!(f, text(arena_cow_str(&print_css_number(percentage.value.raw), f)));
            write!(f, "%");
        }
        Token::Hash(_) => write_hash(&source.text_for(&span)[1..], f),
        Token::Str(_) => write_str_raw(source.text_for(&span), f),
        _ => write_verbatim_value(span, f),
    }
}

fn without_escape_end(word: Span, source: SourceText<'_>) -> &str {
    let raw = source.text_for(&word);
    if !raw.as_bytes().last().is_some_and(u8::is_ascii_whitespace) {
        return raw;
    }
    let name = raw.trim_ascii_end();
    let is_hex_escape = name.rfind('\\').is_some_and(|at| {
        name.len() > at + 1 && name.as_bytes()[at + 1..].iter().all(u8::is_ascii_hexdigit)
    });
    let after = &source.as_str()[word.end as usize..];
    if is_hex_escape && ends_escape_by_itself(after) { name } else { raw }
}

fn ends_escape_by_itself(after: &str) -> bool {
    let next = after.trim_ascii_start();
    let is_glued = next.len() == after.len();
    let Some(byte) = next.bytes().next() else { return true };
    match byte {
        b'+' | b'%' => is_glued,
        _ => b";:!,)]{}/*=<>".contains(&byte),
    }
}

/// Prettier's `printUnit`.
fn print_unit<'a>(raw_unit: &'a str, f: &mut CssFormatter<'_, 'a>) {
    let lowered = raw_unit.cow_to_ascii_lowercase();
    if let Some(canonical) = canonical_unit(&lowered) {
        write!(f, token(canonical));
    } else {
        write!(f, text(raw_unit));
    }
}

/// Prettier's `printString`.
/// Re-quote per [`CssFormatOptions::preferred_quote`]
/// unless the content contains quotes that would need extra escaping.
///
/// The actual escape rewrite delegates to [`normalize_string`].
fn print_string<'a>(raw: &'a str, options: &CssFormatOptions, allocator: &'a Allocator) -> &'a str {
    let content = &raw[1..raw.len() - 1];
    let enclosing = options.preferred_quote(content);

    if raw.as_bytes()[0] == enclosing {
        return raw;
    }

    quoted(enclosing, &normalize_string(content, enclosing, true), allocator)
}

/// `content` in `quote`s, in the arena.
pub(super) fn quoted<'a>(quote: u8, content: &str, allocator: &'a Allocator) -> &'a str {
    let quote = if quote == b'"' { "\"" } else { "'" };
    allocator.alloc_concat_strs_array([quote, content, quote])
}

pub(super) fn write_str<'a>(str: &Str<'a>, f: &mut CssFormatter<'_, 'a>) {
    write_str_raw(f.context().source_text().text_for(&to_span(str.span)), f);
}

/// Less `~"..."`: the `~` hugs its re-quoted string (see DIVERGENCES.md#less-escape-hugs-string).
/// Comments after the `~` hug it too, each followed by one space (like Prettier);
/// with a `//` comment, the source after the `~` stays as written.
pub(super) fn write_less_escaped_str<'a>(
    escaped: &LessEscapedStr<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    write!(f, "~");
    let (tilde_end, str_start) = (escaped.span.start + 1, escaped.str.span.start);
    if has_comments_between(tilde_end, str_start, f) {
        let source = f.context().source_text();
        let comments = f.context().comments().take_before(str_start);
        if comments.iter().any(|c| c.inline) {
            write!(f, text(source.slice_range(tilde_end, str_start).trim_start()));
        } else {
            for comment in comments {
                write!(f, [text(source.text_for(&comment.span)), space()]);
            }
        }
    }
    write_str(&escaped.str, f);
}

/// [`write_str`] for a raw quoted-string slice
/// (callers that only hold the source text, no AST node).
pub(super) fn write_str_raw<'a>(raw: &'a str, f: &mut CssFormatter<'_, 'a>) {
    write!(f, text(print_string(raw, f.options(), f.allocator())));
}

/// [`write_str`] for attribute-selector values.
/// Prettier wraps the value in `replaceEndOfLine(..., literallineWithoutBreakParent)`:
/// an escaped literal newline inside the value prints verbatim,
/// but must not force a break in front of the selector.
pub(super) fn write_attribute_str<'a>(str: &Str<'a>, f: &mut CssFormatter<'_, 'a>) {
    let raw = f.context().source_text().text_for(&to_span(str.span));
    write!(f, text(print_string(raw, f.options(), f.allocator())).without_expand_parent());
}

/// Emit a raw source slice with [`adjust_numbers_and_strings`] applied
/// (Prettier's raw selector-text print path:
/// spacing and newlines stay verbatim and nothing ever breaks on line width).
pub(super) fn write_adjusted_verbatim<'a>(raw: &'a str, f: &mut CssFormatter<'_, 'a>) {
    let adjusted = adjust_numbers_and_strings(raw, f.options(), f.allocator());
    write!(f, text(arena_cow_str(&adjusted, f)));
}

/// Prettier's `adjustNumbers(adjustStrings(...))` over a raw source slice:
/// strings re-quote via `printString`,
/// standalone numbers (not glued to a word part) get `printCssNumber` + lowercased/canonical unit;
/// Everything else (whitespace and newlines included) stays verbatim.
/// Used where Prettier prints raw selector text: Less mixin definitions/calls and `when` guards,
/// and a media keyword glued to its parens (`and(...)`).
///
/// NOTE: every caller's slice is a typed node
/// (`LessMixinParameters`, `LessConditions`, `LessMixinCall` args, `MediaInParens`),
/// so splicing the printed `Number` / `Dimension` / `Str` leaves into the verbatim slice is possible
/// and would retire this byte re-scan, with its comment / `url()` / hash skips.
/// However, we keep the scan for now: `oxc-css-parser` has no visitor to collect those leaves.
///
/// TODO: the slice keeps its source `/` spacing (`.m(@a/ 2)`, `when (@a/ 2 > 1)`), unlike a declaration value's
/// symmetric `/` (DIVERGENCES.md#slash-spacing); Prettier prints the slice as written too.
/// Re-spacing `/` here would re-scan bytes it does not own (escapes, detached rulesets, `./`);
/// the leaf-splicing above, printing the typed operations, is what lifts it.
pub(super) fn adjust_numbers_and_strings<'a>(
    raw: &'a str,
    options: &CssFormatOptions,
    allocator: &'a Allocator,
) -> Cow<'a, str> {
    let bytes = raw.as_bytes();
    // Only strings and numbers ever change: most params / guards have neither
    if !bytes.iter().any(|b| matches!(b, b'"' | b'\'') || b.is_ascii_digit()) {
        return Cow::Borrowed(raw);
    }
    let mut out = String::with_capacity(raw.len());
    let mut changed = false;
    let mut i = 0usize;

    let is_word_start = |b: u8| b == b'_' || b.is_ascii_alphabetic() || b >= 0x80;
    let is_word_char = |b: u8| b == b'_' || b == b'-' || b.is_ascii_alphanumeric() || b >= 0x80;
    // `(?:\d*\.\d+|\d+\.?)(?:e[+-]?\d+)?`:
    // returns the end index, or `start` if no number begins here.
    let scan_number = |start: usize| -> usize {
        let mut j = start;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'.' {
            let mut k = j + 1;
            while k < bytes.len() && bytes[k].is_ascii_digit() {
                k += 1;
            }
            // `\d*\.\d+` needs fraction digits; `\d+\.` allows a bare dot.
            if k > j + 1 {
                j = k;
            } else if j > start {
                j += 1;
            } else {
                return start;
            }
        } else if j == start {
            return start;
        }
        // Exponent.
        if j < bytes.len() && (bytes[j] | 0x20) == b'e' {
            let mut k = j + 1;
            if k < bytes.len() && (bytes[k] == b'+' || bytes[k] == b'-') {
                k += 1;
            }
            let digits_start = k;
            while k < bytes.len() && bytes[k].is_ascii_digit() {
                k += 1;
            }
            if k > digits_start {
                j = k;
            }
        }
        j
    };
    let scan_unit = |start: usize| -> usize {
        let mut j = start;
        while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
            j += 1;
        }
        j
    };
    // A run of numbers (+ units) glued to a word part or to each other stays raw,
    // the same rule as `is_word_glued_number`: `a.10.2` / `1.20.3` stay.
    // (Prettier re-reads the glued `.2` as standalone, `a.10.2` -> `a.100.2`, growing every pass)
    let scan_glued_numbers = |mut j: usize| -> usize {
        loop {
            let number_end = scan_number(j);
            if number_end == j {
                return j;
            }
            j = scan_unit(number_end);
        }
    };

    while i < bytes.len() {
        let b = bytes[i];
        // Comments are the user's: always verbatim.
        let comment_end = match (b, bytes.get(i + 1)) {
            (b'/', Some(b'*')) => block_comment_end(raw, i),
            (b'/', Some(b'/')) if options.variant != CssVariant::Css => {
                raw[i..].find('\n').map_or(raw.len(), |end| i + end)
            }
            _ => i,
        };
        if comment_end > i {
            out.push_str(&raw[i..comment_end]);
            i = comment_end;
            continue;
        }
        // Strings: re-quote, never adjust their content as numbers.
        if b == b'"' || b == b'\'' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != b {
                j += if bytes[j] == b'\\' { 2 } else { 1 };
            }
            if j < bytes.len() {
                let string = &raw[i..=j];
                let printed = print_string(string, options, allocator);
                changed |= printed != string;
                out.push_str(printed);
                i = j + 1;
                continue;
            }
            // Unterminated: plain char.
            out.push(b as char);
            i += 1;
            continue;
        }
        // Word part `[$@]?[_a-z-￿][\w-￿-]*`; a number
        // glued to it (plus its unit) is left untouched; a hash `#[\w-]+` (`#1e0`) too.
        let word_start =
            if (b == b'$' || b == b'@') && i + 1 < bytes.len() && is_word_start(bytes[i + 1]) {
                Some(i + 1)
            } else if b == b'#' && i + 1 < bytes.len() && is_word_char(bytes[i + 1]) {
                // A hash token (`#1e0`, a hex color) is a word, never a number: `#1e0` != `#1`
                Some(i + 1)
            } else if is_word_start(b) {
                Some(i)
            } else {
                None
            };
        if let Some(ws) = word_start {
            let mut j = ws;
            while j < bytes.len() && is_word_char(bytes[j]) {
                j += 1;
            }
            // An unquoted `url(...)` is one token: verbatim (`url(img/1.50.png)`)
            let j = if raw[i..j].eq_ignore_ascii_case("url")
                && raw[j..].starts_with('(')
                && !raw[j + 1..].trim_start().starts_with(['"', '\''])
            {
                raw[j..].find(')').map_or(raw.len(), |end| j + end + 1)
            } else {
                scan_glued_numbers(j)
            };
            out.push_str(&raw[i..j]);
            i = j;
            continue;
        }
        // Standalone number (+ optional unit)
        if b.is_ascii_digit() || b == b'.' {
            let number_end = scan_number(i);
            if number_end > i {
                let unit_end = scan_unit(number_end);
                let glued_end = scan_glued_numbers(unit_end);
                if glued_end > unit_end {
                    out.push_str(&raw[i..glued_end]);
                    i = glued_end;
                    continue;
                }
                let number = &raw[i..number_end];
                let is_dot_division = matches!(options.variant, CssVariant::Less)
                    && number.ends_with('.')
                    && bytes.get(number_end) == Some(&b'/');
                if is_dot_division {
                    out.push_str(&print_css_number(number));
                    out.push('.');
                    changed = true;
                    i = number_end;
                    continue;
                }
                let unit = &raw[number_end..unit_end];
                let lowered_unit = unit.cow_to_ascii_lowercase();
                let canonical = canonical_unit(&lowered_unit);
                if unit.is_empty() || lowered_unit == "n" || canonical.is_some() {
                    let printed = print_css_number(number);
                    changed |= matches!(printed, Cow::Owned(_));
                    out.push_str(&printed);
                    if !unit.is_empty() {
                        let printed_unit = canonical.unwrap_or(lowered_unit.as_ref());
                        changed |= printed_unit != unit;
                        out.push_str(printed_unit);
                    }
                } else {
                    out.push_str(&raw[i..unit_end]);
                }
                i = unit_end;
                continue;
            }
        }
        // Plain char (always ASCII here; `is_word_start` claims all `>= 0x80` bytes)
        let ch = raw[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    if changed { Cow::Owned(out) } else { Cow::Borrowed(raw) }
}

/// Re-quotes the OUTER quotes of a raw quoted string per `singleQuote`,
/// keeping the content (e.g. `#{...}` interpolation) verbatim, the comments inside it included.
/// Its leading comments print before it, as [`write_verbatim_value`]'s do.
pub(super) fn write_requoted_verbatim(span: Span, f: &mut CssFormatter<'_, '_>) {
    flush_value_comments(span.start, f);
    claim_comments_in(span, f);
    let raw = f.context().source_text().text_for(&span);
    if raw.len() < 2 || !(raw.starts_with('\'') || raw.starts_with('"')) {
        write!(f, text(raw));
        return;
    }

    let content = &raw[1..raw.len() - 1];
    let outer = raw.as_bytes()[0];
    if !has_unescaped(content, outer) {
        let enclosing = f.options().preferred_quote(content);
        let quotes_its_code = outer != enclosing
            && content.contains(enclosing as char)
            && interpolation_holds_quotes(content);
        if quotes_its_code {
            write!(f, text(raw));
        } else {
            write!(f, text(print_string(raw, f.options(), f.allocator())));
        }
        return;
    }
    // The outer quote re-appearing inside the content splits the string in postcss;
    // every piece gets requoted to the preferred quote.
    let preferred = f.options().quote_style.as_byte();
    let requoted = if outer != preferred && !content.contains(preferred as char) {
        raw.cow_replace(outer as char, f.options().quote_style.as_str())
    } else {
        Cow::Borrowed(raw)
    };
    write!(f, text(f.allocator().alloc_str(&requoted)));
}

fn has_unescaped(content: &str, quote: u8) -> bool {
    let mut escaped = false;
    content.bytes().any(|byte| {
        let found = byte == quote && !escaped;
        escaped = byte == b'\\' && !escaped;
        found
    })
}

/// Whether the quote that opens `raw` closes at its end (`"#{"a"}"`, not `"#{$a}"/"#{$b}"`)
/// with an interpolation in between.
pub(super) fn is_one_interpolated_string(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if !matches!(bytes.first(), Some(b'"' | b'\'')) {
        return false;
    }
    // The open strings (their quote) and interpolations (`{`), innermost last
    let mut open = vec![bytes[0]];
    let mut interpolates = false;
    let mut i = 1;
    while i < bytes.len() {
        let innermost = open[open.len() - 1];
        match bytes[i] {
            b'\\' => i += 1,
            b'#' if bytes.get(i + 1) == Some(&b'{') => {
                interpolates = true;
                open.push(b'{');
                i += 1;
            }
            b'{' if innermost == b'{' => open.push(b'{'),
            b'}' if innermost == b'{' => {
                open.pop();
            }
            quote @ (b'"' | b'\'') if innermost == quote => {
                open.pop();
                if open.is_empty() {
                    return interpolates && i + 1 == bytes.len();
                }
            }
            quote @ (b'"' | b'\'') if innermost == b'{' => open.push(quote),
            _ => {}
        }
        i += 1;
    }
    false
}

fn interpolation_holds_quotes(content: &str) -> bool {
    let bytes = content.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if depth == 0 => i += 1,
            b'#' if bytes.get(i + 1) == Some(&b'{') => {
                depth += 1;
                i += 1;
            }
            b'{' if depth > 0 => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b'"' | b'\'' if depth > 0 => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

fn is_wide_keyword(value: &str) -> bool {
    value.eq_ignore_ascii_case("initial")
        || value.eq_ignore_ascii_case("inherit")
        || value.eq_ignore_ascii_case("unset")
        || value.eq_ignore_ascii_case("revert")
}

pub(super) fn token_depth_delta(token: &Token<'_>) -> i32 {
    match token {
        Token::LParen(_) | Token::LBracket(_) | Token::LBrace(_) => 1,
        Token::RParen(_) | Token::RBracket(_) | Token::RBrace(_) => -1,
        _ => 0,
    }
}

fn is_comma(value: &ComponentValue<'_>) -> bool {
    matches!(value, ComponentValue::Delimiter(Delimiter { kind: DelimiterKind::Comma, .. }))
}

fn is_solidus(value: &ComponentValue<'_>) -> bool {
    matches!(value, ComponentValue::Delimiter(Delimiter { kind: DelimiterKind::Solidus, .. }))
}

/// A `/` of a Less operation or an at-rule keeps the source's choice, made symmetric:
/// tight when glued on both sides, otherwise one space on both sides.
pub(super) fn is_slash_spaced(
    left: oxc_css_parser::pos::Span,
    slash: oxc_css_parser::pos::Span,
    right: oxc_css_parser::pos::Span,
) -> bool {
    !is_glued(left, slash) || !is_glued(slash, right)
}

pub(super) fn splits_glued_slash(
    left: &ComponentValue<'_>,
    right: &ComponentValue<'_>,
    ctx: ValueContext<'_>,
    source: SourceText<'_>,
) -> bool {
    let right = first_operand(right);
    let ends_in_dot = source.text_for(&to_span(left.span())).ends_with('.');
    let is_negated = matches!(right, ComponentValue::LessNegativeValue(_));
    if ends_in_dot
        || is_negated
        || is_interpolated(left)
        || is_interpolated(right)
        || matches!(left, ComponentValue::BracketBlock(_))
        || swallows_slash(left)
    {
        return false;
    }
    if ctx.decl_prop.is_some_and(|prop| prop == "font" || prop.starts_with("--"))
        && is_font_size(left, source)
    {
        return false;
    }
    is_func_like(left)
        || is_less_atword_run(left)
        || is_func_like(right)
        || is_less_atword_run(right)
        || is_slash_swallowing_word(right)
        || matches!(right, ComponentValue::BracketBlock(_))
}

fn first_operand<'b, 'a>(value: &'b ComponentValue<'a>) -> &'b ComponentValue<'a> {
    match value {
        ComponentValue::SassBinaryExpression(binary) => first_operand(&binary.left),
        ComponentValue::LessBinaryOperation(op) => first_operand(&op.left),
        ComponentValue::SassUnaryExpression(unary) => first_operand(&unary.expr),
        _ => value,
    }
}

fn is_interpolated(value: &ComponentValue<'_>) -> bool {
    matches!(
        value,
        ComponentValue::InterpolableIdent(
            InterpolableIdent::SassInterpolated(_)
                | InterpolableIdent::LessInterpolated(_)
                | InterpolableIdent::Placeholder(_)
        ) | ComponentValue::Placeholder(_)
    )
}

fn is_slash_swallowing_word(value: &ComponentValue<'_>) -> bool {
    matches!(
        value,
        ComponentValue::InterpolableIdent(_)
            | ComponentValue::HexColor(_)
            | ComponentValue::SassVariable(_)
            | ComponentValue::SassQualifiedName(_)
            | ComponentValue::PostcssSimpleVar(_)
            | ComponentValue::LessPropertyVariable(_)
    )
}

fn swallows_slash(value: &ComponentValue<'_>) -> bool {
    match value {
        ComponentValue::SassUnaryExpression(unary) => swallows_slash(&unary.expr),
        ComponentValue::SassBinaryExpression(binary) => {
            is_glued_division(binary) && swallows_slash(&binary.left)
        }
        _ => is_slash_swallowing_word(value),
    }
}

const LONGEST_GLUED_WORD: usize = 100;

fn ends_glued_word<'b, 'a: 'b>(before: impl IntoIterator<Item = &'b ComponentValue<'a>>) -> bool {
    before
        .into_iter()
        .take(LONGEST_GLUED_WORD)
        .find_map(|operand| {
            if swallows_slash(operand) {
                Some(true)
            } else {
                (is_func_like(operand) || is_string(operand)).then_some(false)
            }
        })
        .unwrap_or(false)
}

fn is_glued_division(binary: &SassBinaryExpression<'_>) -> bool {
    matches!(binary.op.kind, SassBinaryOperatorKind::Division)
        && !is_slash_spaced(binary.left.span(), binary.op.span, binary.right.span())
}

fn is_less_atword_run(value: &ComponentValue<'_>) -> bool {
    match value {
        ComponentValue::LessNegativeValue(negative) => is_less_atword_run(&negative.value),
        ComponentValue::LessBinaryOperation(op) => {
            !matches!(op.op.kind, LessOperationOperatorKind::Division)
                && is_glued(op.left.span(), op.op.span)
                && is_glued(op.op.span, op.right.span())
                && is_less_atword_run(&op.left)
        }
        ComponentValue::LessVariable(_)
        | ComponentValue::LessVariableVariable(_)
        | ComponentValue::LessNamespaceValue(_) => true,
        _ => false,
    }
}

fn is_font_size(value: &ComponentValue<'_>, source: SourceText<'_>) -> bool {
    match value {
        ComponentValue::Function(func) => {
            let name = function_name_text(func, source);
            name.starts_with("--")
                || ["var", "calc", "min", "max", "clamp"]
                    .iter()
                    .any(|size| name.eq_ignore_ascii_case(size))
        }
        _ => is_number_ish(value),
    }
}

/// [`is_slash_spaced`] for a component list:
/// the separator BEFORE `values[i]` when it or `values[i - 1]` is a slash, `None` otherwise.
fn slash_separator(
    values: &[ComponentValue<'_>],
    i: usize,
    ctx: ValueContext<'_>,
    source: SourceText<'_>,
    is_slash: impl Fn(&ComponentValue<'_>) -> bool,
) -> Option<Separator> {
    let gap = |k: usize| {
        values.get(k).is_some_and(|v| {
            !is_glued(values[k - 1].span(), v.span()) || ends_with_space(&values[k - 1], source)
        })
    };
    let is_in_word = |slash: usize| {
        let before = (1..slash - 1).rev().step_by(2).map_while(|earlier| {
            (is_slash(&values[earlier]) && !gap(earlier) && !gap(earlier + 1))
                .then(|| &values[earlier - 1])
        });
        ends_glued_word(std::iter::once(&values[slash - 1]).chain(before))
    };
    let curr_is_slash = is_slash(&values[i]);
    if !curr_is_slash && !is_slash(&values[i - 1]) {
        return None;
    }
    // A leading `/` makes the stream path-like (`-fb-url(/a/b.png)`): it never spaces
    if is_slash(&values[0]) && (i == 1 || !gap(i)) {
        return Some(Separator::Tight);
    }
    // The slash's own two gaps: `values[i]` is the slash, or the one before it
    let slash = if curr_is_slash { i } else { i - 1 };
    let (before, after) = match (values.get(slash.wrapping_sub(1)), values.get(slash + 1)) {
        (Some(left), Some(right)) if !is_slash(left) && !is_slash(right) => {
            let is_dot_division = ctx.is_less && ends_with(left, '.', source);
            let is_glued_slash = !gap(slash) && !gap(slash + 1);
            if !gap(slash) && (is_font_slash(left, ctx, source) || is_dot_division)
                || is_glued_slash && keeps_word(left, right, source) && is_in_word(slash)
            {
                (false, false)
            } else if is_glued_slash && splits_glued_slash(left, right, ctx, source) {
                (true, true)
            } else {
                operator_gaps(left, "/", right, gap(slash), gap(slash + 1), source)
            }
        }
        // A trailing `/` has no right gap
        _ => {
            let spaced = gap(slash) || gap(slash + 1);
            (spaced, spaced)
        }
    };
    Some(match (curr_is_slash, before, after) {
        (true, false, _) | (false, _, false) => Separator::Tight,
        // A spaced `/` glues to its left operand and breaks after
        (true, true, _) => Separator::Space,
        (false, _, true) => Separator::Line,
    })
}

/// `font: 1em/1.5` and `--size: var(--a)/2`: a `/` glued to its left number stays tight
fn is_font_slash(left: &ComponentValue<'_>, ctx: ValueContext<'_>, source: SourceText<'_>) -> bool {
    ctx.decl_prop.is_some_and(|prop| prop == "font" || prop.starts_with("--"))
        && is_numeric(left, source)
}

fn is_numeric(value: &ComponentValue<'_>, source: SourceText<'_>) -> bool {
    match value {
        ComponentValue::Function(function) => {
            let name = function_name_text(function, source);
            name.starts_with("--")
                || ["var", "calc", "min", "max", "clamp"]
                    .iter()
                    .any(|numeric| name.eq_ignore_ascii_case(numeric))
        }
        ComponentValue::Calc(_) => true,
        _ => is_number_ish(value),
    }
}

fn is_semicolon(value: &ComponentValue<'_>) -> bool {
    matches!(value, ComponentValue::Delimiter(Delimiter { kind: DelimiterKind::Semicolon, .. }))
}

fn is_word_like(value: &ComponentValue<'_>) -> bool {
    matches!(
        value,
        ComponentValue::InterpolableIdent(_)
            | ComponentValue::LessVariable(_)
            | ComponentValue::SassVariable(_)
    )
}

fn is_func_like(value: &ComponentValue<'_>) -> bool {
    matches!(value, ComponentValue::Function(_) | ComponentValue::Url(_))
}

const fn is_comparison(kind: &SassBinaryOperatorKind) -> bool {
    matches!(
        kind,
        SassBinaryOperatorKind::EqualsEquals
            | SassBinaryOperatorKind::ExclamationEquals
            | SassBinaryOperatorKind::GreaterThan
            | SassBinaryOperatorKind::GreaterThanOrEqual
            | SassBinaryOperatorKind::LessThan
            | SassBinaryOperatorKind::LessThanOrEqual
    )
}

pub(super) const fn is_string(value: &ComponentValue<'_>) -> bool {
    matches!(value, ComponentValue::InterpolableStr(_))
}

/// `sandstone.10` / `theme(spacing.2.5)` / `1+1+1+1` / `calc(100%+2px)`:
/// per CSS tokenization the glued `.10` / `+1` / `+2px` are numbers,
/// but postcss lexes the whole contiguous run as ONE word
/// (an xstyled / tailwind-theme token, or plugin-processed pseudo-math).
///
/// Such a number stays glued and prints raw (`Separator::Word`),
/// and so does the number heading the run (`is_glued_number_head`): `1.20.3` stays.
/// `.10` must not normalize to `0.1`, `+1` must not gain a space.
/// Two glued number-ish values can never be valid CSS,
/// so a number-ish neighbor is as sure a word sign as a word-like one.
/// (The raw-slice twin of this rule lives in `adjust_numbers_and_strings`; keep them in sync.)
fn is_word_glued_number(values: &[ComponentValue<'_>], i: usize) -> bool {
    i > 0
        && is_number_or_token(&values[i])
        && (ends_in_word(&values[i - 1])
            || is_number_or_token(&values[i - 1])
            || matches!(raw_token(&values[i - 1]), Some(Token::Ident(_))))
        && is_glued(values[i - 1].span(), values[i].span())
}

/// The last operand of `value` is a word or a number (`$a + 2px-1`, which a glued `.5px` continues).
fn ends_in_word(value: &ComponentValue<'_>) -> bool {
    let last = rightmost_operand(value);
    is_word_like(last) || is_number_ish(last) || matches!(last, ComponentValue::HexColor(_))
}

/// A paren glued to a name that a number starts (`1-fn(2)`, `1-var(--x)`) or to a variable is its call's.
fn is_glued_call(
    prev: &ComponentValue<'_>,
    curr: &ComponentValue<'_>,
    source: SourceText<'_>,
) -> bool {
    source.text_for(&to_span(curr.span())).starts_with('(')
        && match rightmost_operand(prev) {
            ComponentValue::Dimension(dimension) => {
                source.text_for(&to_span(dimension.unit.span)).contains('-')
            }
            ComponentValue::SassVariable(_) | ComponentValue::HexColor(_) => true,
            _ => false,
        }
}

/// A number followed by a glued number: the head of a word run (`1.20` of `1.20.3`).
fn is_glued_number_head(values: &[ComponentValue<'_>], i: usize) -> bool {
    is_number_or_token(&values[i]) && i + 1 < values.len() && is_word_glued_number(values, i + 1)
}

fn is_number_or_token(value: &ComponentValue<'_>) -> bool {
    is_number_ish(value)
        || matches!(
            raw_token(value),
            Some(Token::Number(_) | Token::Dimension(_) | Token::Percentage(_))
        )
}

fn is_glued_hash_head(
    values: &[ComponentValue<'_>],
    i: usize,
    ctx: ValueContext<'_>,
    source: SourceText<'_>,
) -> bool {
    matches!(values[i], ComponentValue::HexColor(_))
        && i + 1 < values.len()
        && matches!(
            separator_between(values, i + 1, ctx, source),
            Separator::Word | Separator::Tight
        )
}

pub(super) fn is_number_ish(value: &ComponentValue<'_>) -> bool {
    matches!(
        value,
        ComponentValue::Number(_) | ComponentValue::Dimension(_) | ComponentValue::Percentage(_)
    )
}

fn is_negative_number(value: &ComponentValue<'_>, source: SourceText<'_>) -> bool {
    is_number_ish(value) && source.text_for(&to_span(value.span())).starts_with('-')
}

fn is_glued_minus(
    prev: &ComponentValue<'_>,
    curr: &ComponentValue<'_>,
    source: SourceText<'_>,
) -> bool {
    let written = source.text_for(&to_span(leftmost_operand(curr).span()));
    written.starts_with('-') && !written.starts_with("--")
        || matches!(curr, ComponentValue::SassParenthesizedExpression(_))
            && matches!(prev, ComponentValue::Dimension(dimension)
                if source.text_for(&to_span(dimension.unit.span)).starts_with('-'))
}

/// The gaps around the `+` that starts a percentage (`$a+50%`), which the parser reads as a sign
fn plus_percentage_gaps(
    prev: &ComponentValue<'_>,
    curr: &ComponentValue<'_>,
    source: SourceText<'_>,
) -> Option<(bool, bool)> {
    let is_plus = matches!(curr, ComponentValue::Percentage(_))
        && source.text_for(&to_span(curr.span())).starts_with('+');
    let before = !is_glued(prev.span(), curr.span());
    is_plus.then(|| operator_gaps(prev, "+", curr, before, false, source))
}

pub(super) fn function_name_text<'a>(func: &Function<'a>, source: SourceText<'a>) -> &'a str {
    match &func.name {
        FunctionName::Ident(InterpolableIdent::Literal(ident)) => {
            source.text_for(&to_span(ident.span))
        }
        _ => "",
    }
}

/// Layout context for a value being printed.
#[derive(Clone, Copy, Default)]
pub(super) struct ValueContext<'a> {
    /// Lowercased property name of the enclosing declaration, if any.
    pub decl_prop: Option<&'a str>,
    /// The value never breaks: `composes` (Prettier's `removeLines`) and
    /// media feature values (Prettier's `media-value` is flat text).
    pub no_break: bool,
    /// SCSS map printed in key position: stays inline (Prettier's `isKey`).
    pub map_key: bool,
    /// A parenthesized COMMA list here breaks one item per line with a trailing comma
    /// (only as a direct map-item value, `isSCSSMapItemNode` needs key-value pairs in the group or its grandparent;
    /// non-comma-list contents never take the break, the comma would change their meaning).
    pub paren_break: bool,
    /// SCSS maps here always break (`$var:` values, function args, map items).
    pub map_break: bool,
    /// Comments before this bound are flushed as wrapped fill items
    /// at the end of the outermost comma group (declaration tail).
    pub tail_bound: Option<u32>,
    /// Inside `url(...)`: colons stay tight (`url(fbglyph:cross-outline)`).
    pub in_url: bool,
    /// Inside function/include arguments
    /// (comment-slot rules differ, and the grid line-structure rule is top-level only, see `is_grid`).
    pub in_args: bool,
    /// A multi-line `raws.between` was printed before the value:
    /// Prettier's printer counts its full width, so the first trailing comment always wraps.
    pub tail_break: bool,
    pub after_line_comment: bool,
    /// Less variable declaration value (`@var: ...`):
    /// Prettier's `shouldPrecededBySoftline` matches `css-decl` ONLY,
    /// so the value fill starts on the colon line and never breaks right after the colon.
    pub no_leading_softline: bool,
    pub sole_interpolation: bool,
    /// SCSS reads `$a +50%` as an addition, plain CSS as two values
    pub adds_percentages: bool,
    pub is_less: bool,
    pub in_list: bool,
}

impl ValueContext<'_> {
    fn is_grid(&self) -> bool {
        // Only the declaration's TOP-LEVEL value gets the grid line-structure treatment;
        // inside function arguments (`repeat()`, `minmax()`, `theme()`) the normal separator rules apply.
        !self.in_args
            && self.decl_prop.is_some_and(|p| p == "grid" || p.starts_with("grid-template"))
    }

    pub(super) fn is_custom_property(&self) -> bool {
        self.decl_prop.is_some_and(|prop| prop.starts_with("--"))
    }
}

/// Splits a flat component stream at top-level commas.
///
/// A raw `Token::Comma` splits too (postcss value-parses raw token streams the same way):
/// a declaration value the typed grammar rejected falls back to raw tokens,
/// and its comma list must still count as a multi-value list
/// (`background-position: 0 0, 0 spacing(tight), ...` breaks one per line).
/// Raw parens keep their inner commas out of the split.
/// Each group is paired with the start offset of the comma that follows it (`None` for the last group):
/// comments between a group and its comma stay BEFORE the comma (`a /* c */, b`),
/// so group printers need the boundary.
/// Inline up to 4 groups: most values have one.
pub(super) fn split_comma_groups<'b, 'a>(
    values: &'b [ComponentValue<'a>],
) -> SmallVec<[(&'b [ComponentValue<'a>], Option<u32>); 4]> {
    let mut groups = SmallVec::new();
    let mut start = 0;
    let mut depth = 0i32;
    for (i, v) in values.iter().enumerate() {
        if let ComponentValue::TokenWithSpan(tok) = v {
            if depth == 0 && matches!(&tok.token, Token::Comma(_)) {
                groups.push((&values[start..i], Some(v.span().start)));
                start = i + 1;
            } else {
                depth += token_depth_delta(&tok.token);
            }
            continue;
        }
        if is_comma(v) {
            groups.push((&values[start..i], Some(v.span().start)));
            start = i + 1;
        }
    }
    // A trailing comma ends the last group instead of leaving an empty one
    if groups.is_empty() || start < values.len() {
        groups.push((&values[start..], None));
    }
    groups
}

/// Mirrors Prettier's top-level declaration value printing
/// (`value-root` -> `value-paren_group` without parens).
pub(super) fn write_declaration_value<'a>(
    values: &[ComponentValue<'a>],
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    // A lone SCSS list/map IS the value (`$var: 1px 2px, 3px;`)
    if values.len() == 1
        && matches!(values[0], ComponentValue::SassList(_) | ComponentValue::SassMap(_))
    {
        scss::write_top_level_value(&values[0], ctx, f);
        return;
    }

    let groups = split_comma_groups(values);

    let keep_trailing_comma = groups.last().is_some_and(|(_, comma)| comma.is_some())
        && (ctx.is_custom_property() || !matches!(f.options().variant, CssVariant::Scss));

    if groups.len() == 1 {
        // Flattened to a single comma group
        write_last_comma_group(groups[0], keep_trailing_comma, ctx, f);
        return;
    }

    // Multiple comma groups:
    // `shouldBreakList` forces one per line when any group has multiple elements
    // (a real `value-comma_group` survives flattening, comments count as members)
    // and the property is not a custom property.
    let value_start = values[0].span().start;
    let value_end = values[values.len() - 1].span().end;
    let has_comments =
        f.context().comments().iter_before(value_end).any(|c| c.span.start >= value_start);
    let force_hard_line = !ctx.is_custom_property()
        && (groups
            .iter()
            .enumerate()
            .any(|(position, (g, _))| comma_group_is_multi(g, position, f))
            || has_comments);

    write_value_groups(&groups, ctx, force_hard_line, keep_trailing_comma, f);
}

fn write_last_comma_group<'a>(
    (values, comma): (&[ComponentValue<'a>], Option<u32>),
    keep_comma: bool,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    if !keep_comma {
        write_comma_group(values, ctx, f);
        return;
    }
    let tail_bound = ctx.tail_bound.and(comma);
    write_comma_group(values, ValueContext { tail_bound, ..ctx }, f);
    write_group_comma(comma, f);
    if let Some(bound) = ctx.tail_bound {
        flush_trailing_value_comments(bound, f);
    }
}

pub(super) fn comma_group_is_multi(
    group: &[ComponentValue<'_>],
    position: usize,
    f: &CssFormatter<'_, '_>,
) -> bool {
    let source = f.context().source_text();
    let variant = f.options().variant;
    (group.len() > 1 && !is_one_word_group(group, source, variant))
        || group.first().is_some_and(|value| is_multi_part(value, source, variant))
        || (position > 0 && group.first().is_some_and(|value| starts_with_sign(value, source)))
}

fn is_multi_part(value: &ComponentValue<'_>, source: SourceText<'_>, variant: CssVariant) -> bool {
    match value {
        ComponentValue::LessEscapedStr(_)
        | ComponentValue::LessNegativeValue(_)
        | ComponentValue::LessVariableVariable(_)
        | ComponentValue::InterpolableIdent(InterpolableIdent::SassInterpolated(_))
        | ComponentValue::Function(Function {
            name: FunctionName::Ident(InterpolableIdent::SassInterpolated(_)),
            ..
        }) => true,
        ComponentValue::SassBinaryExpression(_) | ComponentValue::LessBinaryOperation(_) => {
            !is_one_word(source.text_for(&to_span(value.span())), variant)
        }
        ComponentValue::SassUnaryExpression(unary) => {
            matches!(unary.op.kind, SassUnaryOperatorKind::Not)
                || is_multi_part(&unary.expr, source, variant)
        }
        _ => false,
    }
}

fn is_one_word_group(
    group: &[ComponentValue<'_>],
    source: SourceText<'_>,
    variant: CssVariant,
) -> bool {
    let is_glued_group = || group.windows(2).all(|pair| is_glued(pair[0].span(), pair[1].span()));
    let text = || {
        let end = group[group.len() - 1].span().end;
        source.slice_range(group[0].span().start, end)
    };
    let separators =
        || (1..group.len()).map(|i| base_separator(group, i, ValueContext::default(), source));
    (is_glued_group()
        && is_one_word(text(), variant)
        && separators().all(|separator| matches!(separator, Separator::Tight | Separator::Word)))
        || separators().all(|separator| separator == Separator::Word)
}

pub(super) fn is_one_word(text: &str, variant: CssVariant) -> bool {
    let is_less = matches!(variant, CssVariant::Less);
    let bytes = text.as_bytes();
    let name = text.trim_start_matches('-');
    let starts_word = |byte: u8| {
        byte.is_ascii_alphabetic() || !byte.is_ascii() || matches!(byte, b'_' | b'$' | b'#' | b'\\')
    };
    let is_less_variable = is_less && bytes.first() == Some(&b'@');
    if !is_less_variable && !name.bytes().next().is_some_and(starts_word) {
        return false;
    }
    let mut depth = 0_u32;
    for (at, &byte) in bytes.iter().enumerate() {
        match byte {
            b'(' if is_less_variable => return false,
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && at + 1 < bytes.len() {
                    return false;
                }
            }
            _ if depth > 0 => {}
            b'"' | b'\'' | b',' | b'`' => return false,
            b'%' if bytes.get(at + 1) == Some(&b'(') => return false,
            b'#' if bytes.get(at + 1) == Some(&b'{') => return false,
            b'@' if is_less && at > 0 => return false,
            b'/' if is_less_variable => return false,
            b'+' | b'*' if !is_less_variable => return false,
            _ if byte.is_ascii_whitespace() => return false,
            _ => {}
        }
    }
    true
}

fn starts_with_sign(value: &ComponentValue<'_>, source: SourceText<'_>) -> bool {
    let text = source.text_for(&to_span(value.span()));
    text.starts_with('-') && !text.starts_with("--")
}

/// A group's separator comma:
/// a block comment between the group and its comma stays before the comma (`a /* c */, b`),
/// a `//` there leads the next group, or rides past the comma when none follows.
pub(super) fn write_group_comma(comma_start: Option<u32>, f: &mut CssFormatter<'_, '_>) {
    let Some(comma) = comma_start else {
        write!(f, ",");
        return;
    };
    let source = f.context().source_text();
    let mut line_comment_deferred = false;
    while let Some(comment) = f.context().comments().peek()
        && comment.span.end <= comma
    {
        if comment.inline && is_followed_by_list_item(comma + 1, source) {
            break;
        }
        f.context().comments().take_before(comment.span.end);
        if comment.inline {
            write!(f, FormatLineCommentSuffix::new(comment).with_leading_space());
            line_comment_deferred = true;
            break;
        }
        write!(f, space());
        comments::write_comment_text(comment, f);
    }
    write!(f, ",");
    flush_line_comment_after_comma(comma, f);
    if line_comment_deferred {
        write!(f, hard_line_break());
    }
}

/// A `//` on the line of the comma just written (`a, // c`, `a, /* b */ // c`) stays on that line,
/// FORMATTER_POLICY's best-effort "comment position kept"; the block comments glued before it on that line come along.
/// Prettier's CSS moves them below as the next element's leading comments instead
/// (its other printers keep them, and so do the other formatter crates), see DIVERGENCES.md#line-comment-after-comma.
pub(super) fn flush_line_comment_after_comma(comma_start: u32, f: &mut CssFormatter<'_, '_>) {
    let comma_end = comma_start + 1;
    let source = f.context().source_text();
    let run_end = line_comment_run_end(comma_end, f.context().comments().iter_remaining(), source);
    if let Some(run_end) = run_end
        && !is_followed_by_list_item(run_end, source)
    {
        flush_same_line_comments(comma_end, run_end, f);
    }
}

fn is_followed_by_list_item(position: u32, source: SourceText<'_>) -> bool {
    let rest = source.as_str().as_bytes();
    let mut i = position as usize;
    while i < rest.len() {
        match rest[i] {
            b' ' | b'\t' | b'\n' | b'\r' => i += 1,
            b'/' if rest.get(i + 1) == Some(&b'/') => {
                while i < rest.len() && rest[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if rest.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < rest.len() && !(rest[i] == b'*' && rest[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            }
            b')' | b']' | b'}' | b';' => return false,
            _ => return true,
        }
    }
    false
}

/// Emits the comments glued right after `prev_end` (only spaces/tabs between, up to `upper_bound`)
/// as ` /* c */` / ` // c`, stopping after a `//` (it ends the line).
/// Unlike [`flush_same_line_comments`] a comment further along the line, past other tokens, stays pending.
pub(super) fn flush_glued_comments(prev_end: u32, upper_bound: u32, f: &mut CssFormatter<'_, '_>) {
    flush_trailing_comments_while(prev_end, upper_bound, f, |prev_end, comment, source| {
        source.all_bytes_match(prev_end, comment.span.start, |b| matches!(b, b' ' | b'\t'))
    });
}

/// A word with the comments around it: own-line ones before it lead it (`flush_value_comments`),
/// the run glued after it trails it (`flush_glued_comments`, bounded by `upper_bound`).
/// The shape of every structured prelude word (`@import` parts, `@media` words, `@supports` terms, ...).
pub(super) fn write_with_comments<'a>(
    span: Span,
    upper_bound: u32,
    f: &mut CssFormatter<'_, 'a>,
    write: impl FnOnce(&mut CssFormatter<'_, 'a>),
) {
    flush_value_comments(span.start, f);
    write(f);
    flush_glued_comments(span.end, upper_bound, f);
}

/// Emits pending comments before `upper_bound` as ` /* c */` / ` // c` while `keep` accepts them
/// (`prev_end` is the previous comment's end from the second one on), stopping after a `//`.
fn flush_trailing_comments_while(
    mut prev_end: u32,
    upper_bound: u32,
    f: &mut CssFormatter<'_, '_>,
    keep: impl Fn(u32, comments::CssComment, SourceText<'_>) -> bool,
) {
    let source = f.context().source_text();
    while let Some(comment) = f.context().comments().peek() {
        if comment.span.start < prev_end
            || comment.span.end > upper_bound
            || !keep(prev_end, comment, source)
        {
            return;
        }
        f.context().comments().take_before(comment.span.end);
        write!(f, [space(), FormatCommentBeforeContent::new(comment, BlockCommentAfter::None)]);
        if comment.inline {
            return;
        }
        prev_end = comment.span.end;
    }
}

/// Comments between a prelude ending at `prelude_end` and its `{` at `block_start`:
/// block comments stay before the `{`, a `//` ends its line and keeps its own when it had one.
/// Either way the caller's space before `{` is safe: the printer drops it at the start of a line.
pub(super) fn write_comments_before_block(
    prelude_end: u32,
    block_start: u32,
    f: &mut CssFormatter<'_, '_>,
) {
    let source = f.context().source_text();
    let pending = f.context().comments().take_before(block_start);
    // One inside the prelude is a missed claim there, printed after the tokens it preceded
    debug_assert!(
        pending.iter().all(|c| c.span.start >= prelude_end),
        "unclaimed prelude comment moved before the block: {:?}",
        pending.iter().map(|c| source.text_for(&c.span)).collect::<Vec<_>>()
    );
    for &comment in pending {
        if comment.inline && comment_is_own_line(comment, source) {
            write!(f, hard_line_break());
        } else {
            write!(f, space());
        }
        write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
    }
}

/// End of the comment run glued right after `prev_end` (only spaces/tabs between) that ends in a `//`;
/// `None` when no `//` is glued there (a lone block comment leads the next element instead).
/// `comments` are the pending comments in source order.
pub(super) fn line_comment_run_end(
    prev_end: u32,
    comments: impl Iterator<Item = comments::CssComment>,
    source: SourceText<'_>,
) -> Option<u32> {
    let mut prev_end = prev_end;
    for comment in comments {
        if comment.span.start < prev_end
            || !source.all_bytes_match(prev_end, comment.span.start, |b| matches!(b, b' ' | b'\t'))
        {
            return None;
        }
        if comment.inline {
            return Some(comment.span.end);
        }
        prev_end = comment.span.end;
    }
    None
}

/// Top-level comma-group list layout, shared between flat component streams and SCSS comma lists.
/// Each group comes paired with the start of its trailing comma (see [`split_comma_groups`] / [`write_group_comma`]).
/// `keep_trailing_comma`: the last group's comma is written too (see [`scss::is_single_item_list`]).
pub(super) fn write_value_groups<'a>(
    groups: &[(&[ComponentValue<'a>], Option<u32>)],
    ctx: ValueContext<'a>,
    force_hard_line: bool,
    keep_trailing_comma: bool,
    f: &mut CssFormatter<'_, 'a>,
) {
    let ctx = ValueContext { in_list: groups.len() > 1, ..ctx };
    // A single comma group never forces (it isn't a list)
    let force_hard_line = force_hard_line && groups.len() > 1;
    let group_ctx = |is_last: bool, comma: Option<u32>| {
        let tail_bound = match ctx.tail_bound {
            Some(_) if keep_trailing_comma => comma,
            bound => bound,
        };
        ValueContext { tail_bound: tail_bound.filter(|_| is_last), ..ctx }
    };
    if force_hard_line {
        let body = format_with(|f: &mut CssFormatter<'_, 'a>| {
            write!(f, hard_line_break());
            for (i, &(group_values, comma)) in groups.iter().enumerate() {
                if i > 0 {
                    write!(f, hard_line_break());
                }
                let is_last = i + 1 == groups.len();
                // The declaration tail belongs to the LAST group only
                let gctx = group_ctx(is_last, comma);
                // Comments between groups lead the group they precede
                // (a `//` on the previous comma's line already went with the comma, see `write_group_comma`);
                // own-line ones keep their line.
                let lead: &'a [comments::CssComment] = group_values
                    .first()
                    .map_or(&[], |first| f.context().comments().take_before(first.span().start));
                if lead.is_empty() {
                    write_signed_comma_group(group_values, i > 0, gctx, f);
                } else if i == 0 {
                    let source = f.context().source_text();
                    for &comment in lead {
                        let own_line = comment_is_own_line(comment, source);
                        let block_after = if own_line {
                            BlockCommentAfter::HardLine
                        } else {
                            BlockCommentAfter::Space
                        };
                        write!(f, FormatCommentBeforeContent::new(comment, block_after));
                    }
                    write_comma_group(group_values, gctx, f);
                } else {
                    write_led_comma_group(Frame::default(), lead, group_values, gctx, f);
                }
                if !is_last || keep_trailing_comma {
                    write_group_comma(comma, f);
                }
                if is_last && let Some(bound) = ctx.tail_bound {
                    flush_trailing_value_comments(bound, f);
                }
            }
        });
        write!(f, indent(&body));
    } else {
        let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            if !ctx.no_leading_softline {
                write!(f, soft_line_break());
            }
            let mut filler = f.fill();
            for (i, &(group_values, comma)) in groups.iter().enumerate() {
                let is_last = i + 1 == groups.len();
                // The declaration tail belongs to the LAST group only
                let gctx = group_ctx(is_last, comma);
                let content = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    write_signed_comma_group(group_values, i > 0, gctx, f);
                    if !is_last || keep_trailing_comma {
                        write_group_comma(comma, f);
                    }
                    if is_last && let Some(bound) = ctx.tail_bound {
                        flush_trailing_value_comments(bound, f);
                    }
                });
                filler.entry(&soft_line_break_or_space(), &content);
            }
            filler.finish();
        });
        write!(f, indent(&group(&body)));
    }
}

/// `true` when only whitespace including a newline precedes the comment.
pub(super) use comments::comment_is_own_line;

/// Comments between the last element and its closing `)`: `a /* c */)`.
/// A `//` ends its line and forces the group open, so `)` lands on the next one.
/// `after_content == false` (`[ /* c */ ]`): the comments ARE the body, nothing to space them off.
pub(super) fn write_paren_tail_comments(
    tail: &[comments::CssComment],
    after_content: bool,
    f: &mut CssFormatter<'_, '_>,
) {
    for (i, &comment) in tail.iter().enumerate() {
        if i > 0 && !tail[i - 1].inline || i == 0 && after_content {
            write!(f, space());
        }
        write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
    }
}

/// Drains the comments before `r_paren` and writes them per [`write_paren_tail_comments`].
pub(super) fn flush_paren_tail_comments(
    r_paren: u32,
    after_content: bool,
    f: &mut CssFormatter<'_, '_>,
) {
    let tail = f.context().comments().take_before(r_paren);
    write_paren_tail_comments(tail, after_content, f);
}

/// `[a, b]` is a Sass list like `(a, b)`: same construct, same output
/// (Prettier prints the brackets as words of the OUTER comma list, see DIVERGENCES.md#bracket-list-layout).
fn write_bracket_block<'a>(
    bracket: &BracketBlock<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let groups = split_comma_groups(bracket.value);
    let r_bracket = bracket.span().end.saturating_sub(1);
    // `[1,]` is a COMMA list, `[1]` a space list (dart-sass `list.separator`):
    // the source comma is the value, like `(1,)` (see `scss::is_single_item_list`).
    // A multi-element list drops it: the separator is comma either way.
    let keep_trailing_comma = groups.len() == 1;
    // Comments before `]` are the tail's; nothing past the bracket belongs inside.
    let inner_ctx = ValueContext { paren_break: false, tail_bound: None, ..ctx };
    // Grid values never break (Prettier keeps them on one line, see `grid_did_break`):
    // a line name stays `[top-end]` however long the declaration.
    let flat = ctx.no_break || ctx.is_grid();
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        for (i, &(group, comma)) in groups.iter().enumerate() {
            if i > 0 {
                if flat {
                    write!(f, " ");
                } else {
                    write!(f, soft_line_break_or_space());
                }
            }
            write_comma_group(group, inner_ctx, f);
            if i + 1 < groups.len() || (keep_trailing_comma && comma.is_some()) {
                write_group_comma(comma, f);
            }
        }
        let tail: &'a [comments::CssComment] = f.context().comments().take_before(r_bracket);
        // A trailing `//` ends its own line, so `]` stays out of it even with no group to expand here.
        write_paren_tail_comments(tail, !bracket.value.is_empty(), f);
    });
    if flat {
        write!(f, ["[", body, "]"]);
    } else {
        write!(
            f,
            group(&format_args!(
                "[",
                indent(&format_args!(soft_line_break(), body)),
                soft_line_break(),
                "]"
            ))
        );
    }
}

/// A raw source token that owns its leading comments (`/* c */ $param`, `/* c */ ==`).
pub(super) fn write_text_with_leading_comments(span: Span, f: &mut CssFormatter<'_, '_>) {
    flush_value_comments(span.start, f);
    let source = f.context().source_text();
    write!(f, text(source.text_for(&span)));
}

/// A value printed verbatim from source (raw custom-property text, `progid:`, ...):
/// its leading comments are flushed as usual,
/// and the ones inside the slice are claimed so the terminator-tail pass does not print them again.
pub(super) fn write_verbatim_value(span: Span, f: &mut CssFormatter<'_, '_>) {
    flush_value_comments(span.start, f);
    write_verbatim(span, f);
}

/// `span` printed as its source text, the comments inside it with it ([`claim_comments_in`]).
pub(super) fn write_verbatim(span: Span, f: &mut CssFormatter<'_, '_>) {
    let source = f.context().source_text();
    write!(f, text(source.text_for(&span)));
    claim_comments_in(span, f);
}

/// Claims the comments inside `span`, just written as its source text (`#{/* c */ $x}`), so they print once.
/// The leads before it are the caller's: one still pending here is a missed claim there, and would be lost.
pub(super) fn claim_comments_in(span: Span, f: &CssFormatter<'_, '_>) {
    let claimed = f.context().comments().take_before(span.end);
    debug_assert!(
        claimed.iter().all(|c| c.span.start >= span.start),
        "unclaimed lead comment taken by a verbatim slice: {:?}",
        claimed.iter().map(|c| f.context().source_text().text_for(&c.span)).collect::<Vec<_>>()
    );
}

/// Emits pending comments that precede `upper_bound` inline
/// (`//` comments force a break after themselves and expand the parent).
/// Returns true when the last emitted comment was a `//` comment.
pub(super) fn flush_value_comments(upper_bound: u32, f: &mut CssFormatter<'_, '_>) -> bool {
    let mut last_inline = false;
    for &comment in f.context().comments().take_before(upper_bound) {
        write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::Space));
        last_inline = comment.inline;
    }
    last_inline
}

/// Emits pending comments that sit on the same line as the just-printed
/// content ending at `prev_end` (` // c` / ` /* c */`), up to `upper_bound`.
/// Container tails pass their own end as the bound,
/// so a same-line comment belonging to a FOLLOWING statement is never pulled inside.
pub(super) fn flush_same_line_comments(
    prev_end: u32,
    upper_bound: u32,
    f: &mut CssFormatter<'_, '_>,
) {
    flush_trailing_comments_while(prev_end, upper_bound, f, |_, c, source| {
        !comment_is_own_line(c, source)
    });
}

/// Emits pending comments before `upper_bound` as ` /* c */` suffixes
/// (used after the last value component, before `;` / `!important`).
pub(super) fn flush_trailing_value_comments(upper_bound: u32, f: &mut CssFormatter<'_, '_>) {
    for &comment in f.context().comments().take_before(upper_bound) {
        write!(f, " ");
        write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
    }
}

/// The `:` after a name or a key (a property, a variable, a parameter, a map key, a keyword argument, a media feature):
/// the comments before it stay there (`k /* c */: v`).
pub(super) fn write_colon(colon_start: u32, f: &mut CssFormatter<'_, '_>) {
    flush_trailing_value_comments(colon_start, f);
    write!(f, ":");
}

/// `!important`, normalized (`!  IMPORTANT` too).
/// It is a unit (FORMATTER_POLICY's unit rule): a comment between `!` and the keyword prints after it,
/// as a comment trailing the value does (` /* c */` before the `;`, DIVERGENCES.md#important-comment-run).
/// Comments BEFORE the `!` are the caller's (a trailing flush, or the value list's separator).
pub(super) fn write_important_annotation(
    important: &ImportantAnnotation<'_>,
    f: &mut CssFormatter<'_, '_>,
) {
    write!(f, "!important");
    if f.context().comments().peek().is_some_and(|c| c.span.start >= important.span.start) {
        flush_trailing_value_comments(important.ident.span.start, f);
    }
}

/// A trailing `!important` (declaration, Less mixin call):
/// the comments before it, then ` !important`.
pub(super) fn write_trailing_important(
    important: &ImportantAnnotation<'_>,
    f: &mut CssFormatter<'_, '_>,
) {
    if f.context().comments().peek().is_none_or(|c| c.span.end > important.span.start) {
        write!(f, space());
        write_important_annotation(important, f);
        return;
    }
    // `!important` follows them: content, so their source line breaks hold (`BlockCommentAfter::Space`),
    // one level in like a value's continuation
    let content = format_with(move |f: &mut CssFormatter<'_, '_>| {
        write!(f, space());
        flush_value_comments(important.span.start, f);
        write!(f, space());
        write_important_annotation(important, f);
    });
    write!(f, indent(&content));
}

/// A value that is exactly one sass interpolation (`--p: #{fn(...)};`).
/// Prettier's value parser splits `#{` into multiple fill chunks,
/// and a fill chunk's fit ignores the rest of the line (`;`, trailing comments).
/// Unlike a bare func (`calc`), whose group fit counts them.
/// `write_comma_group` routes this shape through a fill entry for the chunk-isolated fit,
/// and `write_declaration` exempts it from tail-comment counting.
pub(super) fn is_single_sass_interpolation(values: &[ComponentValue<'_>]) -> bool {
    values.len() == 1
        && matches!(
            values[0],
            ComponentValue::InterpolableIdent(InterpolableIdent::SassInterpolated(_))
        )
}

/// One bare element of a comma list (`/* c */ 1,`).
/// Leading comments belong to the element and flush BEFORE any group/indent it opens
/// (same reason as the head flush in [`write_comma_group`]);
/// a bare scalar has no comma group of its own to do this.
pub(super) fn write_list_element<'a>(
    el: &ComponentValue<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    flush_value_comments(el.span().start, f);
    let sole_interpolation = is_single_sass_interpolation(std::slice::from_ref(el));
    write_component_value(el, ValueContext { sole_interpolation, ..ctx }, f);
}

enum ValueFill<'fmt, 'buf, 'a> {
    Fill(FillBuilder<'fmt, 'buf, 'a, CssFormatContext<'a>>),
    Lines { f: &'fmt mut CssFormatter<'buf, 'a>, empty: bool },
}

impl<'fmt, 'buf, 'a> ValueFill<'fmt, 'buf, 'a> {
    fn new(f: &'fmt mut CssFormatter<'buf, 'a>) -> Self {
        if f.context().in_control_directive().get() {
            Self::Lines { f, empty: true }
        } else {
            Self::Fill(f.fill())
        }
    }

    fn entry(
        &mut self,
        separator: &dyn Format<'a, CssFormatContext<'a>>,
        entry: &dyn Format<'a, CssFormatContext<'a>>,
    ) -> &mut Self {
        match self {
            Self::Fill(fill) => {
                fill.entry(separator, entry);
            }
            Self::Lines { f, empty } => {
                if !std::mem::replace(empty, false) {
                    separator.fmt(f);
                }
                entry.fmt(f);
            }
        }
        self
    }

    fn finish(&mut self) {
        if let Self::Fill(fill) = self {
            fill.finish();
        }
    }
}

pub(super) fn is_signed_function(value: &ComponentValue<'_>, source: SourceText<'_>) -> bool {
    matches!(value, ComponentValue::Function(_)) && starts_with_sign(value, source)
}

fn write_signed_comma_group<'a>(
    values: &[ComponentValue<'a>],
    after_separator: bool,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    if after_separator
        && let [value] = values
        && is_signed_function(value, source)
    {
        write!(
            f,
            indent(&format_with(|f: &mut CssFormatter<'_, 'a>| write_comma_group(values, ctx, f)))
        );
    } else {
        write_comma_group(values, ctx, f);
    }
}

/// Mirrors Prettier's `printCommaSeparatedValueGroup`.
/// Joins components with `line`, except for pairs that must stay tight.
pub(super) fn write_comma_group<'a>(
    values: &[ComponentValue<'a>],
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    if values.is_empty() {
        return;
    }
    // Comments leading the FIRST value flush at this level, before any group/indent opens:
    // `//` comment's forced hardline inside `indent(&body)` would drop the value one level deeper
    // and break the fill run after it.
    if ctx.in_args || ctx.is_custom_property() {
        let lead = f.context().comments().take_before(values[0].span().start);
        if !lead.is_empty() {
            write_led_comma_group(Frame::default(), lead, values, ctx, f);
            return;
        }
    }
    flush_value_comments(values[0].span().start, f);
    // Prettier's `flattenGroups`:
    // a single-element comma group collapses to the element itself (no extra group/indent level).
    if values.len() == 1 && ctx.tail_bound.is_none() {
        // EXCEPT a sass interpolation:
        // route through a fill entry to get the chunk-isolated fit (see `is_single_sass_interpolation`).
        if is_single_sass_interpolation(values) {
            let value = &values[0];
            let content = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                write_component_value(value, ValueContext { sole_interpolation: true, ..ctx }, f);
            });
            let mut filler = f.fill();
            filler.entry(&soft_line_break_or_space(), &content);
            filler.finish();
        } else {
            write_component_value(&values[0], ctx, f);
        }
        return;
    }
    // A single value WITH a tail bound routes through the fill below
    // so its trailing comments wrap.
    write_led_comma_group(Frame::default(), &[], values, ctx, f);
}

fn comments_between(
    comments: &[comments::CssComment],
    start: u32,
    end: u32,
) -> &[comments::CssComment] {
    let from = comments.partition_point(|c| c.span.start < start);
    let to = comments.partition_point(|c| c.span.end <= end);
    &comments[from..to.max(from)]
}

pub(super) fn write_led_comma_group<'a>(
    frame: Frame<'_, 'a>,
    lead: &'a [comments::CssComment],
    values: &[ComponentValue<'a>],
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    let scss = matches!(f.options().variant, CssVariant::Scss);
    let is_less = matches!(f.options().variant, CssVariant::Less);
    let ctx = ValueContext { adds_percentages: scss, is_less, ..ctx };
    let upper_bound = values[values.len() - 1].span().end;
    // Grid values that break across source lines start on their own line
    // (Prettier's `didBreak` + `parts.unshift(hardline)`),
    // but a break after an inline comment doesn't count
    // (the comment-hardline branch runs before the grid check in Prettier)
    let grid_comments: Vec<comments::CssComment> = if ctx.is_grid() {
        f.context().comments().iter_before(upper_bound).copied().collect()
    } else {
        Vec::new()
    };
    let grid_did_break = ctx.is_grid()
        && (1..values.len()).any(|i| {
            let start = values[i].span().start;
            let prev_end = values[i - 1].span().end;
            let mut node = (prev_end, false);
            comments_between(&grid_comments, prev_end, start)
                .iter()
                .map(|c| (c.span.start, c.span.end, c.inline))
                .chain([(start, start, false)])
                .any(|(next_start, next_end, inline)| {
                    let (prev_end, after_inline) = std::mem::replace(&mut node, (next_end, inline));
                    !after_inline && source.bytes_contain(prev_end, next_start, b'\n')
                })
                && !matches!(
                    base_separator(values, i, ctx, source),
                    Separator::Tight | Separator::Word
                )
        })
        || ctx.is_grid()
            && ctx.tail_bound.is_some_and(|bound| {
                f.context().comments().iter_before(bound).any(|&c| {
                    !c.inline && c.span.start >= upper_bound && comment_is_own_line(c, source)
                })
            });
    let follows_line_comment = ctx.after_line_comment;
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        if grid_did_break {
            if follows_line_comment {
                write!(f, empty_line());
            } else {
                write!(f, hard_line_break());
            }
        }
        // Snapshot of pending comments inside the value
        // (for separator decisions; consumption happens inside the entries).
        let pending: Vec<comments::CssComment> =
            f.context().comments().iter_before(upper_bound).copied().collect();
        let tail_bound = ctx.tail_bound;
        let ctx = ValueContext { tail_bound: None, ..ctx };
        let tail_comments: Vec<comments::CssComment> = tail_bound.map_or_default(|bound| {
            f.context()
                .comments()
                .iter_before(bound)
                .filter(|c| c.span.start >= upper_bound)
                .copied()
                .collect()
        });
        let in_at_rule = f.context().in_at_rule().get();
        let separator_after = |position: usize| LeadSeparator {
            comment: lead[position],
            in_at_rule,
            next_width: lead.get(position + 1).map_or_else(
                || {
                    let end = values[run_end(values, 0, ctx, source) - 1].span().end;
                    end - values[0].span().start
                },
                |next| next.span.end - next.span.start,
            ),
        };
        let mut filler = ValueFill::new(f);
        for (position, &comment) in lead.iter().enumerate() {
            let content = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                if position == 0 {
                    frame.write_head(f);
                }
                comments::write_comment_text(comment, f);
            });
            if position == 0 {
                filler.entry(&soft_line_break(), &content);
            } else {
                filler.entry(&separator_after(position - 1), &content);
            }
        }
        let mut i = 0;
        while i < values.len() {
            // Separator between the previous component and this one
            // (ignored by the fill builder for the first entry).
            let mut sep =
                if i == 0 { Separator::Line } else { separator_between(values, i, ctx, source) };
            let gap_start = if i == 0 { values[0].span().start } else { values[i - 1].span().end };
            let gap_comments = comments_between(&pending, gap_start, values[i].span().start);
            let previous_comment = gap_comments.last().filter(|c| !c.inline);
            if let Some(comment) = previous_comment
                && sep == Separator::Hard
                && !source.bytes_contain(comment.span.end, values[i].span().start, b'\n')
            {
                sep = Separator::Line;
            }
            let mut after_line_comment = false;
            // An inline comment trailing the PREVIOUS run forces a break
            if i > 0 {
                if gap_comments.iter().any(|c| c.inline) {
                    sep = Separator::Hard;
                    after_line_comment = ctx.in_args || ctx.in_list;
                } else if ctx.is_grid()
                    && let Some(comment) = gap_comments.last()
                {
                    sep = grid_separator(comment.span.end, values[i].span().start, source);
                }
            }
            let run_end = run_end(values, i, ctx, source);
            let run_start = i;
            let run = &values[i..run_end];
            let start = values[i].span().start;
            let run_end_pos = values[run_end - 1].span().end;
            let is_last_run = run_end == values.len();
            if let [ComponentValue::SassBinaryExpression(binary)] = run
                && values.len() > 1
                && (i > 0 || lead.is_empty())
                && !matches!(sep, Separator::Space)
                && comments_between(
                    &pending,
                    gap_start,
                    values.get(run_end).map_or(run_end_pos, |v| v.span().start),
                )
                .is_empty()
            {
                let separator = format_with(move |f: &mut CssFormatter<'_, 'a>| match sep {
                    Separator::Hard => write!(f, hard_line_break()),
                    _ if ctx.no_break => write!(f, space()),
                    _ => write!(f, soft_line_break_or_space()),
                });
                let head = if i == 0 { frame } else { Frame::default() };
                fill_sass_binary(&mut filler, Some(&separator), head, binary, ctx, source, scss);
                i = run_end;
                continue;
            }
            let content = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                if run_start == 0 && lead.is_empty() {
                    frame.write_head(f);
                }
                flush_value_comments(start, f);
                for (j, v) in run.iter().enumerate() {
                    let sep =
                        (j > 0).then(|| separator_between(values, run_start + j, ctx, source));
                    // `space()`, not text: a comment after it may break the line (`BlockCommentAfter::Space`)
                    if sep == Some(Separator::Space) {
                        write!(f, space());
                    }
                    let is_word_continuation = sep == Some(Separator::Word);
                    // A comment inside the run stays where it is (`1px /* c */ / 2`), never past the next member;
                    // a pair kept tight regardless of its gap still spaces around it (`if($a, 1 /* c */ ; 2)`)
                    if j > 0
                        && f.context()
                            .comments()
                            .peek()
                            .is_some_and(|c| c.span.end <= v.span().start)
                    {
                        // A prefix token hugs it, as it hugs an element (AGENTS.md "Comment placement")
                        let prev = &run[j - 1];
                        if !is_raw_opener(prev) && !is_glued_less_keyword_minus(prev, source) {
                            write!(f, space());
                        }
                        flush_value_comments(v.span().start, f);
                    }
                    // A word continuation or a glued number head prints raw, not normalized
                    // (`sandstone.10`, `[0.50]`, `1.20.3` must survive as-is).
                    if is_word_continuation
                        || is_glued_number_head(values, run_start + j)
                        || is_glued_hash_head(values, run_start + j, ctx, source)
                    {
                        write_verbatim(to_span(v.span()), f);
                        continue;
                    }
                    if ctx.adds_percentages
                        && run_start + j > 0
                        && let ComponentValue::Percentage(percentage) = v
                        && let Some((_, true)) =
                            plus_percentage_gaps(&values[run_start + j - 1], v, source)
                    {
                        let raw = source.text_for(&to_span(percentage.value.span));
                        write!(f, ["+", space()]);
                        write!(f, text(arena_cow_str(&print_css_number(&raw[1..]), f)));
                        write!(f, "%");
                        continue;
                    }
                    write_component_value(v, ctx, f);
                }
                // Same-line `//` comments stay attached to this entry
                // (a separate entry would break with the expanded group).
                if !is_last_run {
                    let next_start = values[run_end].span().start;
                    while let Some(comment) = f.context().comments().peek() {
                        if !comment.inline
                            || comment.span.start < run_end_pos
                            || comment.span.end > next_start
                            || ctx.is_grid() && comment_is_own_line(comment, source)
                        {
                            break;
                        }
                        f.context().comments().take_before(comment.span.end);
                        write!(f, " ");
                        write!(
                            f,
                            FormatCommentBeforeContent::new(comment, BlockCommentAfter::None)
                        );
                    }
                }
            });
            match sep {
                _ if i == 0 && !lead.is_empty() => {
                    filler.entry(&separator_after(lead.len() - 1), &content);
                }
                Separator::Hard if after_line_comment => {
                    filler.entry(&dedent(&hard_line_break()), &content);
                }
                Separator::Hard => {
                    filler.entry(&hard_line_break(), &content);
                }
                _ if ctx.no_break => {
                    filler.entry(&space(), &content);
                }
                Separator::SoftBreak => {
                    filler.entry(&soft_line_break(), &content);
                }
                _ => {
                    filler.entry(&soft_line_break_or_space(), &content);
                }
            }
            // Block comments between runs become their own fill items, own-line ones included:
            // keeping those own-line would freeze a previously wrapped layout (= not idempotent).
            if !is_last_run {
                let next_start = values[run_end].span().start;
                let mut prev_end = run_end_pos;
                for &comment in
                    comments_between(&pending, run_end_pos, next_start).iter().filter(|c| !c.inline)
                {
                    let entry = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                        if f.context().comments().peek().is_some_and(|c| c.span == comment.span) {
                            f.context().comments().take_before(comment.span.end);
                            write!(
                                f,
                                FormatCommentBeforeContent::new(comment, BlockCommentAfter::Space)
                            );
                        }
                    });
                    let sep = if ctx.is_grid() {
                        grid_separator(prev_end, comment.span.start, source)
                    } else if ctx.no_break {
                        Separator::Space
                    } else {
                        Separator::Line
                    };
                    prev_end = comment.span.end;
                    match sep {
                        Separator::Hard => filler.entry(&hard_line_break(), &entry),
                        Separator::Space => filler.entry(&space(), &entry),
                        _ => filler.entry(&soft_line_break_or_space(), &entry),
                    };
                }
            }
            i = run_end;
        }
        for flag in frame.flag_entries() {
            filler.entry(&soft_line_break_or_space(), &flag);
        }
        // Declaration-tail comments wrap as fill items
        for (k, &comment) in tail_comments.iter().enumerate() {
            let entry = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                f.context().comments().take_before(comment.span.end);
                write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
            });
            if k == 0 && ctx.tail_break && !ctx.is_grid()
                || ctx.is_grid() && !comment.inline && comment_is_own_line(comment, source)
            {
                filler.entry(&hard_line_break(), &entry);
            } else {
                filler.entry(&soft_line_break_or_space(), &entry);
            }
        }
        filler.finish();
    });
    write!(f, group(&indent(&body)));
}

struct LeadSeparator {
    comment: comments::CssComment,
    in_at_rule: bool,
    next_width: u32,
}

impl<'a> Format<'a, CssFormatContext<'a>> for LeadSeparator {
    fn fmt(&self, f: &mut CssFormatter<'_, 'a>) {
        let width = self.comment.span.end - self.comment.span.start + 1 + self.next_width;
        let is_multiline =
            f.context().source_text().text_for(&self.comment.span).contains(['\n', '\r']);
        if self.comment.inline {
            write!(f, dedent(&hard_line_break()));
        } else if is_multiline && width <= u32::from(f.options().line_width.value()) {
            write!(f, space());
        } else if self.in_at_rule {
            write!(f, soft_line_break_or_space());
        } else {
            write!(f, dedent(&soft_line_break_or_space()));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Separator {
    /// No separator (components merged into one run).
    Tight,
    /// `Tight`, AND the right component prints raw from source:
    /// the pair continues ONE postcss word (`sandstone.10`, `foo[0.50]`).
    Word,
    /// Plain space, no break opportunity (word before a math operator).
    Space,
    /// Breakable, no space when flat (placeholder glued to a paren group).
    SoftBreak,
    /// Breakable space.
    Line,
    /// Forced line break (grid rows).
    Hard,
}

/// Math-operator-ish raw token (`+`, `-`, `*`, `%`, `/`) parsed as a fallback token.
fn math_op_token(value: &ComponentValue<'_>) -> bool {
    if let ComponentValue::TokenWithSpan(token) = value {
        matches!(
            &token.token,
            Token::Plus(_)
                | Token::Minus(_)
                | Token::Asterisk(_)
                | Token::Percent(_)
                | Token::Solidus(_)
        )
    } else {
        false
    }
}

fn raw_token<'b, 'a>(value: &'b ComponentValue<'a>) -> Option<&'b Token<'a>> {
    if let ComponentValue::TokenWithSpan(token) = value { Some(&token.token) } else { None }
}

// The gaps beside a `+` / `-` that dart-sass and less.js read: they take a `+` / `-` after whitespace,
// glued to what follows, as a sign, and anything else as an operator, a comment counting as no whitespace
// (AGENTS.md "Comment gaps"). A printer keeping either reading checks these.

/// A lone `-` that oxc-css-parser reads as a Less keyword, not an operator or a sign (`1 -"t"`).
fn is_less_keyword_minus(value: &ComponentValue<'_>, source: SourceText<'_>) -> bool {
    matches!(
        value,
        ComponentValue::InterpolableIdent(InterpolableIdent::Literal(id))
            if source.text_for(&to_span(id.span)) == "-"
    )
}

/// A Less keyword `-` glued to a comment after it (`1 -/* c */ 2`).
/// less.js reads a `-` with a space before it and none after it as no operator, a comment counting as no space,
/// so the glue is the value's: `1 -/* c */ 2` stays as written, never `1 - /* c */ 2` (`-1`).
fn is_glued_less_keyword_minus(value: &ComponentValue<'_>, source: SourceText<'_>) -> bool {
    is_less_keyword_minus(value, source)
        && source.as_bytes()[value.span().end as usize..].starts_with(b"/*")
}

/// Whether the `+` / `-` at `op`, after an operand ending at `operand_end`, is glued to a comment before it
/// (`1/* c */-2`): a gap before it, but no whitespace right before it.
/// dart-sass and less.js read it as an operator (AGENTS.md "Comment gaps").
pub(super) fn is_sign_glued_after_comment(
    operand_end: u32,
    op: Span,
    source: SourceText<'_>,
) -> bool {
    operand_end != op.start
        && !source.as_bytes()[op.start as usize - 1].is_ascii_whitespace()
        && matches!(source.text_for(&op), "+" | "-")
}

/// A raw opener token, which hugs what follows it (`(a`, `(/* c */ a`).
fn is_raw_opener(value: &ComponentValue<'_>) -> bool {
    matches!(raw_token(value), Some(Token::LBrace(_) | Token::LParen(_) | Token::LBracket(_)))
}

/// The end of the run starting at `values[start]`: tight / non-breaking-space components merge into one fill entry.
fn run_end(
    values: &[ComponentValue<'_>],
    start: usize,
    ctx: ValueContext<'_>,
    source: SourceText<'_>,
) -> usize {
    (start + 1..values.len())
        .find(|&i| {
            !matches!(
                separator_between(values, i, ctx, source),
                Separator::Tight | Separator::Word | Separator::Space
            )
        })
        .unwrap_or(values.len())
}

/// Decides the separator BEFORE `values[i]` (i >= 1).
fn separator_between(
    values: &[ComponentValue<'_>],
    i: usize,
    ctx: ValueContext<'_>,
    source: SourceText<'_>,
) -> Separator {
    let sep = base_separator(values, i, ctx, source);
    // Grid: preserve source line structure:
    // Prettier emits a hardline where the source breaks and a PLAIN SPACE otherwise
    // (never re-wraps a single-line grid value, however long).
    // Only LAYOUT outcomes are overridden:
    // a glued pair (`Tight`/`Word`) is part of ONE postcss word (`sandstone.10`, `1fr/2fr`)
    // and survives verbatim in grid values too, grid never splits what other properties keep glued.
    if ctx.is_grid() && matches!(sep, Separator::Line | Separator::Space) {
        return grid_separator(values[i - 1].span().end, values[i].span().start, source);
    }
    sep
}

fn grid_separator(prev_end: u32, start: u32, source: SourceText<'_>) -> Separator {
    if source.bytes_contain(prev_end, start, b'\n') { Separator::Hard } else { Separator::Space }
}

/// The separator rules WITHOUT the grid line-structure override (`separator_between` applies that on top).
fn base_separator(
    values: &[ComponentValue<'_>],
    i: usize,
    ctx: ValueContext<'_>,
    source: SourceText<'_>,
) -> Separator {
    let prev = &values[i - 1];
    let curr = &values[i];
    // `hasEmptyRawBefore(iNextNode)`
    let gap_empty = is_glued(prev.span(), curr.span());
    if ctx.adds_percentages
        && let Some((before, _)) = plus_percentage_gaps(prev, curr, source)
    {
        return if before { Separator::Space } else { Separator::Tight };
    }
    if let Some(sep) = slash_separator(values, i, ctx, source, is_solidus) {
        return sep;
    }
    if matches!(prev, ComponentValue::LessBinaryOperation(op) if is_comma(&op.right)) {
        return Separator::Line;
    }

    // Less lookups: `@var [@result]` loses the gap (`var [@lookup]` rule).
    // A `[...]` continues a lookup chain only when the chain HEAD is a Less value (`@config[@key][@key2]`);
    // bracket runs without one are NOT lookups (CSS grid line names: `[row1-end]` newline `[row2-start]` stays two values).
    if matches!(curr, ComponentValue::BracketBlock(_))
        && values[..i]
            .iter()
            .rev()
            .find(|v| !matches!(v, ComponentValue::BracketBlock(_)))
            .is_some_and(|head| {
                matches!(
                    head,
                    ComponentValue::LessVariable(_)
                        | ComponentValue::LessNamespaceValue(_)
                        | ComponentValue::LessMixinCall(_)
                )
            })
    {
        return Separator::Tight;
    }

    // A source-glued `[...]` is part of ONE postcss word
    // (`theme(fontSize.af-md[0])`, `foo[0]bar`, `10px[0]`): keep the glue and print verbatim;
    // a source gap (`af-md [0]`) keeps two words.
    // Less lookup chains never reach here (the rule above wins),
    // so their brackets still print structurally.
    // NOTE: Prettier re-splits SOME glued neighbors (`var(--x)[0]` -> `var(--x) [0]`,
    // a word-lexing artifact of `[` not extending a word across `)`);
    // one gap-based rule never adds a space the source doesn't have.
    if gap_empty
        && (matches!(curr, ComponentValue::BracketBlock(_))
            || matches!(prev, ComponentValue::BracketBlock(_)))
    {
        return Separator::Word;
    }

    // Raw token punctuation:
    // `:` hugs left and spaces right, braces hug their contents (custom-property JSON-ish values).
    {
        // SCSS `if(...)` separates branches with `;` parsed as a `Delimiter`
        // (not a raw `Token::Semicolon`); like every `;` it hugs the value on its left,
        // dropping any source space before it (Prettier #19384).
        if is_semicolon(curr) || is_comma(curr) {
            return Separator::Tight;
        }
        if matches!(
            raw_token(curr),
            Some(
                Token::Colon(_)
                    | Token::RBrace(_)
                    | Token::Comma(_)
                    | Token::RParen(_)
                    | Token::RBracket(_)
                    | Token::Semicolon(_)
            )
        ) || is_raw_opener(prev)
        {
            return Separator::Tight;
        }
        if matches!(raw_token(prev), Some(Token::Colon(_) | Token::Comma(_))) {
            // No space after `:` inside `url(...)`
            if ctx.in_url && matches!(raw_token(prev), Some(Token::Colon(_))) {
                return Separator::Tight;
            }
            return Separator::Space;
        }
        // `*` is never glued (Prettier excludes multiplication from the tight rules),
        // except Tailwind's `ident-*` pattern.
        if matches!(raw_token(curr), Some(Token::Asterisk(_)))
            || matches!(raw_token(prev), Some(Token::Asterisk(_)))
        {
            if gap_empty && is_wildcard(prev, curr.span().end, source) {
                return Separator::Tight;
            }
            return Separator::Line;
        }
        // Token-level division: the same rule as the typed `/`
        if let Some(sep) = slash_separator(values, i, ctx, source, |v| {
            matches!(raw_token(v), Some(Token::Solidus(_)))
        }) {
            return sep;
        }
    }

    // Prettier: an at-word placeholder glued to a paren group gets a `softline`
    // (`${fn}(30px)` may break BEFORE the parens, keeping the paren group intact on the next line).
    if gap_empty
        && matches!(prev, ComponentValue::Placeholder(_))
        && matches!(
            curr,
            ComponentValue::SassParenthesizedExpression(_) | ComponentValue::SassMap(_)
        )
    {
        return Separator::SoftBreak;
    }

    // Raw token fallbacks (postcss-values would have produced operator/word tokens):
    // keep gap-free neighbors tight (`10em+12em`, `-fb-url(/a/b)`).
    // So does the Less keyword `-` (`1 -"t"`, `1-`): a space after it would make it an operator,
    // and a comment glued after it is no space to less.js (`1 -/* c */ 2`)
    // A `%` the parser reads as a word of its own ends the number before it (`1px-10%<$x`)
    if (gap_empty
        && (matches!(raw_token(leftmost_operand(curr)), Some(Token::Percent(_)))
            || matches!(prev, ComponentValue::TokenWithSpan(_) | ComponentValue::Placeholder(_))
            || matches!(curr, ComponentValue::TokenWithSpan(_) | ComponentValue::Placeholder(_))
            || matches!(prev, ComponentValue::Delimiter(_))
            || matches!(curr, ComponentValue::Delimiter(_))
            || is_less_keyword_minus(prev, source)
            || is_less_keyword_minus(curr, source)))
        || is_glued_less_keyword_minus(prev, source)
    {
        return Separator::Tight;
    }

    if gap_empty && continues_word(prev, curr) {
        return if is_plain_word(curr) { Separator::Word } else { Separator::Tight };
    }

    // A word-glued number is part of ONE postcss word (`sandstone.10`); see `is_word_glued_number`.
    if gap_empty && is_word_glued_number(values, i) {
        return Separator::Word;
    }

    if gap_empty && is_glued_call(prev, curr, source) {
        return Separator::Tight;
    }
    let is_variable_apart = matches!(curr, ComponentValue::LessVariable(_))
        && !(i > 1 && computes(&values[i - 2]) && values[i - 2].span().end == prev.span().start)
        && !(matches!(prev, ComponentValue::HexColor(_))
            && source.text_for(&to_span(prev.span())).ends_with("--"));
    if gap_empty
        && ends_with(prev, '-', source)
        && !is_variable_apart
        && !matches!(curr, ComponentValue::InterpolableStr(_))
    {
        return Separator::Word;
    }
    if gap_empty && starts_with_glued_sign(prev, curr, ctx, source) {
        return Separator::Tight;
    }

    // postcss-values lexes `1#{$var}` as ONE word:
    // a neighbor glued to an interpolated ident stays glued.
    {
        let interpolated = |v: &ComponentValue<'_>| {
            matches!(
                v,
                ComponentValue::InterpolableIdent(
                    InterpolableIdent::SassInterpolated(_) | InterpolableIdent::LessInterpolated(_),
                )
            )
        };
        if gap_empty && (interpolated(prev) || interpolated(curr)) {
            return Separator::Tight;
        }
    }

    // Math operators with surrounding spaces:
    // `a + b` keeps the space before the operator non-breaking and breaks after it
    // (Prettier's `isNextMathOperator` merge).
    if gap_empty && is_glued_minus(prev, curr, source) {
        return Separator::Tight;
    }
    if math_op_token(curr)
        || is_negative_number(curr, source)
        || ((is_word_like(curr) || is_func_like(curr)) && starts_with_sign(curr, source))
    {
        return Separator::Space;
    }

    Separator::Line
}

fn is_plain_word(value: &ComponentValue<'_>) -> bool {
    is_number_ish(value)
        || matches!(
            value,
            ComponentValue::InterpolableIdent(InterpolableIdent::Literal(_))
                | ComponentValue::HexColor(_)
                | ComponentValue::LessPercentKeyword(_)
                | ComponentValue::LessPropertyVariable(_)
                | ComponentValue::LessVariable(_)
                | ComponentValue::PostcssSimpleVar(_)
                | ComponentValue::SassParentSelector(_)
                | ComponentValue::SassVariable(_)
        )
}

fn continues_word(prev: &ComponentValue<'_>, curr: &ComponentValue<'_>) -> bool {
    let is_dollar_variable = |value: &ComponentValue<'_>| {
        matches!(
            value,
            ComponentValue::SassVariable(_)
                | ComponentValue::PostcssSimpleVar(_)
                | ComponentValue::LessPropertyVariable(_)
        )
    };
    let is_word_part = is_number_ish(prev)
        || is_dollar_variable(prev)
        || matches!(
            prev,
            ComponentValue::InterpolableIdent(InterpolableIdent::Literal(_))
                | ComponentValue::HexColor(_)
        );
    let is_percent =
        |value: &ComponentValue<'_>| matches!(value, ComponentValue::LessPercentKeyword(_));
    let extends_word = is_dollar_variable(curr)
        || matches!(curr, ComponentValue::HexColor(_) | ComponentValue::SassParentSelector(_));
    (is_word_part && (extends_word || is_percent(curr)))
        || is_percent(prev)
        || (matches!(prev, ComponentValue::Percentage(_)) && is_word_like(curr))
        || (is_dollar_variable(prev)
            && matches!(
                curr,
                ComponentValue::SassParenthesizedExpression(_)
                    | ComponentValue::LessParenthesizedOperation(_)
            ))
}

/// Less reads a glued `--` as an operation (`(@a)--1px`), SCSS reads it alike with a space before it.
fn starts_with_glued_sign(
    prev: &ComponentValue<'_>,
    value: &ComponentValue<'_>,
    ctx: ValueContext<'_>,
    source: SourceText<'_>,
) -> bool {
    let text = source.text_for(&to_span(value.span()));
    text.starts_with(['-', '+']) && (ctx.is_less && computes(prev) || !text.starts_with("--"))
}

fn keeps_word(
    left: &ComponentValue<'_>,
    right: &ComponentValue<'_>,
    source: SourceText<'_>,
) -> bool {
    !ends_with(left, '}', source) && !is_string(right)
}

fn ends_with_space(value: &ComponentValue<'_>, source: SourceText<'_>) -> bool {
    source.text_for(&to_span(value.span())).ends_with(|c: char| c.is_ascii_whitespace())
}

fn computes(value: &ComponentValue<'_>) -> bool {
    !matches!(rightmost_operand(value), ComponentValue::InterpolableStr(_) | ComponentValue::Url(_))
}

fn ends_with(value: &ComponentValue<'_>, end: char, source: SourceText<'_>) -> bool {
    source.text_for(&to_span(value.span())).ends_with(end)
}

fn is_wildcard(value: &ComponentValue<'_>, asterisk_end: u32, source: SourceText<'_>) -> bool {
    let ends_word = source.as_bytes()[asterisk_end as usize..]
        .first()
        .is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b',' | b')' | b'/' | b';'));
    let is_name = matches!(raw_token(value), Some(Token::Ident(_)))
        || matches!(value, ComponentValue::InterpolableIdent(_));
    ends_word && is_name && ends_with(value, '-', source)
}

/// Dispatch a single component value.
/// Leading comments are the CALLER's job (`write_list_element` / `write_comma_group`):
/// flushing here would land a `//` hardline inside the group/indent an arm opens.
pub(super) fn write_component_value<'a>(
    value: &ComponentValue<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    match value {
        ComponentValue::Delimiter(delimiter) => match delimiter.kind {
            DelimiterKind::Comma => write!(f, ","),
            DelimiterKind::Solidus => write!(f, "/"),
            DelimiterKind::Semicolon => write!(f, ";"),
        },
        ComponentValue::Number(number) => write_number(number, f),
        ComponentValue::Dimension(dimension) => write_dimension(dimension, f),
        ComponentValue::Percentage(percentage) => {
            write_number(&percentage.value, f);
            write!(f, "%");
        }
        ComponentValue::Ratio(ratio) => {
            let before = !is_glued(ratio.numerator.span, ratio.solidus_span);
            let after = !is_glued(ratio.solidus_span, ratio.denominator.span);
            write_number(&ratio.numerator, f);
            if before {
                write!(f, space());
            }
            // A comment between the parts stays there
            flush_value_comments(ratio.solidus_span.start, f);
            write!(f, "/");
            if after {
                write!(f, space());
            }
            flush_value_comments(ratio.denominator.span.start, f);
            write_number(&ratio.denominator, f);
        }
        ComponentValue::HexColor(hex) => {
            write_hash(&source.text_for(&to_span(hex.span))[1..], f);
        }
        ComponentValue::TokenWithSpan(tok) => write_token(tok, f),
        ComponentValue::InterpolableIdent(InterpolableIdent::Literal(ident)) => {
            let raw = without_escape_end(to_span(ident.span), source);
            if is_wide_keyword(raw) {
                let lower = raw.cow_to_ascii_lowercase();
                write!(f, text(arena_cow_str(&lower, f)));
            } else {
                write!(f, text(raw));
            }
        }
        ComponentValue::InterpolableIdent(InterpolableIdent::SassInterpolated(interp)) => {
            // Prettier's value parser splits `#{fn(...)}` into
            // multiple fill chunks wrapped in the value's `group(indent(fill))`.
            // So a breaking call inside the interpolation carries ONE extra indent level.
            // ```
            // --prop: #{fn(
            //     $args,
            //     $args2,
            //   )};
            // ```
            // `args` +2 and `)}` +1, both relative to the property.
            let indented = ctx.sole_interpolation && !interpolates_several_values(interp);
            let ctx = ValueContext { sole_interpolation: false, ..ctx };
            let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                write_sass_interpolated_ident(interp, ctx, f);
            });
            if indented {
                write!(f, indent(&body));
            } else {
                write!(f, body);
            }
        }
        ComponentValue::InterpolableStr(InterpolableStr::Literal(str)) => {
            write_str(str, f);
        }
        ComponentValue::InterpolableStr(istr) => write_requoted_verbatim(to_span(istr.span()), f),
        ComponentValue::Function(func) => write_function(func, ctx, f),
        ComponentValue::Calc(calc) => write_calc(calc, ctx, f),
        ComponentValue::CalcParenthesized(paren) => {
            write_parenthesized(&paren.expr, paren.span.end - 1, ctx, f);
        }
        ComponentValue::SassMap(map) => scss::write_sass_map(map, ctx, f),
        ComponentValue::SassList(list) => scss::write_sass_list(list, ctx, f),
        ComponentValue::SassParenthesizedExpression(paren) => {
            // `$var: ((a, b), (c, d))` / map item values: one item per line.
            // ONLY a comma-separated list takes this break:
            // the trailing comma is a semantic no-op there and NOWHERE else.
            //
            // NOTE: `(x,)` is a single-element list in Sass,
            // so adding it to `($a + $b)` / `(a b)` / `(-$a)` changes the value
            // and `2 * ($a + $b,)` fails to compile.
            // (Prettier does all of these; #19091 exempted single-node scalars only)
            //
            // The reverse also holds: `("a",)` keeps its comma regardless of `trailing_commas`
            // (see `is_single_item_list`; prettier#19928 preserves it too).
            let comma_list = match &*paren.expr {
                ComponentValue::SassList(list) if list.comma_spans.is_some() => Some(list),
                _ => None,
            };
            let keep_trailing_comma = comma_list.is_some_and(scss::is_single_item_list);
            // A single-item list of ONE component value (`k: ("a",)`, `k: ((1 2),)`, `k: (fn(1),)`)
            // is not a map item and stays flat (`isSCSSMapItemNode`'s "parenthesized scalar" exit):
            // only a multi-token item (`k: (1 2,)`, `k: ($a + $b,)`) is a `value-comma_group` there.
            let single_scalar_item = keep_trailing_comma
                && comma_list.is_some_and(|list| {
                    !matches!(
                        list.elements[0],
                        ComponentValue::SassList(_) | ComponentValue::SassBinaryExpression(_)
                    )
                });
            let inner_ctx = ValueContext { paren_break: false, ..ctx };
            let trailing = f.options().allow_trailing_comma();
            let r_paren = paren.span().end.saturating_sub(1);
            if ctx.paren_break
                && !single_scalar_item
                && let Some(list) = comma_list
            {
                // Comma-list map-item values always break (`isSCSSMapItemNode`),
                // with a trailing comma per option.
                let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    write!(f, hard_line_break());
                    for (i, el) in list.elements.iter().enumerate() {
                        if i > 0 {
                            write!(f, hard_line_break());
                        }
                        write_list_element(el, inner_ctx, f);
                        let is_last = i + 1 == list.elements.len();
                        if !is_last || keep_trailing_comma {
                            write_group_comma(scss::list_comma_start(list, i), f);
                        }
                    }
                    if keep_trailing_comma {
                        flush_paren_tail_comments(r_paren, /* after_content */ true, f);
                    } else {
                        let comma = scss::list_comma_start(list, list.elements.len() - 1);
                        scss::write_broken_tail(comma, r_paren, /* outermost */ false, f);
                    }
                });
                write!(f, group(&format_args!("(", indent(&body), hard_line_break(), ")")));
                return;
            }
            if ctx.no_break && comma_list.is_none() {
                write_parenthesized(&paren.expr, r_paren, inner_ctx, f);
                return;
            }
            let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                write!(f, soft_line_break());
                // A comma list directly inside parens shares the paren's
                // indent (no nested group level).
                if let Some(list) = comma_list {
                    for (i, el) in list.elements.iter().enumerate() {
                        if i > 0 {
                            write!(f, soft_line_break_or_space());
                        }
                        write_list_element(el, inner_ctx, f);
                        let is_last = i + 1 == list.elements.len();
                        if !is_last || keep_trailing_comma {
                            write_group_comma(scss::list_comma_start(list, i), f);
                        } else if trailing && ctx.map_key {
                            // `ctx.paren_break` cannot be set here,
                            // a comma list with it takes the hard-break branch above.
                            write!(f, if_group_breaks(&text(",")));
                        }
                    }
                } else {
                    write_list_element(&paren.expr, inner_ctx, f);
                }
                flush_paren_tail_comments(r_paren, /* after_content */ true, f);
            });
            write!(
                f,
                group(&format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    write!(f, "(");
                    write!(f, indent(&body));
                    write!(f, soft_line_break());
                    write!(f, ")");
                }))
            );
        }
        ComponentValue::SassUnaryExpression(unary) => {
            let keyword_not = matches!(unary.op.kind, SassUnaryOperatorKind::Not);
            match unary.op.kind {
                SassUnaryOperatorKind::Plus => write!(f, "+"),
                SassUnaryOperatorKind::Minus => write!(f, "-"),
                SassUnaryOperatorKind::Not => write!(f, "not"),
            }
            if keyword_not && !calls_not(unary.op.span, &unary.expr, source) {
                write!(f, " ");
            }
            // Prettier glues a unary `+`/`-` to its operand even across a source gap
            // (`- ( $x / 2 )` → `-($x / 2)`, `- 2deg` → `-2deg`).
            // EXCEPT before a function call, where the gap is preserved (`- pow(2, 2)` stays spaced).
            // `not` already wrote its space.
            // A comment leading the operand glues to the operator, as after any prefix token
            // (`- /* c */ pow(2, 2)` -> `-/* c */ pow(2, 2)`): the comment already parts the two
            let expr_start = unary.expr.span().start;
            let gap = f.context().source_text().slice_range(unary.op.span.end, expr_start);
            if !keyword_not
                && (is_func_like(&unary.expr) || sign_needs_its_space(unary, f.context()))
                && !gap.is_empty()
                && gap.trim_ascii().is_empty()
            {
                write!(f, " ");
            }
            // A `//` there breaks the line: the operand continues one level in, as an operation's
            // continuation does (DIVERGENCES.md#line-comment-continuation-indent)
            if f.context().comments().iter_before(expr_start).any(|c| c.inline) {
                let operand = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    flush_value_comments(expr_start, f);
                    write_component_value(&unary.expr, ctx, f);
                });
                write!(f, indent(&operand));
            } else {
                flush_value_comments(expr_start, f);
                write_component_value(&unary.expr, ctx, f);
            }
        }
        ComponentValue::SassBinaryExpression(binary) => {
            write_sass_binary(Frame::default(), binary, ctx, f);
        }
        ComponentValue::SassKeywordArgument(kw) => {
            let name = text(source.text_for(&to_span(kw.name.span())));
            write_pair(&name, kw.colon_span.start, &kw.value, &[], ctx, f);
        }
        ComponentValue::SassNestingDeclaration(nesting) => {
            statement::write_block(&nesting.block, f);
        }
        ComponentValue::SassArbitraryArgument(arg) => {
            write_component_value(&arg.value, ctx, f);
            write!(f, "...");
        }
        ComponentValue::Url(url) => write_url(url, f),
        // Less lookups / nth bracket blocks: `[...]` hugs its contents
        ComponentValue::BracketBlock(bracket) => write_bracket_block(bracket, ctx, f),
        ComponentValue::UnicodeRange(range) => {
            let span = to_span(range.span());
            write!(f, text(source.text_for(&span)));
        }
        ComponentValue::LessEscapedStr(escaped) => write_less_escaped_str(escaped, f),
        // Less arithmetic: a flat operator fill (break after the operator), mirroring Prettier.
        // Safe to restructure because `oxc-css-parser` only ASTs a whitespace-followed
        // `+`/`-` as a binary operator (see `write_less_binary_operation`).
        ComponentValue::LessBinaryOperation(op) => write_less_binary_operation(op, ctx, f),
        ComponentValue::LessParenthesizedOperation(paren) => {
            write_parenthesized(&paren.operation, paren.span.end - 1, ctx, f);
        }
        // A css-in-js placeholder becomes a typed marker the host replaces with `${expr}`
        ComponentValue::Placeholder(placeholder) => {
            super::write_placeholder(placeholder, f);
        }
        // postcss-simple-vars `$name` reference (Css mode with the opt-in)
        ComponentValue::PostcssSimpleVar(variable) => {
            super::postcss_simple_vars::write_postcss_simple_var(variable, f);
        }
        // A mid-value or variable-value `!important` (the trailing one of a declaration is `Declaration::important`)
        ComponentValue::ImportantAnnotation(important) => write_important_annotation(important, f),
        // Everything else (Sass/Less constructs, interpolations, token fallbacks):
        // print the source verbatim until ported structurally.
        _ => {
            if less::write_less_component_value(value, f) {
                return;
            }
            // The slice holds any comment inside the node; claim it so no later flush repeats it
            write_verbatim_value(to_span(value.span()), f);
        }
    }
}

pub(super) fn calls_not(
    not: oxc_css_parser::pos::Span,
    operand: &ComponentValue<'_>,
    source: SourceText<'_>,
) -> bool {
    if !scss::is_paren_block(operand) {
        return false;
    }
    let gap = source.bytes_range(not.end, operand.span().start);
    let before = source.bytes_range(0, not.start).trim_ascii_end();
    gap.is_empty()
        || gap.trim_ascii().is_empty()
            && [&b"@if"[..], b"@while", b"@return"].iter().any(|name| before.ends_with(name))
}

/// Flattens a left-leaning SCSS binary chain (`a == 0 and b == 0`) into
/// `(operand, following-op)` pairs, mirroring postcss's flat token stream.
fn flatten_sass_binary<'b, 'a>(
    expr: &'b ComponentValue<'a>,
    out: &mut Vec<(&'b ComponentValue<'a>, Option<&'b SassBinaryOperator>)>,
) {
    if let ComponentValue::SassBinaryExpression(binary) = expr {
        flatten_sass_binary(&binary.left, out);
        // Attach this operator to the last operand collected
        if let Some(last) = out.last_mut() {
            last.1 = Some(&binary.op);
        }
        flatten_sass_binary(&binary.right, out);
    } else {
        out.push((expr, None));
    }
}

fn is_in_glued_word(
    parts: &[(&ComponentValue<'_>, Option<&SassBinaryOperator>)],
    end: usize,
) -> bool {
    let glued = (0..end).rev().map_while(|i| {
        let (left, Some(op)) = parts[i] else { return None };
        (matches!(op.kind, SassBinaryOperatorKind::Division)
            && !is_slash_spaced(left.span(), op.span, parts[i + 1].0.span()))
        .then_some(left)
    });
    ends_glued_word(std::iter::once(parts[end].0).chain(glued))
}

/// SCSS binary expression: a fill of `operand op` entries;
/// spaces follow the source around each operator, breaking after operators.
pub(super) fn write_sass_binary<'a>(
    frame: Frame<'_, 'a>,
    binary: &SassBinaryExpression<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    let scss = matches!(f.options().variant, CssVariant::Scss);
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        let mut filler = ValueFill::new(f);
        fill_sass_binary(&mut filler, None, frame, binary, ctx, source, scss);
        for flag in frame.flag_entries() {
            filler.entry(&soft_line_break_or_space(), &flag);
        }
        filler.finish();
    });
    write!(f, group(&indent(&body)));
}

fn fill_sass_binary<'a>(
    filler: &mut ValueFill<'_, '_, 'a>,
    lead: Option<&dyn Format<'a, CssFormatContext<'a>>>,
    frame: Frame<'_, 'a>,
    binary: &SassBinaryExpression<'a>,
    ctx: ValueContext<'a>,
    source: SourceText<'a>,
    scss: bool,
) {
    let mut parts = Vec::new();
    flatten_sass_binary(&binary.left, &mut parts);
    if let Some(last) = parts.last_mut() {
        last.1 = Some(&binary.op);
    }
    flatten_sass_binary(&binary.right, &mut parts);
    let gaps: Vec<(bool, bool)> = (0..parts.len())
        .map(|k| match (parts[k].1, parts.get(k + 1)) {
            (Some(op), Some((right, _))) => binary_gaps(&parts, k, op, right, ctx, source),
            _ => (false, true),
        })
        .collect();
    let breaks_at_every_space = matches!(filler, ValueFill::Lines { .. });
    let has_logical_op = parts.iter().any(|(_, op)| op.is_some_and(is_logical));

    let mut i = 0;
    while i < parts.len() {
        // Merge a run while operators are tight to the next operand.
        let mut run_end = i;
        while let Some(op) = parts[run_end].1 {
            let hugs = matches!(op.kind, SassBinaryOperatorKind::Minus)
                && minus_hugs_call(op.span, parts[run_end + 1].0, scss);
            if gaps[run_end].1 && !hugs {
                break;
            }
            run_end += 1;
        }
        let run = &parts[i..=run_end];
        let gaps = &gaps;
        let logical_op = run[run.len() - 1].1.filter(|op| !breaks_at_every_space && is_logical(op));
        let follows_comparison = breaks_at_every_space
            && has_logical_op
            && i > 0
            && parts[i - 1].1.is_some_and(|op| is_comparison(&op.kind));
        let is_first = i == 0;
        let content = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            if is_first {
                frame.write_head(f);
            }
            for (j, (operand, op)) in run.iter().enumerate() {
                // A comment between the operands and operators stays there
                flush_value_comments(operand.span().start, f);
                write_component_value(operand, ctx, f);
                if let Some(op) = op.filter(|_| j + 1 < run.len() || logical_op.is_none()) {
                    if gaps[i + j].0 {
                        write!(f, " ");
                    }
                    write_text_with_leading_comments(to_span(op.span), f);
                    if matches!(op.kind, SassBinaryOperatorKind::Minus)
                        && run
                            .get(j + 1)
                            .is_some_and(|(next, _)| minus_hugs_call(op.span, next, scss))
                    {
                        write!(f, " ");
                    }
                }
            }
        });
        // Media feature values (`ValueContext::no_break`) are flat text and never break
        // (Prettier's `media-value`).
        let separator = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            if ctx.no_break || ctx.in_url || follows_comparison {
                write!(f, text(" "));
            } else {
                write!(f, soft_line_break_or_space());
            }
        });
        match lead {
            Some(lead) if is_first => filler.entry(lead, &content),
            _ => filler.entry(&separator, &content),
        };
        if let Some(op) = logical_op {
            let op_span = to_span(op.span);
            filler.entry(
                &separator,
                &format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    write_text_with_leading_comments(op_span, f);
                }),
            );
        }
        i = run_end + 1;
    }
}

fn binary_gaps<'a>(
    parts: &[(&ComponentValue<'a>, Option<&SassBinaryOperator>)],
    k: usize,
    op: &SassBinaryOperator,
    right: &ComponentValue<'a>,
    ctx: ValueContext<'a>,
    source: SourceText<'a>,
) -> (bool, bool) {
    let (left, operator) = (parts[k].0, to_span(op.span));
    let glued_before = left.span().end == operator.start && !ends_with_space(left, source);
    if source.text_for(&operator) == "/" && glued_before {
        if is_font_slash(left, ctx, source) {
            return (false, false);
        }
        if operator.end == right.span().start {
            if keeps_word(left, right, source) && is_in_glued_word(parts, k) {
                return (false, false);
            }
            if splits_glued_slash(left, right, ctx, source) {
                return (true, true);
            }
        }
    }
    let (before, after) = sass_operator_gaps(left, operator, right, source);
    let is_name_wildcard =
        source.text_for(&operator) == "*" && glued_before && is_wildcard(left, op.span.end, source);
    (before && !is_name_wildcard, after)
}

pub(super) fn sass_operator_gaps<'a>(
    left: &ComponentValue<'a>,
    operator: Span,
    right: &ComponentValue<'a>,
    source: SourceText<'a>,
) -> (bool, bool) {
    let before = left.span().end != operator.start || ends_with_space(left, source);
    let after = operator.end != right.span().start
        || is_sign_glued_after_comment(left.span().end, operator, source);
    operator_gaps(left, source.text_for(&operator), right, before, after, source)
}

fn is_logical(op: &SassBinaryOperator) -> bool {
    matches!(op.kind, SassBinaryOperatorKind::And | SassBinaryOperatorKind::Or)
}

fn minus_hugs_call(
    minus: oxc_css_parser::pos::Span,
    next: &ComponentValue<'_>,
    scss: bool,
) -> bool {
    scss && !is_glued(minus, next.span())
        && matches!(leftmost_operand(next), ComponentValue::Function(_))
}

fn rightmost_operand<'b, 'a>(value: &'b ComponentValue<'a>) -> &'b ComponentValue<'a> {
    match value {
        ComponentValue::Calc(calc) => rightmost_operand(&calc.right),
        ComponentValue::SassBinaryExpression(binary) => rightmost_operand(&binary.right),
        ComponentValue::LessBinaryOperation(operation) => rightmost_operand(&operation.right),
        ComponentValue::SassKeywordArgument(argument) => rightmost_operand(&argument.value),
        ComponentValue::SassUnaryExpression(unary) => rightmost_operand(&unary.expr),
        _ => value,
    }
}

fn leftmost_operand<'b, 'a>(value: &'b ComponentValue<'a>) -> &'b ComponentValue<'a> {
    match value {
        ComponentValue::Calc(calc) => leftmost_operand(&calc.left),
        ComponentValue::SassBinaryExpression(binary) => leftmost_operand(&binary.left),
        _ => value,
    }
}

/// A piece of a flat operator fill (`write_calc`, `write_less_binary_operation`).
enum OpPiece<'b, 'a> {
    Operand(&'b ComponentValue<'a>),
    /// A Less parenthesized operation: its own nested group (it can break inside its parens)
    Paren(&'b LessParenthesizedOperation<'a>),
    /// An operator, printed as its source text
    Op {
        span: oxc_css_parser::pos::Span,
        space_before: bool,
        /// The comments before it end glued to it, as in the source (`calc(1px /* c */+@a)`)
        comment_glued: bool,
        hugs_next: bool,
    },
}

/// A flat operator fill, mirroring how Prettier prints math (postcss-values has no expression tree):
/// every operator glues to its LEFT operand with the break opportunity after it,
/// continuation lines share ONE uniform indent, and nested unparenthesized operations flatten into the same fill.
#[derive(Default)]
struct OpChunks<'b, 'a> {
    chunks: Vec<Vec<OpPiece<'b, 'a>>>,
    current: Vec<OpPiece<'b, 'a>>,
}

impl<'b, 'a> OpChunks<'b, 'a> {
    fn push_operand(&mut self, operand: &'b ComponentValue<'a>) {
        self.current.push(OpPiece::Operand(operand));
    }

    fn push_paren(&mut self, paren: &'b LessParenthesizedOperation<'a>) {
        self.current.push(OpPiece::Paren(paren));
    }

    /// A space after the operator is also the fill's break opportunity
    fn push_op(
        &mut self,
        span: oxc_css_parser::pos::Span,
        space_before: bool,
        comment_glued: bool,
        space_after: bool,
    ) {
        self.current.push(OpPiece::Op { span, space_before, comment_glued, hugs_next: false });
        if space_after {
            self.chunks.push(std::mem::take(&mut self.current));
        }
    }

    fn push_hugging_op(&mut self, span: oxc_css_parser::pos::Span, space_before: bool) {
        self.current.push(OpPiece::Op {
            span,
            space_before,
            comment_glued: false,
            hugs_next: true,
        });
    }

    /// The operand pushed last: the left neighbor of the operator about to be pushed
    fn last_operand(&self) -> Option<&'b ComponentValue<'a>> {
        match self.current.last() {
            Some(OpPiece::Operand(v)) => Some(*v),
            _ => None,
        }
    }

    fn write(mut self, ctx: ValueContext<'a>, f: &mut CssFormatter<'_, 'a>) {
        if !self.current.is_empty() {
            self.chunks.push(self.current);
        }
        let chunks = self.chunks;
        let write_chunk = |chunk: &[OpPiece<'_, 'a>], f: &mut CssFormatter<'_, 'a>| {
            for piece in chunk {
                // A comment between the operands and operators stays there
                match piece {
                    OpPiece::Operand(operand) => {
                        flush_value_comments(operand.span().start, f);
                        write_component_value(operand, ctx, f);
                    }
                    OpPiece::Paren(paren) => {
                        flush_value_comments(paren.span.start, f);
                        write_parenthesized(&paren.operation, paren.span.end - 1, ctx, f);
                    }
                    OpPiece::Op { span, space_before, comment_glued, hugs_next } => {
                        let span = to_span(*span);
                        if *comment_glued {
                            // ` /* c */+`
                            flush_trailing_value_comments(span.start, f);
                        } else if *space_before {
                            // `space()`, not text: a comment before the operator may break the line
                            write!(f, space());
                        }
                        write_text_with_leading_comments(span, f);
                        if *hugs_next {
                            write!(f, " ");
                        }
                    }
                }
            }
        };

        let hugs = chunks
            .iter()
            .flatten()
            .any(|piece| matches!(piece, OpPiece::Op { hugs_next: true, .. }));
        if ctx.no_break || (chunks.len() == 1 && !hugs) {
            for (i, chunk) in chunks.iter().enumerate() {
                if i > 0 {
                    write!(f, " ");
                }
                write_chunk(chunk, f);
            }
            return;
        }

        let chunks_ref = &chunks;
        let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            let mut filler = ValueFill::new(f);
            for chunk in chunks_ref {
                let content = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    write_chunk(chunk, f);
                });
                filler.entry(&soft_line_break_or_space(), &content);
            }
            filler.finish();
        });
        write!(f, group(&indent(&body)));
    }
}

/// Calc expression (`a + b` inside `calc(...)`), an [`OpChunks`] fill.
fn write_calc<'a>(calc: &Calc<'a>, ctx: ValueContext<'a>, f: &mut CssFormatter<'_, 'a>) {
    fn flatten<'b, 'a>(
        calc: &'b Calc<'a>,
        source: SourceText<'_>,
        variant: CssVariant,
        out: &mut OpChunks<'b, 'a>,
    ) {
        push_operand(&calc.left, source, variant, out);
        if matches!(calc.op.kind, CalcOperatorKind::Minus)
            && minus_hugs_call(calc.op.span, &calc.right, matches!(variant, CssVariant::Scss))
        {
            out.push_hugging_op(calc.op.span, !is_glued(calc.left.span(), calc.op.span));
            push_operand(&calc.right, source, variant, out);
            return;
        }
        // `*` and `/` are always spaced (DIVERGENCES.md#math-function-operator-spacing);
        // `+`/`-` (and a Sass `%`) keep the source: `+`/`-` require whitespace, a glued one is invalid
        // (less.js prints the glue: `calc(1px+@a)` -> `calc(1px+3)`), so one glued after a comment stays glued to it
        let is_dot_division = matches!(variant, CssVariant::Less)
            && matches!(calc.op.kind, CalcOperatorKind::Division)
            && is_glued(calc.left.span(), calc.op.span)
            && ends_with(&calc.left, '.', source);
        let spaced = !is_dot_division
            && matches!(calc.op.kind, CalcOperatorKind::Multiply | CalcOperatorKind::Division);
        out.push_op(
            calc.op.span,
            spaced || !is_glued(calc.left.span(), calc.op.span),
            is_sign_glued_after_comment(calc.left.span().end, to_span(calc.op.span), source),
            spaced || !is_glued(calc.op.span, calc.right.span()),
        );
        push_operand(&calc.right, source, variant, out);
    }

    // A parenthesized sub-expression (`CalcParenthesized`) is one operand: its parens come from the AST
    fn push_operand<'b, 'a>(
        operand: &'b ComponentValue<'a>,
        source: SourceText<'_>,
        variant: CssVariant,
        out: &mut OpChunks<'b, 'a>,
    ) {
        if let ComponentValue::Calc(inner) = operand {
            flatten(inner, source, variant, out);
        } else {
            out.push_operand(operand);
        }
    }

    let mut out = OpChunks::default();
    let variant = f.options().variant;
    flatten(calc, f.context().source_text(), variant, &mut out);
    out.write(ctx, f);
}

/// Less arithmetic (`@a - 2 * @b - (@c / 2)`), an [`OpChunks`] fill
/// (Prettier's `printNumber`/`adjustNumbers` math layout, umbrella prettier/prettier#1811).
///
/// Operator spacing mirrors Prettier's Less word lexing (postcss-values-parser) plus its math-operator rules:
/// - `+`/`-` keep the source glue (`10px+20px`, `@a+1`: a glued sign folds into the next word),
///   except a `+` after a CALL (`fade(@c, 4%)+1` → `fade(@c, 4%) + 1`)
/// - `*` is always spaced (`2em*1em` → `2em * 1em`), unless an `@word` on its left swallowed it
///   (an atword only ends at whitespace / `(` / `)` / `,` / `/` / quotes: `@base*2` stays glued)
/// - `/` keeps the source's choice, made symmetric (DIVERGENCES.md#slash-spacing): `@w/2` and `@w/ 2` → `@w / 2`,
///   except a glued one that [`splits_glued_slash`] leaves alone;
///   `./` keeps the source glue
///
/// Only a parsed operation gets here: outside parens a `/` after a plain number (`font: 12px/1.5`)
/// is a value delimiter for `oxc-css-parser`, printed by the same `/` rule (DIVERGENCES.md#slash-spacing).
///
/// Signed values never reach here: `-@b` in a `margin` shorthand stays a separate `LessNegativeValue`, not an operand.
fn write_less_binary_operation<'a>(
    op: &LessBinaryOperation<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    fn flatten<'b, 'a>(
        op: &'b LessBinaryOperation<'a>,
        ctx: ValueContext<'a>,
        source: SourceText<'_>,
        out: &mut OpChunks<'b, 'a>,
    ) {
        push_operand(&op.left, ctx, source, out);
        let left_operand = out.last_operand();
        let source_before = !is_glued(op.left.span(), op.op.span);
        let source_after = !is_glued(op.op.span, op.right.span());
        if matches!(op.op.kind, LessOperationOperatorKind::Multiply)
            && !source_before
            && left_operand.is_some_and(|left| is_wildcard(left, op.op.span.end, source))
        {
            out.push_op(op.op.span, false, false, !is_comma(&op.right));
            push_operand(&op.right, ctx, source, out);
            return;
        }
        // Spaces on both sides regardless of the source (see the doc comment), else the source glue
        let forced = match op.op.kind {
            LessOperationOperatorKind::Multiply => {
                source_before || !left_operand.is_some_and(is_less_atword)
            }
            LessOperationOperatorKind::Division => {
                !ends_with(&op.left, '.', source)
                    && (is_slash_spaced(op.left.span(), op.op.span, op.right.span())
                        || is_less_atword_run(&op.left)
                        || splits_glued_slash(
                            left_operand.unwrap_or(&op.left),
                            &op.right,
                            ctx,
                            source,
                        ))
            }
            LessOperationOperatorKind::DotDivision | LessOperationOperatorKind::Minus => false,
            LessOperationOperatorKind::Plus => left_operand.is_some_and(is_func_like),
        };
        // A `+` / `-` glued after a comment, an operator, takes a space after it (`1 /* c */ - 2`)
        let after = forced
            || source_after
            || is_sign_glued_after_comment(op.left.span().end, to_span(op.op.span), source);
        out.push_op(op.op.span, forced || source_before, false, after);
        push_operand(&op.right, ctx, source, out);
    }

    /// postcss-values-parser's `atword`: `@var`, `@@var`, `$prop` and lookups (`@config[key]`)
    fn is_less_atword(value: &ComponentValue<'_>) -> bool {
        matches!(
            value,
            ComponentValue::LessVariable(_)
                | ComponentValue::LessVariableVariable(_)
                | ComponentValue::LessPropertyVariable(_)
                | ComponentValue::LessNamespaceValue(_)
        )
    }

    fn push_operand<'b, 'a>(
        operand: &'b ComponentValue<'a>,
        ctx: ValueContext<'a>,
        source: SourceText<'_>,
        out: &mut OpChunks<'b, 'a>,
    ) {
        match operand {
            ComponentValue::LessBinaryOperation(inner) => flatten(inner, ctx, source, out),
            ComponentValue::LessParenthesizedOperation(paren) => out.push_paren(paren),
            _ => out.push_operand(operand),
        }
    }

    let mut out = OpChunks::default();
    flatten(op, ctx, f.context().source_text(), &mut out);
    out.write(ctx, f);
}

/// A parenthesized operand (Less operation `(@a - @b)`, `calc()` sub-expression):
/// its own group, so when it breaks the `(` / `)` land on their own lines
/// with the content indented one level (Prettier's `printParenthesizedValueGroup`).
/// When it fits, it stays inline (`(@a - @b)`).
/// `(value)`, `close` its `)`: the comments before it stay inside.
fn write_parenthesized<'a>(
    value: &ComponentValue<'a>,
    close: u32,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let content = format_with(move |f| {
        write_component_value(value, ctx, f);
        flush_trailing_value_comments(close, f);
    });
    if ctx.no_break {
        write!(f, ["(", content, ")"]);
    } else {
        write!(f, [text("("), group(&soft_block_indent(&content)), text(")")]);
    }
}

/// Function call: `name(` + args + `)`.
/// Mirrors `value-func` + `value-paren_group` with parens.
pub(super) fn write_function<'a>(
    func: &Function<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let name_text = function_name_text(func, f.context().source_text());
    let name_span = to_span(func.name.span());
    // An interpolated name (`foo#{/* c */ $x}(...)`) prints its comments as written
    write_verbatim(name_span, f);

    if func.args.is_empty() {
        write!(f, "(");
        // The comments are the body, glued (`f(/* c */)`, as Prettier)
        let r_paren = func.span().end.saturating_sub(1);
        flush_paren_tail_comments(r_paren, /* after_content */ false, f);
        write!(f, ")");
        return;
    }
    let groups = split_comma_groups(func.args);

    // `url(...)` as a function (e.g. `url(if(...))`): parens hug the content,
    // no break opportunities of their own (Prettier's `isURLFunctionNode`).
    if name_text.eq_ignore_ascii_case("url") {
        write!(f, "(");
        // Single plain argument: verbatim (matches the `Url` node path)
        if let [([arg], _)] = groups.as_slice()
            && matches!(
                arg,
                ComponentValue::InterpolableIdent(_) | ComponentValue::TokenWithSpan(_)
            )
        {
            write_verbatim_value(to_span(arg.span()), f);
            flush_trailing_value_comments(func.span().end.saturating_sub(1), f);
        } else {
            let url_ctx = ValueContext { in_url: true, ..ctx };
            for (i, &(group_values, comma)) in groups.iter().enumerate() {
                write_comma_group(group_values, url_ctx, f);
                if i + 1 < groups.len() {
                    write_group_comma(comma, f);
                    write!(f, " ");
                }
            }
            // The comments before the `)` stay inside it
            flush_trailing_value_comments(func.span().end.saturating_sub(1), f);
        }
        write!(f, ")");
        return;
    }

    // `no_break` (composes `removeLines` / media-value flat text):
    // no break opportunities, args joined inline.
    if ctx.no_break {
        write!(f, "(");
        for (i, &(group_values, comma)) in groups.iter().enumerate() {
            write_comma_group(group_values, ctx, f);
            if i + 1 < groups.len() {
                write_group_comma(comma, f);
                write!(f, " ");
            }
        }
        flush_trailing_value_comments(func.span().end.saturating_sub(1), f);
        write!(f, ")");
        return;
    }

    let groups_ref = &groups;
    let r_paren = func.span().end.saturating_sub(1);
    // `var(--baz,)`: an empty fallback is meaningful,
    // so a source trailing comma is preserved for `var()` ONLY
    // (Prettier's `printTrailingComma` checks `isVarFunctionNode`; every other function drops it).
    let has_trailing_comma =
        func.args.last().is_some_and(is_comma) && name_text.eq_ignore_ascii_case("var");
    // Function arguments are "map item" positions (maps break)
    let ctx = ValueContext {
        map_break: true,
        paren_break: false,
        in_args: true,
        no_leading_softline: false,
        ..ctx
    };
    // A keyword argument's paren-group value is a map item
    // ONLY when the call's FIRST argument is a key-value pair
    // (Prettier's `isKeyValuePairInParenGroupNode` checks `groups[0]` alone):
    // `func($k: (1, 2), a)` breaks, `func(a, $k: (1, 2))` does not.
    let is_kw_arg = |g: &[ComponentValue<'a>]| {
        matches!(g.first(), Some(ComponentValue::SassKeywordArgument(_)))
    };
    let first_arg_is_kw = groups.first().is_some_and(|(g, _)| is_kw_arg(g));
    let is_map_item =
        first_arg_is_kw && ctx.decl_prop == Some("$") && name_text != "if" && !ctx.map_key;
    let adds_trailing_comma =
        is_map_item && !has_trailing_comma && f.options().allow_trailing_comma();
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        let source = f.context().source_text();
        write!(f, soft_line_break());
        for (i, &(group_values, comma)) in groups_ref.iter().enumerate() {
            if i > 0 {
                // Preserve a blank line between argument groups,
                // but only after a multi-part group (Prettier checks `comma_groups`).
                let prev_end = groups_ref[i - 1].0.last().map_or(0, |v| v.span().end);
                if prev_end != 0
                    && (groups_ref[i - 1].0.len() > 1 || is_kw_arg(groups_ref[i - 1].0))
                    && comments::is_next_line_empty(source, prev_end)
                {
                    write!(f, empty_line());
                } else {
                    write!(f, soft_line_break_or_space());
                }
            }
            let is_kw = is_kw_arg(group_values);
            let arg_ctx = ValueContext {
                paren_break: first_arg_is_kw && is_kw,
                map_break: ctx.decl_prop == Some("$")
                    || (first_arg_is_kw || !is_kw) && !is_compound_argument(group_values),
                ..ctx
            };
            write_signed_comma_group(group_values, true, arg_ctx, f);
            // `has_trailing_comma`: the kept `var(--x /* c */,)` comma counts too
            if i + 1 < groups_ref.len() || has_trailing_comma {
                write_group_comma(comma, f);
            }
        }
        // Block comments between the last argument and `)` wrap as fill items;
        // with a `//` among them they take the paren-tail layout instead.
        let tail: &'a [comments::CssComment] = f.context().comments().take_before(r_paren);
        if tail.iter().any(|c| c.inline) {
            if adds_trailing_comma {
                write!(f, ",");
            }
            write_paren_tail_comments(tail, /* after_content */ true, f);
            return;
        }
        if !tail.is_empty() {
            let inner = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                let mut filler = f.fill();
                // Anchor entry: lets the first comment's separator attach it
                // to the last argument (a fill ignores the first separator).
                filler.entry(&soft_line_break_or_space(), &format_with(|_| {}));
                filler.entries(
                    &soft_line_break_or_space(),
                    tail.iter().copied().map(|comment| {
                        FormatCommentBeforeContent::new(comment, BlockCommentAfter::None)
                    }),
                );
                filler.finish();
            });
            write!(f, [space(), indent(&inner)]);
        }
        if adds_trailing_comma {
            write!(f, ",");
        }
    });
    write!(
        f,
        group(&format_with(move |f: &mut CssFormatter<'_, 'a>| {
            write!(f, "(");
            write!(f, indent(&body));
            write!(f, soft_line_break());
            write!(f, ")");
        }))
        .should_expand(is_map_item)
    );
}

/// `url(...)`: contents are never reformatted.
/// `#{ $a + $b }` normalizes to `#{$a + $b}`: postcss-values tokenizes through the interpolation,
/// so Prettier reprints the expression.
/// (no inner padding, one space around operators;
/// idents/variables keep their case, dimensions/strings get the normal value normalization)
fn interpolates_several_values(interp: &SassInterpolatedIdent<'_>) -> bool {
    interp.elements.iter().any(|element| {
        matches!(
            element,
            SassInterpolatedIdentElement::Expression(interpolation)
                if matches!(
                    interpolation.expr,
                    ComponentValue::Calc(_)
                        | ComponentValue::SassBinaryExpression(_)
                        | ComponentValue::SassList(_)
                )
        )
    })
}

pub(super) fn write_sass_interpolated_ident<'a>(
    interp: &SassInterpolatedIdent<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let ctx = ValueContext { paren_break: false, ..ctx };
    for element in interp.elements {
        match element {
            SassInterpolatedIdentElement::Static(part) => {
                write!(f, text(f.context().source_text().text_for(&to_span(part.span))));
            }
            SassInterpolatedIdentElement::Expression(interpolation) => {
                // The comments inside the braces stay there (`#{/* c */ $x}`, `#{$x /* c */}`)
                write!(f, "#{");
                flush_value_comments(interpolation.expr.span().start, f);
                write_component_value(&interpolation.expr, ctx, f);
                flush_trailing_value_comments(interpolation.span.end - 1, f);
                write!(f, "}");
            }
            SassInterpolatedIdentElement::Placeholder(placeholder) => {
                super::write_placeholder(placeholder, f);
            }
        }
    }
}

/// An unquoted url's contents without their padding, an escaped whitespace at the end kept:
/// in `url(x\ )` the space is the url's, and trimming it would leave `\` escaping the `)`.
fn trim_url_padding(inner: &str) -> &str {
    let inner = inner.trim_ascii_start();
    let mut end = inner.trim_ascii_end().len();
    // An odd run of `\` before the end escapes the whitespace after it
    if end < inner.len()
        && inner.as_bytes()[..end].iter().rev().take_while(|&&b| b == b'\\').count() % 2 == 1
    {
        end += 1;
    }
    &inner[..end]
}

pub(super) fn write_url<'a>(url: &Url<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    let name_span = to_span(url.name.span());
    // Prettier preserves function-name casing (`URL(...)` stays uppercase)
    write!(f, text(source.text_for(&name_span)));
    write!(f, "(");
    match &url.value {
        Some(UrlValue::Str(InterpolableStr::Literal(str))) => {
            for &comment in f.context().comments().take_before(str.span.start) {
                write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
            }
            write_str(str, f);
            for modifier in url.modifiers {
                write!(f, " ");
                write_verbatim_value(to_span(modifier.span()), f);
            }
            for &comment in f.context().comments().take_before(url.span.end - 1) {
                write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
            }
        }
        // Quoted url with interpolation: requote the outer quotes only
        Some(UrlValue::Str(istr)) => {
            write_requoted_verbatim(to_span(istr.span()), f);
            flush_trailing_value_comments(url.span.end - 1, f);
        }
        Some(UrlValue::LessEscapedStr(escaped)) => write_less_escaped_str(escaped, f),
        // Unquoted url contents are printed verbatim, including inner spaces
        _ => {
            let inner_start = url.name.span().end + 1;
            // The span ends at the `)`
            let inner_end = url.span.end - 1;
            if inner_start < inner_end {
                let inner = source.slice_range(inner_start, inner_end);
                // Escaped parens keep their padding verbatim; otherwise trim
                if inner.contains("\\(") || inner.contains("\\)") {
                    write!(f, text(inner));
                } else {
                    let trimmed = trim_url_padding(inner);
                    // `url($a+$b)`: SCSS concatenation gets spaced.
                    // SCSS only, in Css mode (postcss-simple-vars `$var`s)
                    // Prettier keeps the raw url contents verbatim.
                    if matches!(f.options().variant, crate::options::CssVariant::Scss)
                        && ![" ", "/+", "+/"].iter().any(|kept| trimmed.contains(kept))
                        && let Some(spaced) = spaced_concatenation(trimmed)
                    {
                        write!(f, text(f.allocator().alloc_str(&spaced)));
                    } else {
                        write!(f, text(trimmed));
                    }
                }
            }
            // An interpolation inside (`url(a#{/* c */ $x})`) prints its comments as written
            claim_comments_in(Span::new(inner_start, inner_end), f);
        }
    }
    write!(f, ")");
}

fn spaced_concatenation(url: &str) -> Option<String> {
    let mut spaced = String::with_capacity(url.len() + 2);
    let mut depth = 0_usize;
    let mut quote = None;
    let mut is_expression = false;
    let mut previous = ' ';
    for c in url.chars() {
        let is_code = depth == 0 && quote.is_none();
        match c {
            '{' if previous == '#' || depth > 0 => depth += 1,
            '}' if depth > 0 => depth -= 1,
            '"' | '\'' if depth == 0 && previous != '\\' => match quote {
                None => quote = Some(c),
                Some(open) if open == c => quote = None,
                Some(_) => {}
            },
            '$' if is_code => is_expression = true,
            _ => {}
        }
        if c == '+' && is_code {
            spaced.push_str(" + ");
        } else {
            spaced.push(c);
        }
        previous = c;
    }
    (is_expression && spaced.len() > url.len()).then_some(spaced)
}

pub(super) fn is_compound_argument(values: &[ComponentValue<'_>]) -> bool {
    match values {
        [ComponentValue::SassList(list)] => list.comma_spans.is_none(),
        [ComponentValue::SassBinaryExpression(_)] => true,
        [_] => false,
        _ => true,
    }
}
