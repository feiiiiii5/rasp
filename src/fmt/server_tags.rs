use std::sync::LazyLock;

use regex::Regex;

fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text).ok()
}

static NOT_SERVER_CODE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r#"(?is)<!--.*?-->|<script\s[^>]*?\btype\s*=\s*["']?[^"'\s>]*(?:template|tmpl|html|ejs|underscore)[^>]*>.*?</script\s*>"#,
    )
});
static MAKO_LINE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?m)^[ \t]*%[ \t]*end(?:if|for|while|try|with)[ \t]*\r?$"));

pub(super) fn has(html: &str) -> bool {
    MAKO_LINE.as_ref().is_some_and(|line| line.is_match(html))
        || html.contains("<%")
            && NOT_SERVER_CODE
                .as_ref()
                .is_some_and(|other| other.replace_all(html, "").contains("<%"))
}

#[cfg(test)]
mod tests {
    use super::has;

    #[test]
    fn code_that_runs_on_the_server_is_found() {
        for page in [
            "<p><%= name %></p>",
            "<%inherit file=\"main.html\" />\n<p>x</p>",
            "<script>\nvar a = JSON.parse('<%- data %>');\n</script>",
            "<ul>\n  % for item in items:\n  <li>x</li>\n  % endfor\n</ul>",
        ] {
            assert!(has(page), "{page}");
        }
    }

    #[test]
    fn templates_for_the_browser_and_comments_are_not_server_code() {
        for page in [
            "<!-- <% x %> -->\n<p>x</p>",
            "<script type=\"text/template\"><% if (a) { %>b<% } %></script>",
            "<script id=\"row\" type='text/x-tmpl'><%= a %></script>",
            "<p>50 % endif</p>",
        ] {
            assert!(!has(page), "{page}");
        }
    }
}
