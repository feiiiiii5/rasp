use super::chars::{is_punctuation, is_upper};
use super::inline::identifier_end;

const STANDARD_PACKAGES: [&str; 41] = [
    "bufio", "bytes", "cmp", "context", "crypto", "embed", "encoding", "errors", "expvar", "flag",
    "fmt", "hash", "html", "image", "io", "iter", "log", "maps", "math", "mime", "net", "os",
    "path", "plugin", "reflect", "regexp", "runtime", "slices", "sort", "strconv", "strings",
    "structs", "sync", "syscall", "testing", "time", "unicode", "unique", "unsafe", "uuid", "weak",
];

pub(super) fn is_doc_link(text: &str, before: &str, after: &str) -> bool {
    let detached = before.chars().next_back().is_none_or(is_boundary)
        && after.chars().next().is_none_or(is_boundary);
    if !detached {
        return false;
    }
    let text = text.strip_prefix('*').unwrap_or(text);
    let package = match split_name(text) {
        Some(scope) => split_name(scope).unwrap_or(scope),
        None => text,
    };
    is_package(package)
}

fn is_boundary(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n') || is_punctuation(c)
}

fn split_name(text: &str) -> Option<&str> {
    let (scope, name) = text.rsplit_once('.').unwrap_or(("", text));
    let exported = name.starts_with(is_upper) && identifier_end(name, 0) == Some(name.len());
    exported.then_some(scope)
}

fn is_package(path: &str) -> bool {
    if !path.contains('/') {
        return STANDARD_PACKAGES.binary_search(&path).is_ok();
    }
    !path.starts_with('-') && path.split('/').all(is_import_path_element)
}

fn is_import_path_element(element: &str) -> bool {
    !element.is_empty()
        && !element.starts_with('.')
        && !element.ends_with('.')
        && element
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-.~_+".contains(&c))
}

#[cfg(test)]
mod tests {
    use super::{STANDARD_PACKAGES, is_doc_link};

    #[test]
    fn standard_packages_are_sorted() {
        assert!(STANDARD_PACKAGES.is_sorted());
    }

    #[test]
    fn recognizes_packages_and_symbols() {
        assert!(is_doc_link("math", "", ""));
        assert!(is_doc_link("*bytes.Buffer.Write", "(", ")"));
        assert!(is_doc_link("example.com/x.Name", " ", "\n"));
        assert!(!is_doc_link("math", "a", ""));
        assert!(!is_doc_link("Name", "", ""));
        assert!(!is_doc_link("a//b", "", ""));
    }
}
