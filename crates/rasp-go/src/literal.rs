use std::borrow::Cow;

pub(crate) fn unquote(quoted: &str) -> Option<Cow<'_, [u8]>> {
    let quote = quoted.as_bytes().first()?;
    let inner = quoted
        .strip_prefix(char::from(*quote))?
        .strip_suffix(char::from(*quote))?;
    match quote {
        b'`' if !inner.contains('`') => Some(if inner.contains('\r') {
            Cow::Owned(inner.replace('\r', "").into_bytes())
        } else {
            Cow::Borrowed(inner.as_bytes())
        }),
        b'"' if !inner.contains('\n') => {
            if inner.contains(['\\', '"']) {
                unescape(inner).map(Cow::Owned)
            } else {
                Some(Cow::Borrowed(inner.as_bytes()))
            }
        }
        _ => None,
    }
}

fn unescape(inner: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(inner.len());
    let mut rest = inner.chars();
    while let Some(c) = rest.next() {
        if c == '"' {
            return None;
        }
        if c != '\\' {
            out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
            continue;
        }
        let escape = rest.next()?;
        match escape {
            'a' => out.push(7),
            'b' => out.push(8),
            'f' => out.push(12),
            'n' => out.push(b'\n'),
            'r' => out.push(b'\r'),
            't' => out.push(b'\t'),
            'v' => out.push(11),
            '\\' | '"' => out.push(escape as u8),
            '0'..='7' => {
                let mut value = escape.to_digit(8)?;
                for _ in 0..2 {
                    value = value * 8 + rest.next()?.to_digit(8)?;
                }
                out.push(u8::try_from(value).ok()?);
            }
            'x' | 'u' | 'U' => {
                let digits = match escape {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let mut value = 0u32;
                for _ in 0..digits {
                    value = value.checked_mul(16)? + rest.next()?.to_digit(16)?;
                }
                if escape == 'x' {
                    out.push(u8::try_from(value).ok()?);
                } else {
                    let c = char::from_u32(value)?;
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
            }
            _ => return None,
        }
    }
    Some(out)
}
