mod input;

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::fmt::{self, Display, Formatter};
use std::path::{Component, Path, Prefix};
use std::sync::OnceLock;

use aho_corasick::AhoCorasick;

use self::input::{basename, dirname, remove_extension};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Token {
    Placeholder,
    Basename,
    Parent,
    NoExt,
    BasenameNoExt,
    Text(String),
}

impl Display for Token {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Placeholder => f.write_str("{}"),
            Self::Basename => f.write_str("{/}"),
            Self::Parent => f.write_str("{//}"),
            Self::NoExt => f.write_str("{.}"),
            Self::BasenameNoExt => f.write_str("{/.}"),
            Self::Text(string) => f.write_str(string),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FormatTemplate {
    Tokens(Vec<Token>),
    Text(String),
}

static PLACEHOLDERS: OnceLock<Option<AhoCorasick>> = OnceLock::new();

impl FormatTemplate {
    pub(crate) const fn has_tokens(&self) -> bool {
        matches!(self, Self::Tokens(_))
    }

    pub(crate) fn parse(fmt: &str) -> Self {
        const BRACE_LEN: usize = '{'.len_utf8();
        let mut tokens = Vec::new();
        let mut remaining = fmt;
        let mut buf = String::new();
        let placeholders = PLACEHOLDERS.get_or_init(|| {
            AhoCorasick::new(["{{", "}}", "{}", "{/}", "{//}", "{.}", "{/.}"]).ok()
        });
        let Some(placeholders) = placeholders else {
            return Self::Text(fmt.to_owned());
        };
        while let Some(m) = placeholders.find(remaining) {
            let after = remaining.get(m.end()..).unwrap_or_default();
            let token = token_from_pattern_id(m.pattern().as_u32());
            match token {
                None => {
                    buf += remaining.get(..m.start() + BRACE_LEN).unwrap_or_default();
                    remaining = after;
                }
                Some(token) if !after.starts_with('}') => {
                    buf += remaining.get(..m.start()).unwrap_or_default();
                    if !buf.is_empty() {
                        tokens.push(Token::Text(std::mem::take(&mut buf)));
                    }
                    tokens.push(token);
                    remaining = after;
                }
                Some(_) => {
                    buf += remaining.get(..m.end()).unwrap_or_default();
                    remaining = remaining.get(m.end() + BRACE_LEN..).unwrap_or_default();
                }
            }
        }
        if !remaining.is_empty() {
            buf += remaining;
        }
        if tokens.is_empty() {
            return Self::Text(buf);
        }
        if !buf.is_empty() {
            tokens.push(Token::Text(buf));
        }
        Self::Tokens(tokens)
    }

    pub(crate) fn generate(
        &self,
        path: impl AsRef<Path>,
        path_separator: Option<&str>,
    ) -> OsString {
        use Token::{Basename, BasenameNoExt, NoExt, Parent, Placeholder, Text};
        let path = path.as_ref();

        match self {
            Self::Tokens(tokens) => {
                let mut s = OsString::new();
                for token in tokens {
                    match token {
                        Basename => s.push(Self::replace_separator(basename(path), path_separator)),
                        BasenameNoExt => s.push(Self::replace_separator(
                            &remove_extension(basename(path).as_ref()),
                            path_separator,
                        )),
                        NoExt => s.push(Self::replace_separator(
                            &remove_extension(path),
                            path_separator,
                        )),
                        Parent => s.push(Self::replace_separator(&dirname(path), path_separator)),
                        Placeholder => {
                            s.push(Self::replace_separator(path.as_ref(), path_separator));
                        }
                        Text(string) => s.push(string),
                    }
                }
                s
            }
            Self::Text(text) => OsString::from(text),
        }
    }

    fn replace_separator<'a>(path: &'a OsStr, path_separator: Option<&str>) -> Cow<'a, OsStr> {
        let Some(path_separator) = path_separator else {
            return Cow::Borrowed(path);
        };
        let mut out = OsString::with_capacity(path.len());
        let mut components = Path::new(path).components().peekable();

        while let Some(comp) = components.next() {
            match comp {
                Component::Prefix(prefix) => {
                    if let Prefix::UNC(server, share) = prefix.kind() {
                        out.push(path_separator);
                        out.push(path_separator);
                        out.push(server);
                        out.push(path_separator);
                        out.push(share);
                    } else {
                        out.push(comp.as_os_str());
                    }
                }

                Component::RootDir => out.push(path_separator),

                _ => {
                    out.push(comp.as_os_str());
                    if components.peek().is_some() {
                        out.push(path_separator);
                    }
                }
            }
        }
        Cow::Owned(out)
    }
}

const fn token_from_pattern_id(id: u32) -> Option<Token> {
    match id {
        2 => Some(Token::Placeholder),
        3 => Some(Token::Basename),
        4 => Some(Token::Parent),
        5 => Some(Token::NoExt),
        6 => Some(Token::BasenameNoExt),
        _ => None,
    }
}

#[cfg(test)]
mod fmt_tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn parse_no_placeholders() {
        let templ = FormatTemplate::parse("This string has no placeholders");
        assert_eq!(
            templ,
            FormatTemplate::Text("This string has no placeholders".into())
        );
    }

    #[test]
    fn parse_only_brace_escapes() {
        let templ = FormatTemplate::parse("This string only has escapes like {{ and }}");
        assert_eq!(
            templ,
            FormatTemplate::Text("This string only has escapes like { and }".into())
        );
    }

    #[test]
    fn all_placeholders() {
        use Token::*;

        let templ = FormatTemplate::parse(
            "{{path={} \
            basename={/} \
            parent={//} \
            noExt={.} \
            basenameNoExt={/.} \
            }}",
        );
        assert_eq!(
            templ,
            FormatTemplate::Tokens(vec![
                Text("{path=".into()),
                Placeholder,
                Text(" basename=".into()),
                Basename,
                Text(" parent=".into()),
                Parent,
                Text(" noExt=".into()),
                NoExt,
                Text(" basenameNoExt=".into()),
                BasenameNoExt,
                Text(" }".into()),
            ])
        );

        let path: PathBuf = ["a", "folder", "file.txt"].iter().collect();

        let expanded = templ.generate(&path, Some("/")).into_string().unwrap();

        assert_eq!(
            expanded,
            "{path=a/folder/file.txt \
            basename=file.txt \
            parent=a/folder \
            noExt=a/folder/file \
            basenameNoExt=file }"
        );
    }
}
