use std::{path::PathBuf, sync::Arc, time::Duration};

use lscolors::LsColors;
use regex::bytes::RegexSet;

use crate::files::exec::CommandSet;
use crate::files::filetypes::FileTypes;
#[cfg(unix)]
use crate::files::filter::OwnerFilter;
use crate::files::filter::{SizeFilter, TimeFilter};
use crate::files::fmt::FormatTemplate;

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent search switches map naturally to bools"
)]
pub(crate) struct Config {
    pub(crate) full_path_base: Option<PathBuf>,

    pub(crate) ignore_hidden: bool,

    pub(crate) read_fdignore: bool,

    pub(crate) read_parent_ignore: bool,

    pub(crate) read_vcsignore: bool,

    pub(crate) require_git_to_read_vcsignore: bool,

    pub(crate) read_global_ignore: bool,

    pub(crate) follow_links: bool,

    pub(crate) one_file_system: bool,

    pub(crate) null_separator: bool,

    pub(crate) max_depth: Option<usize>,

    pub(crate) min_depth: Option<usize>,

    pub(crate) prune: bool,

    pub(crate) threads: usize,

    pub(crate) quiet: bool,

    pub(crate) max_buffer_time: Option<Duration>,

    pub(crate) ls_colors: Option<LsColors>,

    pub(crate) interactive_terminal: bool,

    pub(crate) file_types: Option<FileTypes>,

    pub(crate) extensions: Option<RegexSet>,

    pub(crate) format: Option<FormatTemplate>,

    pub(crate) command: Option<Arc<CommandSet>>,

    pub(crate) batch_size: usize,

    pub(crate) exclude_patterns: Vec<String>,

    pub(crate) ignore_files: Vec<PathBuf>,

    pub(crate) size_constraints: Vec<SizeFilter>,

    pub(crate) time_constraints: Vec<TimeFilter>,

    #[cfg(unix)]
    pub(crate) owner_constraint: Option<OwnerFilter>,

    pub(crate) show_filesystem_errors: bool,

    pub(crate) path_separator: Option<String>,

    pub(crate) actual_path_separator: String,

    pub(crate) max_results: Option<usize>,

    pub(crate) strip_cwd_prefix: bool,

    pub(crate) hyperlink: bool,

    pub(crate) ignore_contain: Vec<String>,
}

impl Config {
    pub(crate) const fn is_printing(&self) -> bool {
        self.command.is_none()
    }
}
