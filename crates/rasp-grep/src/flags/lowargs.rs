use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use {
    bstr::{BString, ByteVec},
    grep::printer::{HyperlinkFormat, UserColorSpec},
};

#[derive(Debug, Default)]
pub(crate) struct LowArgs {
    pub(crate) special: Option<SpecialMode>,
    pub(crate) mode: Mode,
    pub(crate) inputs: Vec<InputSource>,
    pub(crate) patterns: Vec<PatternSource>,

    pub(crate) binary: BinaryMode,
    pub(crate) boundary: Option<BoundaryMode>,
    pub(crate) buffer: BufferMode,
    pub(crate) byte_offset: bool,
    pub(crate) case: CaseMode,
    pub(crate) color: ColorChoice,
    pub(crate) colors: Vec<UserColorSpec>,
    pub(crate) column: Option<bool>,
    pub(crate) context: ContextMode,
    pub(crate) context_separator: ContextSeparator,
    pub(crate) crlf: bool,
    pub(crate) dfa_size_limit: Option<usize>,
    pub(crate) encoding: EncodingMode,
    pub(crate) engine: EngineChoice,
    pub(crate) field_context_separator: FieldContextSeparator,
    pub(crate) field_match_separator: FieldMatchSeparator,
    pub(crate) fixed_strings: bool,
    pub(crate) follow: bool,
    pub(crate) glob_case_insensitive: bool,
    pub(crate) globs: Vec<String>,
    pub(crate) heading: Option<bool>,
    pub(crate) hidden: bool,
    pub(crate) hostname_bin: Option<PathBuf>,
    pub(crate) hyperlink_format: HyperlinkFormat,
    pub(crate) iglobs: Vec<String>,
    pub(crate) ignore_file: Vec<PathBuf>,
    pub(crate) ignore_file_case_insensitive: bool,
    pub(crate) include_zero: bool,
    pub(crate) invert_match: bool,
    pub(crate) line_number: Option<bool>,
    pub(crate) logging: Option<LoggingMode>,
    pub(crate) max_bytes: Option<u64>,
    pub(crate) max_columns: Option<u64>,
    pub(crate) max_columns_preview: bool,
    pub(crate) max_count: Option<u64>,
    pub(crate) max_depth: Option<usize>,
    pub(crate) max_filesize: Option<u64>,
    pub(crate) mmap: MmapMode,
    pub(crate) multiline: bool,
    pub(crate) multiline_dotall: bool,
    pub(crate) no_config: bool,
    pub(crate) no_ignore_dot: bool,
    pub(crate) no_ignore_exclude: bool,
    pub(crate) no_ignore_files: bool,
    pub(crate) no_ignore_global: bool,
    pub(crate) no_ignore_messages: bool,
    pub(crate) no_ignore_parent: bool,
    pub(crate) no_ignore_vcs: bool,
    pub(crate) no_messages: bool,
    pub(crate) no_require_git: bool,
    pub(crate) no_unicode: bool,
    pub(crate) null: bool,
    pub(crate) null_data: bool,
    pub(crate) one_file_system: bool,
    pub(crate) only_matching: bool,
    pub(crate) path_separator: Option<u8>,
    pub(crate) pre: Option<PathBuf>,
    pub(crate) pre_glob: Vec<String>,
    pub(crate) quiet: bool,
    pub(crate) regex_size_limit: Option<usize>,
    pub(crate) replace: Option<BString>,
    pub(crate) search_zip: bool,
    pub(crate) sort: Option<SortMode>,
    pub(crate) stats: bool,
    pub(crate) stop_on_nonmatch: bool,
    pub(crate) threads: Option<usize>,
    pub(crate) trim: bool,
    pub(crate) type_changes: Vec<TypeChange>,
    pub(crate) unrestricted: usize,
    pub(crate) vimgrep: bool,
    pub(crate) with_filename: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SpecialMode {
    HelpShort,

    HelpLong,

    VersionShort,

    VersionLong,

    VersionPCRE2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mode {
    Search(SearchMode),

    Files,

    Types,

    Generate(GenerateMode),
}

impl Default for Mode {
    fn default() -> Mode {
        Mode::Search(SearchMode::Standard)
    }
}

impl Mode {
    pub(crate) fn update(&mut self, new: Mode) {
        match *self {
            Mode::Search(_) => *self = new,
            _ => {
                if !matches!(*self, Mode::Search(_)) {
                    *self = new;
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SearchMode {
    Standard,

    FilesWithMatches,

    FilesWithoutMatch,

    Count,

    CountMatches,

    Json,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GenerateMode {
    Man,

    CompleteBash,

    CompleteZsh,

    CompleteFish,

    CompleteNushell,

    CompletePowerShell,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) enum BinaryMode {
    #[default]
    Auto,

    SearchAndSuppress,

    AsText,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum BoundaryMode {
    Line,

    Word,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) enum BufferMode {
    #[default]
    Auto,

    Line,

    Block,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) enum CaseMode {
    #[default]
    Sensitive,

    Insensitive,

    Smart,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) enum ColorChoice {
    Never,

    #[default]
    Auto,

    Always,

    Ansi,
}

impl ColorChoice {
    pub(crate) fn to_termcolor(&self) -> termcolor::ColorChoice {
        match *self {
            ColorChoice::Never => termcolor::ColorChoice::Never,
            ColorChoice::Auto => termcolor::ColorChoice::Auto,
            ColorChoice::Always => termcolor::ColorChoice::Always,
            ColorChoice::Ansi => termcolor::ColorChoice::AlwaysAnsi,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ContextMode {
    Passthru,

    Limited(ContextModeLimited),
}

impl Default for ContextMode {
    fn default() -> ContextMode {
        ContextMode::Limited(ContextModeLimited::default())
    }
}

impl ContextMode {
    pub(crate) fn set_before(&mut self, lines: usize) {
        match *self {
            ContextMode::Passthru => {
                *self = ContextMode::Limited(ContextModeLimited {
                    before: Some(lines),
                    after: None,
                    both: None,
                })
            }
            ContextMode::Limited(ContextModeLimited { ref mut before, .. }) => {
                *before = Some(lines)
            }
        }
    }

    pub(crate) fn set_after(&mut self, lines: usize) {
        match *self {
            ContextMode::Passthru => {
                *self = ContextMode::Limited(ContextModeLimited {
                    before: None,
                    after: Some(lines),
                    both: None,
                })
            }
            ContextMode::Limited(ContextModeLimited { ref mut after, .. }) => *after = Some(lines),
        }
    }

    pub(crate) fn set_both(&mut self, lines: usize) {
        match *self {
            ContextMode::Passthru => {
                *self = ContextMode::Limited(ContextModeLimited {
                    before: None,
                    after: None,
                    both: Some(lines),
                })
            }
            ContextMode::Limited(ContextModeLimited { ref mut both, .. }) => *both = Some(lines),
        }
    }

    #[cfg(test)]
    pub(crate) fn get_limited(&self) -> (usize, usize) {
        match *self {
            ContextMode::Passthru => unreachable!("context mode is passthru"),
            ContextMode::Limited(ref limited) => limited.get(),
        }
    }
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct ContextModeLimited {
    before: Option<usize>,
    after: Option<usize>,
    both: Option<usize>,
}

impl ContextModeLimited {
    pub(crate) fn get(&self) -> (usize, usize) {
        let (mut before, mut after) = self.both.map(|lines| (lines, lines)).unwrap_or((0, 0));

        if let Some(lines) = self.before {
            before = lines;
        }
        if let Some(lines) = self.after {
            after = lines;
        }
        (before, after)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ContextSeparator(Option<BString>);

impl Default for ContextSeparator {
    fn default() -> ContextSeparator {
        ContextSeparator(Some(BString::from("--")))
    }
}

impl ContextSeparator {
    pub(crate) fn new(os: &OsStr) -> anyhow::Result<ContextSeparator> {
        let Some(string) = os.to_str() else {
            anyhow::bail!(
                "separator must be valid UTF-8 (use escape sequences \
                 to provide a separator that is not valid UTF-8)"
            )
        };
        Ok(ContextSeparator(Some(Vec::unescape_bytes(string).into())))
    }

    pub(crate) fn disabled() -> ContextSeparator {
        ContextSeparator(None)
    }

    pub(crate) fn into_bytes(self) -> Option<Vec<u8>> {
        self.0.map(|sep| sep.into())
    }
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) enum EncodingMode {
    #[default]
    Auto,

    Some(grep::searcher::Encoding),

    Disabled,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) enum EngineChoice {
    #[default]
    Default,

    Auto,

    PCRE2,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FieldContextSeparator(BString);

impl Default for FieldContextSeparator {
    fn default() -> FieldContextSeparator {
        FieldContextSeparator(BString::from("-"))
    }
}

impl FieldContextSeparator {
    pub(crate) fn new(os: &OsStr) -> anyhow::Result<FieldContextSeparator> {
        let Some(string) = os.to_str() else {
            anyhow::bail!(
                "separator must be valid UTF-8 (use escape sequences \
                 to provide a separator that is not valid UTF-8)"
            )
        };
        Ok(FieldContextSeparator(Vec::unescape_bytes(string).into()))
    }

    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.0.into()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FieldMatchSeparator(BString);

impl Default for FieldMatchSeparator {
    fn default() -> FieldMatchSeparator {
        FieldMatchSeparator(BString::from(":"))
    }
}

impl FieldMatchSeparator {
    pub(crate) fn new(os: &OsStr) -> anyhow::Result<FieldMatchSeparator> {
        let Some(string) = os.to_str() else {
            anyhow::bail!(
                "separator must be valid UTF-8 (use escape sequences \
                 to provide a separator that is not valid UTF-8)"
            )
        };
        Ok(FieldMatchSeparator(Vec::unescape_bytes(string).into()))
    }

    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.0.into()
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum LoggingMode {
    Debug,
    Trace,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) enum MmapMode {
    #[default]
    Auto,

    AlwaysTryMmap,

    Never,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum InputSource {
    PositionalArgument(OsString),

    LineTerminated(PathBuf),

    NulTerminated(PathBuf),
}

impl InputSource {
    pub(crate) fn is_stdin(&self) -> bool {
        match self {
            InputSource::PositionalArgument(osarg) => osarg == OsStr::new("-"),
            InputSource::LineTerminated(path) => path == Path::new("-"),
            InputSource::NulTerminated(path) => path == Path::new("-"),
        }
    }

    pub(crate) fn flag(&self) -> Option<&str> {
        match self {
            InputSource::PositionalArgument(_) => None,
            InputSource::LineTerminated(_) => Some("--in"),
            InputSource::NulTerminated(_) => Some("--in0"),
        }
    }

    pub(crate) fn is_optional_flag(&self) -> bool {
        match self {
            InputSource::PositionalArgument(_) => false,
            InputSource::LineTerminated(_) => true,
            InputSource::NulTerminated(_) => true,
        }
    }
}

impl std::fmt::Display for InputSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_stdin() {
            write!(f, "stdin")
        } else {
            match self {
                InputSource::PositionalArgument(osarg) => {
                    write!(f, "{}", osarg.to_string_lossy())
                }
                InputSource::LineTerminated(path) => {
                    write!(f, "{}", path.display())
                }
                InputSource::NulTerminated(path) => {
                    write!(f, "{}", path.display())
                }
            }
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum PatternSource {
    Regexp(String),

    File(PathBuf),
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct SortMode {
    pub(crate) reverse: bool,

    pub(crate) kind: SortModeKind,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum SortModeKind {
    Path,

    LastModified,

    LastAccessed,

    Created,
}

impl SortMode {
    pub(crate) fn supported(&self) -> anyhow::Result<()> {
        match self.kind {
            SortModeKind::Path => Ok(()),
            SortModeKind::LastModified => {
                let md = std::env::current_exe()
                    .and_then(|p| p.metadata())
                    .and_then(|md| md.modified());
                let Err(err) = md else { return Ok(()) };
                anyhow::bail!("sorting by last modified isn't supported: {err}");
            }
            SortModeKind::LastAccessed => {
                let md = std::env::current_exe()
                    .and_then(|p| p.metadata())
                    .and_then(|md| md.accessed());
                let Err(err) = md else { return Ok(()) };
                anyhow::bail!("sorting by last accessed isn't supported: {err}");
            }
            SortModeKind::Created => {
                let md = std::env::current_exe()
                    .and_then(|p| p.metadata())
                    .and_then(|md| md.created());
                let Err(err) = md else { return Ok(()) };
                anyhow::bail!("sorting by creation time isn't supported: {err}");
            }
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum TypeChange {
    Clear { name: String },

    Add { def: String },

    Select { name: String },

    Negate { name: String },
}
