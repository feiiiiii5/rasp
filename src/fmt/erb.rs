const STATEMENT: char = '\u{e000}';
const OUTPUT: char = '\u{e001}';

pub(super) fn format_yaml<E>(
    text: &str,
    format: impl Fn(&str) -> Result<String, E>,
) -> Result<String, E> {
    match format(text) {
        Ok(formatted) if rewrites_tags(text, &formatted) => Ok(text.to_owned()),
        Err(_) if without_tags(text).is_some_and(|plain| format(&plain).is_ok()) => {
            Ok(text.to_owned())
        }
        formatted => formatted,
    }
}

pub(super) fn leaves_as_written<E>(text: &str, format: impl Fn(&str) -> Result<String, E>) -> bool {
    text.contains("<%") && format(text).map_or(true, |formatted| rewrites_tags(text, &formatted))
}

fn rewrites_tags(text: &str, formatted: &str) -> bool {
    text != formatted
        && text.contains("<%")
        && (text.lines().any(holds_statements)
            || tag_lines(text).ne(tag_lines(formatted))
            || tags(text).ne(tags(formatted))
            || line_writers(text).ne(line_writers(formatted)))
}

fn holds_statements(line: &str) -> bool {
    let line = line.trim_start_matches('\u{feff}');
    (opens_tag(line) && !line.trim_start().starts_with("<%="))
        || marked(line).is_some_and(|marked| only_tags(&marked) && marked.contains(STATEMENT))
}

fn tags(mut text: &str) -> impl Iterator<Item = String> {
    std::iter::from_fn(move || {
        let (tag, rest) = text.split_once("<%")?.1.split_once("%>")?;
        text = rest;
        Some(tag.replace('\r', ""))
    })
}

fn tag_lines(text: &str) -> impl Iterator<Item = &str> {
    text.trim_start_matches('\u{feff}').lines().filter(|line| {
        line.contains("<%")
            && (opens_tag(line) || marked(line).is_some_and(|marked| only_tags(&marked)))
    })
}

fn line_writers(text: &str) -> impl Iterator<Item = usize> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter(|line| tags(line).any(|tag| tag.starts_with('=') && tag.contains("\\n")))
        .map(|line| line.len() - line.trim_start().len())
}

fn opens_tag(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("<%") && !line.contains("%>")
}

const fn is_tag(c: char) -> bool {
    c == STATEMENT || c == OUTPUT
}

fn only_tags(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && line.chars().all(|c| is_tag(c) || c.is_whitespace())
}

fn marked(text: &str) -> Option<String> {
    let mut marked = String::with_capacity(text.len());
    let mut rest = text.trim_start_matches('\u{feff}');
    let mut found = false;
    while let Some((before, after)) = rest.split_once("<%") {
        let (tag, after) = after.split_once("%>")?;
        marked.push_str(before);
        marked.push(if tag.starts_with('=') {
            OUTPUT
        } else {
            STATEMENT
        });
        rest = after;
        found = true;
    }
    marked.push_str(rest);
    found.then_some(marked)
}

fn without_tags(text: &str) -> Option<String> {
    marked(text).map(|marked| {
        marked
            .split_inclusive('\n')
            .filter(|line| !only_tags(line))
            .collect::<String>()
            .replace(STATEMENT, "")
            .replace(OUTPUT, "x")
    })
}

#[cfg(test)]
mod tests {
    use super::without_tags;

    #[test]
    fn tags_alone_on_a_line_go_with_the_line_and_the_others_become_values() {
        for (text, plain) in [
            ("a:\n<% if x %>\n  b: 1\n<% end %>\n", "a:\n  b: 1\n"),
            ("a: <%= x %>\r\n  <%= y %>\r\nb: 2\r\n", "a: x\r\nb: 2\r\n"),
            ("<% a\n b %>\nk_<%= n %>: <% c %>v\n", "k_x: v\n"),
            ("  <% a %> <% b %>\n\nc: d", "\nc: d"),
        ] {
            assert_eq!(without_tags(text).as_deref(), Some(plain), "{text:?}");
        }
    }

    #[test]
    fn text_without_a_whole_tag_is_not_a_template() {
        for text in ["a: b\n", "a: '<%'\n", "a: %>\n", "<% x %>\na: <% y\n"] {
            assert_eq!(without_tags(text), None, "{text:?}");
        }
    }
}
