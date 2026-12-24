use std::collections::HashMap;

const SCHEMES: [&[u8]; 7] = [
    b"file", b"ftp", b"gopher", b"http", b"https", b"mailto", b"nntp",
];
const SHORTEST_URL: usize = 7;

pub(super) fn is_scheme(text: &[u8]) -> bool {
    SCHEMES.contains(&text)
}

const fn is_host_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'@' | b'-' | b'.' | b'[' | b']' | b':')
}

const fn is_inner_punctuation(c: u8) -> bool {
    matches!(c, b'.' | b',' | b':' | b';' | b'?' | b'!')
}

const fn is_path_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            b'$' | b'\'' | b'(' | b')' | b'*' | b'+' | b'&' | b'#' | b'=' | b'@'
        )
        || matches!(
            c,
            b'~' | b'_' | b'/' | b'-' | b'[' | b']' | b'{' | b'}' | b'%'
        )
}

pub(super) struct UrlScanner<'a> {
    text: &'a [u8],
    closing_brackets: Option<HashMap<usize, usize>>,
}

impl<'a> UrlScanner<'a> {
    pub(super) const fn new(text: &'a [u8]) -> Self {
        Self {
            text,
            closing_brackets: None,
        }
    }

    pub(super) fn url_end(&mut self, start: usize) -> Option<usize> {
        let candidate = &self.text[start..];
        if candidate.len() < SHORTEST_URL {
            return None;
        }
        let colon = 3 + candidate[3..SHORTEST_URL].iter().position(|&c| c == b':')?;
        if !candidate[colon..].starts_with(b"://") || !is_scheme(&candidate[..colon]) {
            return None;
        }
        self.host_end(start + colon + 3)
            .map(|host_end| self.path_end(host_end))
    }

    fn host_end(&self, start: usize) -> Option<usize> {
        let host = &self.text[start..];
        if !host
            .first()
            .is_some_and(|&c| is_host_byte(c) && !is_inner_punctuation(c))
        {
            return None;
        }
        let length = host
            .iter()
            .position(|&c| !is_host_byte(c))
            .unwrap_or(host.len());
        host[..length]
            .iter()
            .rposition(|&c| !is_inner_punctuation(c))
            .map(|last| start + last + 1)
    }

    fn path_end(&mut self, start: usize) -> usize {
        let mut end = start;
        let mut next = start;
        while let Some(&c) = self.text.get(next) {
            if is_inner_punctuation(c) {
                next += 1;
                continue;
            }
            let last = match c {
                b'(' | b'[' | b'{' => self.closing_bracket(next),
                b')' | b']' | b'}' => None,
                _ => is_path_byte(c).then_some(next),
            };
            let Some(last) = last else {
                break;
            };
            next = last + 1;
            end = next;
        }
        end
    }

    fn closing_bracket(&mut self, open: usize) -> Option<usize> {
        self.closing_brackets
            .get_or_insert_with(|| match_brackets(self.text))
            .get(&open)
            .copied()
    }
}

fn match_brackets(text: &[u8]) -> HashMap<usize, usize> {
    let mut closing = HashMap::new();
    let mut open: Vec<(usize, u8)> = Vec::new();
    for (index, &c) in text.iter().enumerate() {
        match c {
            b'(' => open.push((index, b')')),
            b'[' => open.push((index, b']')),
            b'{' => open.push((index, b'}')),
            b')' | b']' | b'}' => match open.pop() {
                Some((start, expected)) if expected == c => {
                    closing.insert(start, index);
                }
                _ => open.clear(),
            },
            _ if is_path_byte(c) || is_inner_punctuation(c) => {}
            _ => open.clear(),
        }
    }
    closing
}

#[cfg(test)]
mod tests {
    use super::UrlScanner;

    fn url(text: &str) -> Option<&str> {
        UrlScanner::new(text.as_bytes())
            .url_end(0)
            .map(|end| &text[..end])
    }

    #[test]
    fn finds_url_prefixes() {
        assert_eq!(url("https://go.dev/x."), Some("https://go.dev/x"));
        assert_eq!(url("http://a/(b)c) d"), Some("http://a/(b)c"));
        assert_eq!(url("http://a/(b"), Some("http://a/"));
        assert_eq!(url("http://.a"), None);
        assert_eq!(url("ftp://x"), Some("ftp://x"));
        assert_eq!(url("ssh://host"), None);
    }
}
