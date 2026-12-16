use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::anyhow;
use clap::{
    Arg, ArgAction, ArgGroup, ArgMatches, Args, Command, ValueEnum, builder::ArgPredicate,
    error::ErrorKind, value_parser,
};
use normpath::PathExt;

use crate::files::exec::CommandSet;
use crate::files::filesystem;
#[cfg(unix)]
use crate::files::filter::OwnerFilter;
use crate::files::filter::SizeFilter;

#[derive(Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLI flags map naturally to bools"
)]
#[command(
    group(ArgGroup::new("execs").args(["exec", "exec_batch", "list_details"]).conflicts_with_all([
            "max_results", "quiet", "max_one_result"])),
)]
pub(crate) struct FilesArgs {
    #[arg(
        long,
        short = 'H',
        help = "Search hidden files and directories",
        long_help = "Include hidden directories and files in the search results (default: hidden files and directories are skipped). Files and directories are considered to be hidden if their name starts with a `.` sign (dot). Any files or directories that are ignored due to the rules described by --no-ignore are still ignored unless otherwise specified. The flag can be overridden with --no-hidden.",
        default_value_ifs([
            ("no_hidden", ArgPredicate::IsPresent, Some("false")),
            ("rg_alias_hidden_ignore", ArgPredicate::IsPresent, Some("true")),
        ])
    )]
    pub(crate) hidden: bool,

    #[arg(help = "Overrides --hidden", long, overrides_with = "hidden", hide = true, action = ArgAction::SetTrue)]
    no_hidden: (),

    #[arg(
        long,
        short = 'I',
        help = "Do not respect .(git|rasp files|rasp)ignore files",
        long_help = "Show search results from files and directories that would otherwise be ignored by '.gitignore', '.ignore', '.fdignore', '.raspignore', or the global ignore file. The flag can be overridden with --ignore.",
        default_value_ifs([
            ("ignore", ArgPredicate::IsPresent, Some("false")),
            ("rg_alias_hidden_ignore", ArgPredicate::IsPresent, Some("true")),
        ])
    )]
    pub(crate) no_ignore: bool,

    #[arg(help = "Overrides --no-ignore", long, overrides_with = "no_ignore", hide = true, action = ArgAction::SetTrue)]
    ignore: (),

    #[arg(
        long,
        hide_short_help = true,
        help = "Do not respect .gitignore files",
        long_help = "Show search results from files and directories that would otherwise be ignored by '.gitignore' files. The flag can be overridden with --ignore-vcs."
    )]
    pub(crate) no_ignore_vcs: bool,

    #[arg(help = "Overrides --no-ignore-vcs", long, overrides_with = "no_ignore_vcs", hide = true, action = ArgAction::SetTrue)]
    ignore_vcs: (),

    #[arg(
        help = "Do not require a git repository to respect gitignores. By default, rasp files will only respect global gitignore rules, .gitignore rules, and local exclude rules if rasp files detects that you are searching inside a git repository. This flag allows you to relax this restriction such that rasp files will respect all git related ignore rules regardless of whether you're searching in a git repository or not",
        long,
        overrides_with = "require_git",
        hide_short_help = true,
        long_help = "Do not require a git repository to respect gitignores. By default, rasp files will only respect global gitignore rules, .gitignore rules, and local exclude rules if rasp files detects that you are searching inside a git repository. This flag allows you to relax this restriction such that rasp files will respect all git related ignore rules regardless of whether you're searching in a git repository or not.

This flag can be disabled with --require-git."
    )]
    pub(crate) no_require_git: bool,

    #[arg(help = "Overrides --no-require-git", long, overrides_with = "no_require_git", hide = true, action = ArgAction::SetTrue)]
    require_git: (),

    #[arg(
        long,
        hide_short_help = true,
        help = "Do not respect .(git|rasp files|rasp)ignore files in parent directories",
        long_help = "Show search results from files and directories that would otherwise be ignored by '.gitignore', '.ignore', or '.fdignore', '.raspignore' files in parent directories. The flag can be overridden with --ignore-parent."
    )]
    pub(crate) no_ignore_parent: bool,

    #[arg(help = "Overrides --no-ignore-parent", long, overrides_with = "no_ignore_parent", hide = true, action = ArgAction::SetTrue)]
    ignore_parent: (),

    #[arg(help = "Do not respect the global ignore file", long, hide = true)]
    pub(crate) no_global_ignore_file: bool,

    #[arg(
        long = "unrestricted",
        short = 'u',
        hide_short_help = true,
        help = "Unrestricted search, alias for '--no-ignore --hidden'",
        long_help = "Perform an unrestricted search, including ignored and hidden files. This is an alias for '--no-ignore --hidden'."
    )]
    rg_alias_hidden_ignore: bool,

    #[arg(
        help = "Case-sensitive search (default: smart case)",
        long,
        short = 's',
        overrides_with("ignore_case"),
        long_help = "Perform a case-sensitive search. By default, rasp files uses case-insensitive \
                     searches, unless the pattern contains an uppercase character (smart \
                     case)."
    )]
    pub(crate) case_sensitive: bool,

    #[arg(
        long,
        short = 'i',
        overrides_with("case_sensitive"),
        help = "Case-insensitive search (default: smart case)",
        long_help = "Perform a case-insensitive search. By default, rasp files uses case-insensitive searches, unless the pattern contains an uppercase character (smart case)."
    )]
    pub(crate) ignore_case: bool,

    #[arg(
        long,
        short = 'g',
        conflicts_with("fixed_strings"),
        help = "Glob-based search (default: regular expression)",
        long_help = "Perform a glob-based search instead of a regular expression search."
    )]
    pub(crate) glob: bool,

    #[arg(
        long,
        overrides_with("glob"),
        hide_short_help = true,
        help = "Regular-expression based search (default)",
        long_help = "Perform a regular-expression based search (default). This can be used to override --glob."
    )]
    pub(crate) regex: bool,

    #[arg(
        long,
        short = 'F',
        alias = "literal",
        hide_short_help = true,
        help = "Treat pattern as literal string instead of regex",
        long_help = "Treat the pattern as a literal string instead of a regular expression. Note that this also performs substring comparison. If you want to match on an exact filename, consider using '--glob' or '--exact' instead."
    )]
    pub(crate) fixed_strings: bool,

    #[arg(
        long,
        conflicts_with_all(["glob", "fixed_strings"]),
        hide_short_help = true,
        help = "Match the entire filename exactly (literal, non-substring)",
        long_help = "Perform an exact match. This is equivalent to '--fixed-strings' but requires the pattern to match the entire filename (or path if '--full-path' is used), rather than a substring. Special regex characters in the pattern are treated as literal characters."
    )]
    pub(crate) exact: bool,

    #[arg(
        long = "and",
        value_name = "pattern",
        help = "Additional search patterns that need to be matched",
        long_help = "Add additional required search patterns, all of which must be matched. Multiple additional patterns can be specified. The patterns are regular expressions, unless '--glob' or '--fixed-strings' is used.",
        hide_short_help = true,
        allow_hyphen_values = true
    )]
    pub(crate) exprs: Option<Vec<String>>,

    #[arg(
        long,
        short = 'a',
        help = "Show absolute instead of relative paths",
        long_help = "Shows the full path starting from the root as opposed to relative paths. The flag can be overridden with --relative-path."
    )]
    pub(crate) absolute_path: bool,

    #[arg(help = "Overrides --absolute-path", long, overrides_with = "absolute_path", hide = true, action = ArgAction::SetTrue)]
    relative_path: (),

    #[arg(
        long,
        short = 'l',
        conflicts_with("absolute_path"),
        help = "Use a long listing format with file metadata",
        long_help = "Use a detailed listing format like 'ls -l'. This is basically an alias for '--exec-batch ls -l' with some additional 'ls' options. This can be used to see more metadata, to show symlink targets and to achieve a deterministic sort order."
    )]
    pub(crate) list_details: bool,

    #[arg(
        help = "Follow symbolic links",
        long,
        short = 'L',
        alias = "dereference",
        long_help = "By default, rasp files does not descend into symlinked directories. Using this \
                     flag, symbolic links are also traversed. \
                     Flag can be overridden with --no-follow."
    )]
    pub(crate) follow: bool,

    #[arg(help = "Overrides --follow", long, overrides_with = "follow", hide = true, action = ArgAction::SetTrue)]
    no_follow: (),

    #[arg(
        long,
        short = 'p',
        help = "Search full abs. path (default: filename only)",
        long_help = "By default, the search pattern is only matched against the filename (or directory name). Using this flag, the pattern is matched against the full (absolute) path. Example: rasp files --glob -p '**/.git/config'",
        verbatim_doc_comment
    )]
    pub(crate) full_path: bool,

    #[arg(
        long = "print0",
        short = '0',
        conflicts_with("list_details"),
        hide_short_help = true,
        help = "Separate search results by the null character",
        long_help = "Separate search results by the null character (instead of newlines). Useful for piping results to 'xargs'."
    )]
    pub(crate) null_separator: bool,

    #[arg(
        long,
        short = 'd',
        value_name = "depth",
        alias("maxdepth"),
        help = "Set maximum search depth (default: none)",
        long_help = "Limit the directory traversal to a given depth. By default, there is no limit on the search depth."
    )]
    max_depth: Option<usize>,

    #[arg(
        long,
        value_name = "depth",
        hide_short_help = true,
        alias("mindepth"),
        help = "Only show search results starting at the given depth.",
        long_help = "Only show search results starting at the given depth. See also: '--max-depth' and '--exact-depth'"
    )]
    min_depth: Option<usize>,

    #[arg(long, value_name = "depth", hide_short_help = true, conflicts_with_all(&["max_depth", "min_depth"]),
    help = "Only show search results at the exact given depth",
        long_help = "Only show search results at the exact given depth. This is an alias for '--min-depth <depth> --max-depth <depth>'.",
        )]
    exact_depth: Option<usize>,

    #[arg(
        long,
        short = 'E',
        value_name = "glob",
        help = "Exclude entries that match the given glob pattern",
        long_help = "Exclude files/directories that match the given glob pattern. This overrides any other ignore logic. Multiple exclude patterns can be specified.

Examples: {n}  --exclude '*.pyc' {n}  --exclude node_modules"
    )]
    pub(crate) exclude: Vec<String>,

    #[arg(help = "Do not traverse into directories that match the search criteria. If you want to exclude specific directories, use the '--exclude=…' option", long, hide_short_help = true, conflicts_with_all(&["size", "exact_depth"]),
        long_help = "Do not traverse into directories that match the search criteria. If you want to exclude specific directories, use the '--exclude=…' option.",
        )]
    pub(crate) prune: bool,

    #[arg(
        long = "type",
        short = 't',
        value_name = "filetype",
        hide_possible_values = true,
        value_enum,
        help = "Filter by type: file (f), directory (d/dir), symlink (l), \
                executable (x), empty (e), socket (s), pipe (p), \
                char-device (c), block-device (b)",
        long_help = "Filter the search by type: {n}  'f' or 'file':         regular files {n}  'd' or 'dir' or 'directory':    directories {n}  'l' or 'symlink':      symbolic links {n}  's' or 'socket':       socket {n}  'p' or 'pipe':         named pipe (FIFO) {n}  'b' or 'block-device': block device {n}  'c' or 'char-device':  character device {n}{n}  'x' or 'executable':   executables {n}  'e' or 'empty':        empty files or directories

This option can be specified more than once to include multiple file types. Searching for '--type file --type symlink' will show both regular files as well as symlinks. Note that the 'executable' and 'empty' filters work differently: '--type executable' implies '--type file' by default. And '--type empty' searches for empty files and directories, unless either '--type file' or '--type directory' is specified in addition.

Examples: {n}  - Only search for files: {n}      rasp files --type file … {n}      rasp files -tf … {n}  - Find both files and symlinks {n}      rasp files --type file --type symlink … {n}      rasp files -tf -tl … {n}  - Find executable files: {n}      rasp files --type executable {n}      rasp files -tx {n}  - Find empty files: {n}      rasp files --type empty --type file {n}      rasp files -te -tf {n}  - Find empty directories: {n}      rasp files --type empty --type directory {n}      rasp files -te -td"
    )]
    pub(crate) filetype: Option<Vec<FileType>>,

    #[arg(
        long = "extension",
        short = 'e',
        value_name = "ext",
        help = "Filter by extension",
        long_help = "Filter results by extension. By default, this matches all entry types (including directories whose names end with the extension). Use `--type` to restrict the search to specific types. Multiple extensions can be specified.

If you want to search for files without extension, you can use the regex '^[^.]+$' as a normal search pattern."
    )]
    pub(crate) extensions: Option<Vec<String>>,

    #[arg(long, short = 'S', value_parser = SizeFilter::from_string, allow_hyphen_values = true, verbatim_doc_comment, value_name = "size",
        help = "Limit results based on the size of files",
        long_help = "Limit results based on the size of files using the format <+-><NUM><UNIT>. '+': file size must be greater than or equal to this '-': file size must be less than or equal to this

If neither '+' nor '-' is specified, file size must be exactly equal to this. 'NUM':  The numeric size (e.g. 500) 'UNIT': The units for NUM. They are not case-sensitive. Allowed unit values: 'b':  bytes 'k':  kilobytes (base ten, 10^3 = 1000 bytes) 'm':  megabytes 'g':  gigabytes 't':  terabytes 'ki': kibibytes (base two, 2^10 = 1024 bytes) 'mi': mebibytes 'gi': gibibytes 'ti': tebibytes",
        verbatim_doc_comment,
        )]
    pub(crate) size: Vec<SizeFilter>,

    #[arg(
        long,
        alias("change-newer-than"),
        alias("newer"),
        alias("changed-after"),
        value_name = "date|dur",
        help = "Filter by file modification time (newer than)",
        long_help = "Filter results based on the file modification time. Files with modification times greater than the argument are returned. The argument can be provided as a specific point in time (YYYY-MM-DD HH:MM:SS or @timestamp) or as a duration (10h, 1d, 35min). If the time is not specified, it defaults to 00:00:00. '--change-newer-than', '--newer', or '--changed-after' can be used as aliases.

Examples: {n}    --changed-within 2weeks {n}    --change-newer-than '2018-10-27 10:00:00' {n}    --newer 2018-10-27 {n}    --changed-after 1day"
    )]
    pub(crate) changed_within: Option<String>,

    #[arg(
        long,
        alias("change-older-than"),
        alias("older"),
        value_name = "date|dur",
        help = "Filter by file modification time (older than)",
        long_help = "Filter results based on the file modification time. Files with modification times less than the argument are returned. The argument can be provided as a specific point in time (YYYY-MM-DD HH:MM:SS or @timestamp) or as a duration (10h, 1d, 35min). '--change-older-than' or '--older' can be used as aliases.

Examples: {n}    --changed-before '2018-10-27 10:00:00' {n}    --change-older-than 2weeks {n}    --older 2018-10-27"
    )]
    pub(crate) changed_before: Option<String>,

    #[cfg(unix)]
    #[arg(long, short = 'o', value_parser = OwnerFilter::from_string, value_name = "user:group",
        help = "Filter by owning user and/or group",
        long_help = "Filter files by their user and/or group. Format: [(user|uid)][:(group|gid)]. Either side is optional. Precede either side with a '!' to exclude files instead.

Examples: {n}    --owner john {n}    --owner :students {n}    --owner '!john:students'",
        )]
    pub(crate) owner: Option<OwnerFilter>,

    #[arg(
        long,
        value_name = "fmt",
        help = "Print results according to template",
        conflicts_with = "list_details",
        allow_hyphen_values = true
    )]
    pub(crate) format: Option<String>,

    #[command(flatten)]
    pub(crate) exec: Exec,

    #[arg(
        long,
        value_name = "size",
        hide_short_help = true,
        requires("exec_batch"),
        value_parser = value_parser!(usize),
        default_value_t,
        help = "Max number of arguments to run as a batch size with -X",
        long_help = "Maximum number of arguments to pass to the command given with -X. If the number of results is greater than the given size, the command given with -X is run again with remaining arguments. A batch size of zero means there is no limit (default), but note that batching might still happen due to OS restrictions on the maximum length of command lines.",
    )]
    pub(crate) batch_size: usize,

    #[arg(
        long,
        value_name = "path",
        hide_short_help = true,
        help = "Add a custom ignore-file in '.gitignore' format",
        long_help = "Add a custom ignore-file in '.gitignore' format. These files have a low precedence."
    )]
    pub(crate) ignore_file: Vec<PathBuf>,

    #[arg(
        long,
        short = 'c',
        value_enum,
        default_value_t = ColorWhen::Auto,
        value_name = "when",
        help = "When to use colors",
        long_help = "Declare when to use color for the pattern match output",
    )]
    pub(crate) color: ColorWhen,

    #[arg(
        long,
        alias = "hyper",
        value_name = "when",
        require_equals = true,
        value_enum,
        default_value_t = HyperlinkWhen::Never,
        default_missing_value = "auto",
        num_args = 0..=1,
        help = "Add hyperlinks to output paths"
    )]
    pub(crate) hyperlink: HyperlinkWhen,

    #[arg(
        help = "Ignore directories containing the named entry",
        long,
        value_name = "name"
    )]
    pub(crate) ignore_contain: Vec<String>,

    #[arg(help = "Set number of threads to use for searching & executing (default: number of available CPU cores, up to a maximum of 64)", long, short = 'j', value_name = "num", hide_short_help = true, value_parser = str::parse::<NonZeroUsize>)]
    pub(crate) threads: Option<NonZeroUsize>,

    #[arg(help = "Milliseconds to buffer before streaming search results to console", long_help = "Milliseconds to buffer before streaming search results to console

Amount of time in milliseconds to buffer, before streaming the search results to the console.", long, hide = true, value_parser = parse_millis)]
    pub(crate) max_buffer_time: Option<Duration>,

    #[arg(
        long,
        value_name = "count",
        hide_short_help = true,
        overrides_with("max_one_result"),
        help = "Limit the number of search results",
        long_help = "Limit the number of search results to 'count' and quit immediately."
    )]
    max_results: Option<usize>,

    #[arg(
        short = '1',
        hide_short_help = true,
        overrides_with("max_results"),
        help = "Limit search to a single result",
        long_help = "Limit the search to a single result and quit immediately. This is an alias for '--max-results=1'."
    )]
    max_one_result: bool,

    #[arg(
        long,
        short = 'q',
        alias = "has-results",
        hide_short_help = true,
        conflicts_with("max_results"),
        help = "Print nothing, exit code 0 if match found, 1 otherwise",
        long_help = "When the flag is present, the program does not print anything and will return with an exit code of 0 if there is at least one match. Otherwise, the exit code will be 1. '--has-results' can be used as an alias."
    )]
    pub(crate) quiet: bool,

    #[arg(
        long,
        hide_short_help = true,
        help = "Show filesystem errors",
        long_help = "Enable the display of filesystem errors for situations such as insufficient permissions or dead symlinks."
    )]
    pub(crate) show_errors: bool,

    #[arg(
        long,
        short = 'C',
        value_name = "path",
        hide_short_help = true,
        help = "Change current working directory",
        long_help = "Change the current working directory of rasp files to the provided path. This means that search results will be shown with respect to the given base path. Note that relative paths which are passed to rasp files via the positional <path> argument or the '--search-path' option will also be resolved relative to this directory."
    )]
    pub(crate) base_directory: Option<PathBuf>,

    #[arg(
        value_name = "pattern",
        help = "the search pattern (a regular expression, unless '--glob' is used; optional)",
        long_help = "the search pattern which is either a regular expression (default) or a glob pattern (if --glob is used). If no pattern has been specified, every entry is considered a match. If your pattern starts with a dash (-), make sure to pass '--' first, or it will be considered as a flag (rasp files -- '-foo')."
    )]
    pub(crate) pattern: Option<String>,

    #[arg(
        long,
        value_name = "separator",
        hide_short_help = true,
        help = "Set path separator when printing file paths",
        long_help = "Set the path separator to use when printing file paths. The default is the OS-specific separator ('/' on Unix, '\\' on Windows)."
    )]
    pub(crate) path_separator: Option<String>,

    #[arg(action = ArgAction::Append,
        value_name = "path",
        help = "the root directories for the filesystem search (optional, requires pattern first)",
        long_help = "The directory where the filesystem search is rooted (optional). If omitted, search the current working directory. If supplied, the pattern must come first.",
        )]
    path: Vec<PathBuf>,

    #[arg(
        long,
        conflicts_with("path"),
        value_name = "search-path",
        hide_short_help = true,
        help = "Provides paths to search as an alternative to the positional <path> argument",
        long_help = "Provide paths to search as an alternative to the positional <path> argument. Changes the usage to `rasp files [OPTIONS] --search-path <path> --search-path <path2> [<pattern>]`"
    )]
    search_path: Vec<PathBuf>,

    #[arg(help = "By default, relative paths are prefixed with './' when -x/--exec, -X/--exec-batch, or -0/--print0 are given, to reduce the risk of a path starting with '-' being treated as a command line option. Use this flag to change this behavior. If this flag is used without a value, it is equivalent to passing \"always\"", long, conflicts_with_all(&["path", "search_path"]), value_name = "when", hide_short_help = true, require_equals = true, long_help = "By default, relative paths are prefixed with './' when -x/--exec, -X/--exec-batch, or -0/--print0 are given, to reduce the risk of a path starting with '-' being treated as a command line option. Use this flag to change this behavior. If this flag is used without a value, it is equivalent to passing \"always\".")]
    #[expect(
        clippy::option_option,
        reason = "clap distinguishes a bare flag from a flag with a value"
    )]
    strip_cwd_prefix: Option<Option<StripCwdWhen>>,

    #[cfg(any(unix, windows))]
    #[arg(help = "By default, rasp files will traverse the file system tree as far as other options dictate. With this flag, rasp files ensures that it does not descend into a different file system than the one it started in. Comparable to the -mount or -xdev filters of find(1)", long, aliases(&["mount", "xdev"]), hide_short_help = true, long_help = "By default, rasp files will traverse the file system tree as far as other options dictate. With this flag, rasp files ensures that it does not descend into a different file system than the one it started in. Comparable to the -mount or -xdev filters of find(1).")]
    pub(crate) one_file_system: bool,
}

impl FilesArgs {
    pub(crate) fn search_paths(&self) -> anyhow::Result<Vec<PathBuf>> {
        let paths = if !self.path.is_empty() {
            &self.path
        } else if !self.search_path.is_empty() {
            &self.search_path
        } else {
            let current_directory = Path::new("./");
            ensure_current_directory_exists(current_directory)?;
            return Ok(vec![self.normalize_path(current_directory)]);
        };
        Ok(paths
            .iter()
            .filter_map(|path| {
                if filesystem::is_existing_directory(path) {
                    Some(self.normalize_path(path))
                } else {
                    print_error!(
                        "Search path {:?} is not a directory.",
                        path.to_string_lossy().as_ref()
                    );
                    None
                }
            })
            .collect())
    }

    fn normalize_path(&self, path: &Path) -> PathBuf {
        if self.absolute_path {
            path.normalize()
                .ok()
                .and_then(|normal| filesystem::absolute_path(normal.as_path()).ok())
                .unwrap_or_else(|| path.to_path_buf())
        } else if path == Path::new(".") {
            PathBuf::from("./")
        } else if path == Path::new("-") {
            Path::new(".").join(path)
        } else {
            path.to_path_buf()
        }
    }

    pub(crate) const fn no_search_paths(&self) -> bool {
        self.path.is_empty() && self.search_path.is_empty()
    }

    pub(crate) fn max_depth(&self) -> Option<usize> {
        self.max_depth.or(self.exact_depth)
    }

    pub(crate) fn min_depth(&self) -> Option<usize> {
        self.min_depth.or(self.exact_depth)
    }

    pub(crate) fn threads(&self) -> NonZeroUsize {
        self.threads.unwrap_or_else(default_num_threads)
    }

    pub(crate) fn max_results(&self) -> Option<usize> {
        self.max_results
            .filter(|&m| m > 0)
            .or_else(|| self.max_one_result.then_some(1))
    }

    pub(crate) fn strip_cwd_prefix<P: FnOnce() -> bool>(&self, auto_pred: P) -> bool {
        use self::StripCwdWhen::{Always, Auto, Never};
        self.no_search_paths()
            && match self.strip_cwd_prefix.map_or(Auto, |o| o.unwrap_or(Always)) {
                Auto => auto_pred(),
                Always => true,
                Never => false,
            }
    }
}

fn default_num_threads() -> NonZeroUsize {
    let fallback = NonZeroUsize::MIN;
    let limit = NonZeroUsize::MIN.saturating_add(63);

    std::thread::available_parallelism()
        .unwrap_or(fallback)
        .min(limit)
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
pub(crate) enum FileType {
    #[value(alias = "f")]
    File,
    #[value(alias = "d", alias = "dir")]
    Directory,
    #[value(alias = "l")]
    Symlink,
    #[value(alias = "b")]
    BlockDevice,
    #[value(alias = "c")]
    CharDevice,
    #[value(
        help = "A file which is executable by the current effective user",
        alias = "x"
    )]
    Executable,
    #[value(alias = "e")]
    Empty,
    #[value(alias = "s")]
    Socket,
    #[value(alias = "p")]
    Pipe,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, ValueEnum)]
pub(crate) enum ColorWhen {
    #[value(help = "show colors if the output goes to an interactive console (default)")]
    Auto,
    #[value(help = "always use colorized output")]
    Always,
    #[value(help = "do not use colorized output")]
    Never,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, ValueEnum)]
pub(crate) enum StripCwdWhen {
    #[value(help = "Use the default behavior")]
    Auto,
    #[value(help = "Always strip the ./ at the beginning of paths")]
    Always,
    #[value(help = "Never strip the ./")]
    Never,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, ValueEnum)]
pub(crate) enum HyperlinkWhen {
    #[value(help = "Use hyperlinks only if color is enabled")]
    Auto,
    #[value(help = "Always use hyperlinks when printing file paths")]
    Always,
    #[value(help = "Never use hyperlinks")]
    Never,
}

pub(crate) struct Exec {
    pub(crate) command: Option<CommandSet>,
}

impl clap::FromArgMatches for Exec {
    fn from_arg_matches(matches: &ArgMatches) -> clap::error::Result<Self> {
        let command = matches
            .get_occurrences::<String>("exec")
            .map(CommandSet::new)
            .or_else(|| {
                matches
                    .get_occurrences::<String>("exec_batch")
                    .map(CommandSet::new_batch)
            })
            .transpose()
            .map_err(|e| clap::Error::raw(ErrorKind::InvalidValue, e))?;
        Ok(Self { command })
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> clap::error::Result<()> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

impl Args for Exec {
    fn augment_args(cmd: Command) -> Command {
        cmd.arg(Arg::new("exec")
            .action(ArgAction::Append)
            .long("exec")
            .short('x')
            .num_args(1..)
                .allow_hyphen_values(true)
                .value_terminator(";")
                .value_name("cmd")
                .conflicts_with("list_details")
                .help("Execute a command for each search result")
                .long_help(
                    "Execute a command for each search result in parallel (use --threads=1 for sequential command execution). \
                     The order in which different search results are processed and their output is printed is not guaranteed, even with --threads=1. \
                     All positional arguments following --exec are considered to be arguments to the command - not to rasp files. \
                     It is therefore recommended to place the '-x'/'--exec' option last. \
                     Use '\\;' to terminate the command template if you need to continue passing rasp files arguments afterwards.\n\n\
                     Specify this option multiple times to run several commands for each file or directory found. \
                     For each file or directory, rasp files runs these commands one after another in the order they appear on the command line. \
                     Terminate each command except the last with '\\;'. \
                     When running in parallel, rasp files buffers command output and prints it together for each search result, \
                     without interleaving it with command output for other results.\n\n\
                     The following placeholders are substituted before the command is executed:\n  \
                       '{}':   path (of the current search result)\n  \
                       '{/}':  basename\n  \
                       '{//}': parent directory\n  \
                       '{.}':  path without file extension\n  \
                       '{/.}': basename without file extension\n  \
                       '{{':   literal '{' (for escaping)\n  \
                       '}}':   literal '}' (for escaping)\n\n\
                     If no placeholder is present, an implicit \"{}\" at the end is assumed.\n\n\
                     Examples:\n\n  \
                       - find all *.zip files and unzip them:\n\n      \
                           rasp files -e zip -x unzip\n\n  \
                       - find *.h and *.cpp files and run \"clang-format -i ..\" for each of them:\n\n      \
                           rasp files -e h -e cpp -x clang-format -i\n\n  \
                       - search within `src/` and echo each match (place `-x` last):\n\n      \
                           rasp files . src -x echo\n\n  \
                       - Convert all *.jpg files to *.png files:\n\n      \
                           rasp files -e jpg -x convert {} {.}.png\
                    ",
                ),
        )
        .arg(
            Arg::new("exec_batch")
                .action(ArgAction::Append)
                .long("exec-batch")
                .short('X')
                .num_args(1..)
                .allow_hyphen_values(true)
                .value_terminator(";")
                .value_name("cmd")
                .conflicts_with_all(["exec", "list_details"])
                .help("Execute a command with all search results at once")
                .long_help(
                    "Execute the given command once, with all search results as arguments.\n\
                     The order of the arguments is non-deterministic, and should not be relied upon.\n\
                     One of the following placeholders is substituted before the command is executed:\n  \
                       '{}':   path (of all search results)\n  \
                       '{/}':  basename\n  \
                       '{//}': parent directory\n  \
                       '{.}':  path without file extension\n  \
                       '{/.}': basename without file extension\n  \
                       '{{':   literal '{' (for escaping)\n  \
                       '}}':   literal '}' (for escaping)\n\n\
                     If no placeholder is present, an implicit \"{}\" at the end is assumed.\n\n\
                     Examples:\n\n  \
                       - Find all test_*.py files and open them in your favorite editor:\n\n      \
                           rasp files -g 'test_*.py' -X vim\n\n  \
                       - Find all *.rs files and count the lines with \"wc -l ...\":\n\n      \
                           rasp files -e rs -X wc -l\
                     "
                ),
        )
    }

    fn augment_args_for_update(cmd: Command) -> Command {
        Self::augment_args(cmd)
    }
}

fn parse_millis(arg: &str) -> Result<Duration, std::num::ParseIntError> {
    Ok(Duration::from_millis(arg.parse()?))
}

fn ensure_current_directory_exists(current_directory: &Path) -> anyhow::Result<()> {
    if filesystem::is_existing_directory(current_directory) {
        Ok(())
    } else {
        Err(anyhow!(
            "Could not retrieve current directory (has it been deleted?)."
        ))
    }
}

impl std::fmt::Debug for FilesArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FilesArgs")
            .field("pattern", &self.pattern)
            .finish_non_exhaustive()
    }
}
