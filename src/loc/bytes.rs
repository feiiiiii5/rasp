const fn is_space(byte: u8) -> bool {
    byte == b' ' || matches!(byte, b'\x09'..=b'\x0d')
}

pub(crate) fn tail(bytes: &[u8], from: usize) -> &[u8] {
    bytes.get(from..).unwrap_or_default()
}

pub(crate) fn span(bytes: &[u8], from: usize, to: usize) -> &[u8] {
    bytes.get(from..to).unwrap_or_default()
}

pub(crate) fn trim(bytes: &[u8]) -> &[u8] {
    let Some(start) = bytes.iter().position(|b| !is_space(*b)) else {
        return &[];
    };
    let end = bytes
        .iter()
        .rposition(|b| !is_space(*b))
        .map_or(bytes.len(), |end| end.max(start) + 1);
    span(bytes, start, end)
}

pub(crate) fn trim_start(bytes: &[u8]) -> &[u8] {
    bytes
        .iter()
        .position(|b| !is_space(*b))
        .map_or(&[], |start| tail(bytes, start))
}

pub(crate) fn is_blank(bytes: &[u8]) -> bool {
    bytes.iter().all(|b| is_space(*b))
}

pub(crate) fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && memchr::memmem::find(haystack, needle).is_some()
}

pub(crate) fn trim_outer_lines(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|c| *c == b'\n' || !is_space(*c))
        .map_or(0, |i| (i + 1).min(bytes.len().saturating_sub(1)));
    let end = bytes
        .iter()
        .rposition(|c| *c == b'\n' || !is_space(*c))
        .map_or_else(
            || bytes.len().saturating_sub(1),
            |i| {
                if i > 0 && bytes.get(i - 1) == Some(&b'\r') && bytes.get(i) == Some(&b'\n') {
                    i - 1
                } else {
                    i
                }
            },
        );
    if tail(bytes, start).is_empty() {
        return &[];
    }
    bytes.get(start..=end).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{trim, trim_outer_lines};

    #[test]
    fn trims_like_tokei() {
        assert!(trim(b"  \r\n").is_empty(), "blank");
        assert_eq!(trim(b" hi "), b"hi", "both ends");
        assert_eq!(trim_outer_lines(b"\ra "), b"", "cr");
        assert_eq!(trim_outer_lines(b"\r\na "), b"a", "crlf");
        assert_eq!(trim_outer_lines(b" "), b" ", "space");
    }
}
