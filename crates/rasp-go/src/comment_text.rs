use crate::ast::CommentGroup;

pub(crate) fn is_directive(text: &str) -> bool {
    if ["line ", "extern ", "export "]
        .iter()
        .any(|prefix| text.starts_with(prefix))
    {
        return true;
    }
    let plain = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    match text.split_once(':') {
        Some((name, rest)) => {
            !name.is_empty()
                && name.as_bytes().iter().all(plain)
                && rest.as_bytes().first().is_some_and(plain)
        }
        None => false,
    }
}

fn content(text: &str) -> Option<&str> {
    let Some(after) = text.strip_prefix("//") else {
        return text.strip_prefix("/*")?.strip_suffix("*/");
    };
    match after.strip_prefix(' ') {
        None if is_directive(after) => None,
        None => Some(after),
        stripped => stripped,
    }
}

pub(crate) fn comment_text(group: &CommentGroup<'_>) -> String {
    let mut text = String::new();
    let mut blank = false;
    for line in group
        .list
        .iter()
        .filter_map(|comment| content(&comment.text))
        .flat_map(|content| content.split('\n'))
    {
        let line = line.trim_end_matches([' ', '\t', '\n', '\r']);
        if line.is_empty() {
            blank = !text.is_empty();
            continue;
        }
        if blank {
            text.push('\n');
            blank = false;
        }
        text.push_str(line);
        text.push('\n');
    }
    text
}
