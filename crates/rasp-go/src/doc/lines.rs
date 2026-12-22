pub(super) fn is_indented(line: &str) -> bool {
    line.starts_with([' ', '\t'])
}

pub(super) fn leading_space(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn common_prefix<'a>(left: &'a str, right: &str) -> &'a str {
    let length = left
        .bytes()
        .zip(right.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    &left[..length]
}

fn trim_empty_lines<'s, 'a>(mut lines: &'s [&'a str]) -> &'s [&'a str] {
    while let [first, rest @ ..] = lines
        && first.is_empty()
    {
        lines = rest;
    }
    while let [rest @ .., last] = lines
        && last.is_empty()
    {
        lines = rest;
    }
    lines
}

pub(super) fn unindent<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let lines = trim_empty_lines(lines);
    let prefix = lines
        .iter()
        .filter(|line| !line.is_empty())
        .map(|line| leading_space(line))
        .reduce(common_prefix)
        .unwrap_or_default();
    let unindented: Vec<&str> = lines
        .iter()
        .map(|line| line.strip_prefix(prefix).unwrap_or(line))
        .map(|line| if line.trim().is_empty() { "" } else { line })
        .collect();
    trim_empty_lines(&unindented).to_vec()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ListMarker<'a> {
    pub(super) number: &'a str,
    pub(super) rest: &'a str,
}

pub(super) fn list_marker(line: &str) -> Option<ListMarker<'_>> {
    let line = line.trim();
    let (number, rest) = if let Some(rest) = line.strip_prefix(['\u{2022}', '*', '+', '-']) {
        ("", rest)
    } else {
        let after = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let number = &line[..line.len() - after.len()];
        if number.is_empty() {
            return None;
        }
        (number, after.strip_prefix(['.', ')'])?)
    };
    (is_indented(rest) && !rest.trim().is_empty()).then_some(ListMarker { number, rest })
}

pub(super) fn is_list(line: &str) -> bool {
    list_marker(line).is_some()
}
