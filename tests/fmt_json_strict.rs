#![cfg(feature = "js")]

use oxc_allocator::Allocator;
use oxc_formatter_core::{IndentStyle, IndentWidth, LineEnding, LineWidth};
use oxc_formatter_json::{
    BracketSpacing, JsonFormatOptions, JsonVariant, ObjectWrap, TrailingCommas, format,
};

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[usize::try_from(self.below(from.len() as u64)).unwrap()]
    }
}

const GAPS: [&str; 12] = [
    "",
    "",
    "",
    "",
    " ",
    "\n",
    "\n  ",
    "\r\n\t",
    "\n\n",
    "\r\r",
    "         ",
    "\n \n",
];
const STRINGS: [&str; 16] = [
    "\"\"",
    "\"a\"",
    "\"key\"",
    "\"a longer value here\"",
    "\"\\\"\\\\\\/\\b\\u00e9\"",
    "\"\u{e9}t\u{e9}\"",
    "\"\u{4e2d}\u{6587}\u{5b57}\u{7b26}\"",
    "\"\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\"",
    "\"it's\"",
    "\"__proto__\"",
    "\"\u{2028}\"",
    "\"use strict\"",
    "\"// no comment\"",
    "\"\\ud83d\"",
    "\"1.50\"",
    "\"a\u{85}b\"",
];
const SCALARS: [&str; 18] = [
    "0", "1", "-1", "12345", "1.0", "1.50", "-0.0", "1e5", "1.0E+20", "0e0", "10.000", "1e-07",
    "true", "false", "null", "3.14159", "-7", "42",
];

fn value(random: &mut Random, depth: u64, out: &mut String) {
    match random.below(if depth == 0 { 3 } else { 8 }) {
        0 => out.push_str(random.pick(&STRINGS)),
        1 | 2 => out.push_str(random.pick(&SCALARS)),
        3 => {
            out.push('[');
            for index in 0..random.below(30) {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(random.pick(&GAPS));
                out.push_str(random.pick(&SCALARS[..12]));
                out.push_str(random.pick(&GAPS));
            }
            out.push(']');
        }
        kind => {
            let is_object = kind > 5;
            out.push(if is_object { '{' } else { '[' });
            out.push_str(random.pick(&GAPS));
            for index in 0..random.below(5) {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(random.pick(&GAPS));
                if is_object {
                    out.push_str(random.pick(&STRINGS));
                    out.push_str(random.pick(&GAPS));
                    out.push(':');
                    out.push_str(random.pick(&GAPS));
                }
                value(random, depth - 1, out);
                out.push_str(random.pick(&GAPS));
            }
            out.push(if is_object { '}' } else { ']' });
        }
    }
}

fn options(random: &mut Random) -> JsonFormatOptions {
    JsonFormatOptions {
        indent_style: random.pick(&[IndentStyle::Space, IndentStyle::Tab]),
        indent_width: IndentWidth::try_from(random.pick(&[1, 2, 4, 8])).unwrap(),
        line_width: LineWidth::try_from(random.pick(&[1, 20, 40, 80, 120])).unwrap(),
        line_ending: random.pick(&[LineEnding::Lf, LineEnding::Crlf, LineEnding::Cr]),
        variant: random.pick(&[
            JsonVariant::Json,
            JsonVariant::Jsonc,
            JsonVariant::JsonStringify,
        ]),
        bracket_spacing: BracketSpacing::from(random.below(2) == 0),
        object_wrap: random.pick(&[ObjectWrap::Preserve, ObjectWrap::Collapse]),
        trailing_commas: random.pick(&[TrailingCommas::Always, TrailingCommas::Never]),
        ..JsonFormatOptions::default()
    }
}

fn written_directly(source: &str, options: JsonFormatOptions) -> Option<String> {
    let allocator = Allocator::default();
    let formatted = format(&allocator, source, options).ok()?;
    let direct = formatted.document().elements().is_empty();
    direct.then(|| formatted.print().unwrap().into_code())
}

fn through_the_document(source: &str, options: JsonFormatOptions) -> Option<String> {
    let allocator = Allocator::default();
    let always_expands = options.variant == JsonVariant::JsonStringify;
    let mark = if always_expands { "\u{feff}" } else { "//\n" };
    let source = source.trim_start_matches([' ', '\t', '\r', '\n']);
    let marked = format!("{mark}{source}");
    let formatted = format(&allocator, &marked, options).ok()?;
    assert_ne!(formatted.document().elements().len(), 0);
    let code = formatted.print().unwrap().into_code();
    let line_end = match options.line_ending {
        LineEnding::Lf => "\n",
        LineEnding::Crlf => "\r\n",
        LineEnding::Cr => "\r",
    };
    let mark = mark.replace('\n', line_end);
    code.strip_prefix(&mark).map(str::to_owned)
}

#[test]
fn strict_json_prints_as_the_document_does() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for _ in 0..20_000 {
        let options = options(&mut random);
        let mut source = random.pick(&GAPS).to_owned();
        value(&mut random, 4, &mut source);
        source.push_str(random.pick(&GAPS));
        let strict = written_directly(&source, options);
        assert!(strict.is_some(), "{source:?} is strict JSON");
        assert_eq!(
            strict,
            through_the_document(&source, options),
            "{source:?} with {options:?}"
        );
    }
}

#[test]
fn damaged_json_is_left_to_the_full_parser_or_prints_the_same() {
    let mut random = Random(0xD1B5_4A32_D192_ED03);
    let inserts = [
        "", ",", ":", "\"", "'", "\\", "/", "//", "/* c */", "[", "]", "{", "}", "\u{feff}", "+",
        "-", ".", "0", "e", "a", "\u{7f}", "\u{1}", "\u{a0}", "\u{2028}", "()", ";", "`",
    ];
    for _ in 0..20_000 {
        let options = options(&mut random);
        let mut source = String::new();
        value(&mut random, 3, &mut source);
        let mut at = usize::try_from(random.below(source.len() as u64 + 1)).unwrap();
        while !source.is_char_boundary(at) {
            at -= 1;
        }
        let rest = source.split_off(at);
        source.push_str(random.pick(&inserts));
        let mut rest = rest.chars();
        if random.below(2) == 0 {
            _ = rest.next();
        }
        source.push_str(rest.as_str());
        if let Some(strict) = written_directly(&source, options) {
            assert_eq!(
                Some(strict),
                through_the_document(&source, options),
                "{source:?} with {options:?}"
            );
        }
    }
}

#[test]
fn json_with_comments_or_loose_syntax_is_not_strict() {
    for source in [
        "",
        " ",
        "// c\n1",
        "[1,]",
        "{\"a\":1,}",
        "{a:[1]}",
        "['a']",
        "[,1]",
        "+1",
        ".5",
        "1.",
        "01",
        "0x10",
        "1_0",
        "NaN",
        "[1] 2",
        "\"a\nb\"",
        "\"a\tb\"",
        "\"\\x41\"",
        "\"\\u{41}\"",
        "nulls",
        "\u{feff}1",
        "[1",
        "{\"a\"}",
        "{\"a\":}",
        "\"a",
    ] {
        assert_eq!(
            written_directly(source, JsonFormatOptions::default()),
            None,
            "{source:?}"
        );
    }
    let json5 = JsonFormatOptions {
        variant: JsonVariant::Json5,
        ..JsonFormatOptions::default()
    };
    assert_eq!(written_directly("[1]", json5), None);
}

#[test]
fn deep_nesting_does_not_use_the_call_stack() {
    let depth = 200;
    let source = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let options = JsonFormatOptions::default();
    assert_eq!(
        written_directly(&source, options),
        through_the_document(&source, options)
    );
    let depth = 2_000;
    let source = format!("{}1{}", "[".repeat(depth), "]".repeat(depth));
    let formatted = written_directly(&source, options).unwrap();
    assert_eq!(formatted.lines().count(), 1 + 2 * depth);
}
