use std::ops::Range;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);
const LONG_ENOUGH: usize = 6;
const LEAST_START: usize = 4;
const LONGEST_UNIT: usize = 12;
const CUT: &str = "…";
const NAMED: [(&str, u8); 32] = [
    ("amp", b'&'),
    ("lt", b'<'),
    ("gt", b'>'),
    ("quot", b'"'),
    ("apos", b'\''),
    ("sol", b'/'),
    ("bsol", b'\\'),
    ("plus", b'+'),
    ("equals", b'='),
    ("period", b'.'),
    ("comma", b','),
    ("colon", b':'),
    ("semi", b';'),
    ("excl", b'!'),
    ("quest", b'?'),
    ("num", b'#'),
    ("percnt", b'%'),
    ("dollar", b'$'),
    ("ast", b'*'),
    ("midast", b'*'),
    ("lpar", b'('),
    ("rpar", b')'),
    ("lsqb", b'['),
    ("rsqb", b']'),
    ("lcub", b'{'),
    ("rcub", b'}'),
    ("lowbar", b'_'),
    ("grave", b'`'),
    ("commat", b'@'),
    ("verbar", b'|'),
    ("vert", b'|'),
    ("Hat", b'^'),
];

fn hex(text: &[u8], at: usize, digits: usize) -> Option<u32> {
    let digits = text.get(at..at + digits)?;
    digits.iter().try_fold(0, |sum, byte| {
        Some(sum * 16 + char::from(*byte).to_digit(16)?)
    })
}

fn percents(text: &[u8], at: usize, wanted: u8, ends: &mut Vec<usize>) {
    let mut at = at + 1;
    while let Some(byte) = hex(text, at, 2) {
        if byte == u32::from(wanted) {
            ends.push(at + 2);
        }
        if text.get(at..at + 2) != Some(b"25") {
            break;
        }
        at += 2;
    }
}

fn entities(text: &[u8], at: usize, wanted: u8, ends: &mut Vec<usize>) {
    let mut at = at + 1;
    while text.get(at..).is_some_and(|rest| rest.starts_with(b"amp;")) {
        at += 4;
        if wanted == b'&' {
            ends.push(at);
        }
    }
    let rest = text.get(at..).unwrap_or_default();
    let mut close = |length: usize| {
        let semicolon = rest.get(length) == Some(&b';');
        ends.push(at + length + usize::from(semicolon));
    };
    if let [b'#', number @ ..] = rest {
        let radix = if matches!(number, [b'x' | b'X', ..]) {
            16
        } else {
            10
        };
        let start = usize::from(radix == 16);
        let mut value = 0_u32;
        for (count, digit) in number
            .iter()
            .skip(start)
            .map_while(|byte| char::from(*byte).to_digit(radix))
            .enumerate()
        {
            value = value.saturating_mul(radix).saturating_add(digit);
            if value == u32::from(wanted) {
                close(2 + start + count);
            }
        }
        return;
    }
    NAMED
        .iter()
        .filter(|(name, byte)| *byte == wanted && rest.starts_with(name.as_bytes()))
        .for_each(|(name, _)| close(name.len()));
}

fn slashes(text: &[u8], at: usize) -> usize {
    text.iter()
        .skip(at)
        .take_while(|byte| **byte == b'\\')
        .count()
}

fn escapes(text: &[u8], at: usize, wanted: u8, ends: &mut Vec<usize>) {
    let slashes = slashes(text, at);
    if wanted == b'\\' {
        ends.extend((2..=slashes).map(|count| at + count));
    }
    escaped(text, at + slashes, wanted, ends);
}

fn escaped(text: &[u8], at: usize, wanted: u8, ends: &mut Vec<usize>) {
    match text.get(at) {
        Some(byte) if *byte == wanted => ends.push(at + 1),
        Some(b'u') if hex(text, at + 1, 4) == Some(u32::from(wanted)) => ends.push(at + 5),
        Some(b'u') if text.get(at + 1) == Some(&b'{') => {
            ends.extend((1..=6).filter_map(|digits| {
                let end = at + 2 + digits;
                (hex(text, at + 2, digits) == Some(u32::from(wanted))
                    && text.get(end) == Some(&b'}'))
                .then_some(end + 1)
            }));
        }
        Some(b'x') if hex(text, at + 1, 2) == Some(u32::from(wanted)) => ends.push(at + 3),
        _ => {}
    }
}

fn written(text: &[u8], at: usize, wanted: u8, ends: &mut Vec<usize>) {
    match text.get(at) {
        Some(byte) if *byte == wanted => ends.push(at + 1),
        Some(b'+') if wanted == b' ' => ends.push(at + 1),
        _ => {}
    }
    match text.get(at) {
        Some(b'&') => entities(text, at, wanted, ends),
        Some(b'\\') => escapes(text, at, wanted, ends),
        Some(b'%') => {
            percents(text, at, wanted, ends);
            let mut slash = Vec::new();
            percents(text, at, b'\\', &mut slash);
            for at in slash {
                if text.get(at) == Some(&b'%') {
                    percents(text, at, wanted, ends);
                }
                escaped(text, at, wanted, ends);
            }
        }
        _ => {}
    }
}

fn cut_at(text: &[u8], at: usize) -> Option<usize> {
    let rest = text.get(at..)?;
    let started = matches!(rest, [b'%' | b'&' | b'\\', ..]);
    let unit = rest
        .iter()
        .take(LONGEST_UNIT)
        .take_while(|byte| {
            started
                && (byte.is_ascii_alphanumeric()
                    || matches!(byte, b'%' | b'&' | b'\\' | b'#' | b';'))
        })
        .count();
    rest.get(unit..)?
        .starts_with(CUT.as_bytes())
        .then_some(at + unit)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Written,
    Base64 { before: usize, after: usize },
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Secret {
    text: String,
    form: Form,
}

fn parts(name: &str, value: &str) -> Vec<String> {
    let mut parts = vec![value.to_owned()];
    if name.eq_ignore_ascii_case("cookie") {
        parts.extend(
            value
                .split(';')
                .filter_map(|pair| pair.split_once('='))
                .map(|(_, value)| value.trim().trim_matches('"').to_owned())
                .flat_map(|value| {
                    let plain = |value: &str| {
                        percent_encoding::percent_decode_str(value)
                            .decode_utf8_lossy()
                            .into_owned()
                    };
                    let spaced = plain(&value.replace('+', " "));
                    [plain(&value), spaced, value]
                })
                .filter(|value| value.len() >= LONG_ENOUGH),
        );
        return parts;
    }
    let Some((scheme, rest)) = value.trim().split_once(char::is_whitespace) else {
        return parts;
    };
    let rest = rest.trim_start();
    parts.push(rest.to_owned());
    if scheme.eq_ignore_ascii_case("basic")
        && let Ok(bytes) = LENIENT.decode(rest)
        && let Ok(decoded) = String::from_utf8(bytes)
        && let Some((_, password)) = decoded.split_once(':')
    {
        let password = password.to_owned();
        parts.extend([decoded, password]);
    }
    parts
}

fn in_base64(value: &str) -> Vec<Secret> {
    let mut all = Vec::new();
    for offset in 0..3_usize {
        let mut bytes = vec![0; offset];
        bytes.extend_from_slice(value.as_bytes());
        let first = (offset * 8).div_ceil(6);
        let whole = (bytes.len() * 8).div_euclid(6);
        let form = Form::Base64 {
            before: usize::from(offset > 0),
            after: usize::from(!(bytes.len() * 8).is_multiple_of(6)),
        };
        for text in [STANDARD.encode(&bytes), URL_SAFE_NO_PAD.encode(&bytes)] {
            all.extend(text.get(first..whole).map(|text| Secret {
                text: text.to_owned(),
                form,
            }));
        }
    }
    all
}

pub(crate) fn forms(name: &str, value: &str) -> Vec<Secret> {
    let mut all: Vec<Secret> = Vec::new();
    for part in parts(name, value) {
        let mut found = vec![Secret {
            text: part.clone(),
            form: Form::Written,
        }];
        if part.len() >= LONG_ENOUGH {
            let hex = crate::output::hex(part.as_bytes());
            let upper = hex.to_ascii_uppercase();
            let cases = [
                part.to_ascii_lowercase(),
                part.to_ascii_uppercase(),
                part.replace('`', "'"),
            ];
            found.extend(cases.into_iter().chain([hex, upper]).map(|text| Secret {
                text,
                form: Form::Written,
            }));
            found.extend(in_base64(&part));
        }
        for form in found {
            if !form.text.is_empty() && !all.contains(&form) {
                all.push(form);
            }
        }
    }
    all
}

const fn in_alphabet(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'-' | b'_')
}

impl Secret {
    fn whole(&self, text: &str, copied: usize, found: Range<usize>) -> Range<usize> {
        let Form::Base64 { before, after } = self.form else {
            return found;
        };
        let bytes = text.as_bytes();
        let start = found
            .start
            .checked_sub(before)
            .filter(|start| *start >= copied)
            .filter(|start| {
                bytes
                    .get(*start..found.start)
                    .is_some_and(|more| more.iter().copied().all(in_alphabet))
            })
            .unwrap_or(found.start);
        let more = bytes
            .iter()
            .skip(found.end)
            .take(after)
            .take_while(|byte| in_alphabet(**byte))
            .count();
        let mut end = found.end + more;
        for _ in 0..2 {
            let mut next = Vec::new();
            written(bytes, end, b'=', &mut next);
            end = next.into_iter().max().unwrap_or(end);
        }
        start..end
    }

    fn found(&self, text: &str, start: usize) -> Option<usize> {
        let bytes = text.as_bytes();
        let long = self.text.len() >= LONG_ENOUGH;
        let mut ends = vec![start];
        for (count, wanted) in self.text.bytes().enumerate() {
            let mut next = Vec::new();
            let mut run_end = 0;
            for at in ends.iter().copied() {
                if at < run_end {
                    continue;
                }
                run_end = at + slashes(bytes, at);
                written(bytes, at, wanted, &mut next);
            }
            if next.is_empty() {
                return ends
                    .into_iter()
                    .filter(|_| long && count >= LEAST_START)
                    .find_map(|at| cut_at(bytes, at));
            }
            next.sort_unstable();
            next.dedup();
            ends = next;
        }
        let end = ends.pop()?;
        (long || self.stands_alone(text, start..end)).then_some(end)
    }

    fn stands_alone(&self, text: &str, at: Range<usize>) -> bool {
        let number = self.text.bytes().all(|byte| byte.is_ascii_digit());
        let joined = |c: char| c.is_alphanumeric() || (number && c == '.');
        let before = text
            .get(..at.start)
            .and_then(|text| text.chars().next_back());
        let after = text.get(at.end..).and_then(|text| text.chars().next());
        !before.is_some_and(joined) && !after.is_some_and(joined)
    }

    pub(crate) const fn len(&self) -> usize {
        self.text.len()
    }

    pub(crate) fn hide(&self, text: &str) -> String {
        let first = self.text.bytes().next();
        let mut out = String::with_capacity(text.len());
        let (mut at, mut copied) = (0, 0);
        while let Some(byte) = text.as_bytes().get(at) {
            let candidate = Some(*byte) == first || matches!(byte, b'%' | b'&' | b'\\' | b'+');
            if let Some(end) = candidate.then(|| self.found(text, at)).flatten() {
                let hidden = self.whole(text, copied, at..end);
                out.push_str(text.get(copied..hidden.start).unwrap_or_default());
                out.push_str("***");
                (at, copied) = (hidden.end, hidden.end);
            } else if *byte == b'\\' && at > copied && text.as_bytes().get(at - 1) == Some(byte) {
                at += slashes(text.as_bytes(), at);
            } else {
                at += 1;
            }
        }
        out.push_str(text.get(copied..).unwrap_or_default());
        out
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};

    use super::forms;

    fn hidden_in(name: &str, value: &str, text: &str) -> String {
        forms(name, value)
            .iter()
            .fold(text.to_owned(), |text, form| form.hide(&text))
    }

    fn hidden(secret: &str, text: &str) -> String {
        hidden_in("x-bypass", secret, text)
    }

    #[test]
    fn a_value_in_base64_or_hex_is_hidden_wherever_it_starts() {
        for secret in [
            "mF3k/Tb+8.X==&'z",
            "hunter2-very-secret",
            "hunter",
            "s\u{e9}cret\u{ff}\u{fe}?>",
        ] {
            for before in ["", "a", "ab", "abc", "user:"] {
                for after in ["", "z", "zz", "zzz"] {
                    let plain = format!("{before}{secret}{after}");
                    for engine in [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD] {
                        let written = engine.encode(&plain);
                        let shown = hidden(secret, &format!("<a data-k=\"{written}\">"));
                        let shown = shown
                            .strip_prefix("<a data-k=\"")
                            .and_then(|rest| rest.strip_suffix("\">"))
                            .unwrap();
                        let (left, right) = shown.split_once("***").unwrap();
                        let known_left = (before.len() * 8).div_euclid(6);
                        let known_right = (after.len() * 8).div_ceil(6) + 2;
                        assert!(left.len() <= known_left, "{plain}: {written}: {shown}");
                        assert!(right.len() <= known_right, "{plain}: {written}: {shown}");
                    }
                }
            }
            let hex = crate::output::hex(secret.as_bytes());
            assert_eq!(hidden(secret, &format!("k={hex};")), "k=***;");
            let upper = hex.to_uppercase();
            assert_eq!(hidden(secret, &format!("k={upper};")), "k=***;");
        }
        let written = STANDARD.encode("mF3k/Tb+8.X==&'z").replace('=', "%3D");
        let shown = hidden("mF3k/Tb+8.X==&'z", &format!("?k={written}&b"));
        assert_eq!(shown, "?k=***&b");
    }

    #[test]
    fn a_long_run_of_backslashes_takes_no_time_and_hides_nothing_less() {
        let run = "\\".repeat(300_000);
        for value in ["mF3kTb8vLwXr", "\\\\F3kTb8vLwXr"] {
            let text = format!("{run} {run}{value}{run}");
            let left = hidden(value, &text);
            assert!(!left.contains("F3kTb8vLwXr"));
            assert!(left.contains("***"));
        }
        assert_eq!(hidden("a1b2", "z\\\\\\a1b2 a1b2"), "z\\*** ***");
    }

    #[test]
    fn a_value_that_a_page_writes_as_a_host_is_hidden() {
        let text = "http://akiamf3ktb8vlwxr.example/ AKIAMF3KTB8VLWXR";
        let left = hidden("AKIAMF3KTB8VLWXR", text);
        assert_eq!(left, "http://***.example/ ***");
        assert_eq!(hidden("mF3kTb8v", "MF3KTB8V m\\u{46}3kTb8v"), "*** ***");
        let cookie = hidden_in("cookie", "s=abc%2Fdefghi", "abc/defghi abc%2Fdefghi");
        assert_eq!(cookie, "*** ***");
        let spaced = hidden_in("cookie", "s=abc%2Bdef+ghi12", "abc+def ghi12");
        assert_eq!(spaced, "***");
        assert_eq!(hidden("aB`cdEFgh12", "aB'cdEFgh12"), "***");
    }

    #[test]
    fn the_part_after_a_scheme_is_hidden_on_its_own() {
        for scheme in ["Bearer ", "bearer  ", "Token "] {
            let value = format!("{scheme}mF3kTb8vLwXr");
            let text = format!("sent {value}, token mF3kTb8vLwXr or mF3kTb8…");
            assert_eq!(hidden(&value, &text), "sent ***, token *** or ***…");
        }
        let basic = format!("Basic {}", STANDARD.encode("visitor:open-sesame"));
        let text = format!("{basic} visitor:open-sesame open-sesame visitor");
        assert_eq!(hidden(&basic, &text), "*** *** *** visitor");
        assert_eq!(
            hidden_in(
                "Cookie",
                "session=mF3kTb8vLwXr; theme=dark",
                "mF3kTb8vLwXr on dark"
            ),
            "*** on dark"
        );
    }

    #[test]
    fn harmless_text_beside_a_long_value_stays() {
        let text = "/docs/hunting/ scored 95, see https://a.test/x?y=aHVudA==";
        assert_eq!(hidden("Bearer hunter2-very-secret", text), text);
    }

    #[test]
    fn a_value_is_hidden_however_a_page_writes_it() {
        for written in [
            "mF3k/Tb+8.X==&'z",
            "mF3k%2FTb%2B8.X%3D%3D%26'z",
            "mF3k%2fTb%2b8%2eX%3d%3d%26%27z",
            "%6D%46%33%6B%2F%54%62%2B%38%2E%58%3D%3D%26%27%7A",
            "mF3k%252FTb%252B8.X%253D%253D%2526%2527z",
            r"mF3k\/Tb+8.X==\u0026\u0027z",
            r"mF3k\x2fTb\x2b8.X==\x26\'z",
            r"mF3k\\/Tb+8.X==&\\'z",
            "mF3k&sol;Tb&plus;8&period;X&equals;&equals;&amp;&apos;z",
            "mF3k&#47Tb&#x2B;8.X==&amp;amp;&#39;z",
            "mF3k%5C%2FTb+8.X==&'z",
            "mF3k%5C/Tb%5Cx2b8.X==&'z",
            "mF3k/Tb&#438.X==&'z",
        ] {
            let text = format!("<a href=\"/x?k={written}\">é");
            let shown = hidden("mF3k/Tb+8.X==&'z", &text);
            assert_eq!(shown, "<a href=\"/x?k=***\">é", "{written}");
        }
        assert_eq!(hidden("a%2Fb c%", "a%2Fb c% a%252Fb+c%25"), "*** ***");
    }

    #[test]
    fn the_start_of_a_value_is_hidden_where_the_text_is_cut() {
        for written in [
            "mF3k/Tb+8v…",
            "mF3k%2FTb%2B…",
            "mF3k%2FTb%2…",
            "%6D%46%33%6B%…",
            "mF3k&sol;Tb&pl…",
            "mF3k…",
        ] {
            assert_eq!(
                hidden("mF3k/Tb+8vLwXr", &format!("k={written} b")),
                "k=***… b"
            );
        }
        for harmless in ["mF3…", "mF3k/ and more…", "100%…"] {
            assert_eq!(hidden("mF3k/Tb+8vLwXr", harmless), harmless);
        }
    }

    #[test]
    fn a_short_value_is_only_hidden_where_it_stands_alone() {
        let text = "/login?token=1 on 127.0.0.1:9101, contrast 1.16, 12.0pt (16px)";
        assert_eq!(
            hidden("1", text),
            "/login?token=*** on 127.0.0.1:9101, contrast 1.16, 12.0pt (16px)"
        );
        assert_eq!(
            hidden("hunt2", "/none/hunt2.xml is hunt2."),
            "/none/***.xml is ***."
        );
        assert_eq!(hidden("hunt2", "hunt25 hunt…"), "hunt25 hunt…");
    }
}
