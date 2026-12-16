use std::borrow::Cow;
use std::io::{self, Write};

use lscolors::{Indicator, LsColors, Style};

use crate::files::config::Config;
use crate::files::dir_entry::DirEntry;
use crate::files::fmt::FormatTemplate;
use crate::files::hyperlink::PathUrl;
use crate::files::sanitize::sanitize_for_term;

fn replace_path_separator(path: &str, new_path_separator: &str) -> String {
    path.replace(std::path::MAIN_SEPARATOR, new_path_separator)
}

pub(crate) fn print_entry<W: Write>(
    stdout: &mut W,
    entry: &DirEntry,
    config: &Config,
) -> io::Result<()> {
    let url = if config.hyperlink {
        PathUrl::new(entry.path())
    } else {
        None
    };
    if let Some(url) = &url {
        write!(stdout, "\x1B]8;;{url}\x1B\\")?;
    }

    if let Some(format) = &config.format {
        print_entry_format(stdout, entry, config, format)?;
    } else if let Some(ls_colors) = &config.ls_colors {
        print_entry_colorized(stdout, entry, config, ls_colors)?;
    } else {
        print_entry_uncolorized(stdout, entry, config)?;
    }

    if url.is_some() {
        write!(stdout, "\x1B]8;;\x1B\\")?;
    }

    if config.null_separator {
        write!(stdout, "\0")
    } else {
        writeln!(stdout)
    }
}

#[inline]
fn print_trailing_slash<W: Write>(
    stdout: &mut W,
    entry: &DirEntry,
    config: &Config,
    style: Option<&Style>,
) -> io::Result<()> {
    if entry.file_type().is_some_and(|ft| ft.is_dir()) {
        write!(
            stdout,
            "{}",
            style
                .map(Style::to_nu_ansi_term_style)
                .unwrap_or_default()
                .paint(&config.actual_path_separator)
        )?;
    }
    Ok(())
}

fn print_entry_format<W: Write>(
    stdout: &mut W,
    entry: &DirEntry,
    config: &Config,
    format: &FormatTemplate,
) -> io::Result<()> {
    let output = format.generate(
        entry.stripped_path(config),
        config.path_separator.as_deref(),
    );

    #[cfg(not(unix))]
    return print_entry_format_base(stdout, &output, config);

    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;

        if config.interactive_terminal {
            print_entry_format_base(stdout, &output, config)
        } else {
            stdout.write_all(output.as_os_str().as_bytes())
        }
    }
}

fn print_entry_format_base<W: Write>(
    stdout: &mut W,
    output: &std::ffi::OsStr,
    config: &Config,
) -> io::Result<()> {
    let s = output.to_string_lossy();
    write!(
        stdout,
        "{}",
        sanitize_for_term(&s, config.interactive_terminal)
    )
}

fn print_entry_colorized<W: Write>(
    stdout: &mut W,
    entry: &DirEntry,
    config: &Config,
    ls_colors: &LsColors,
) -> io::Result<()> {
    let mut offset = 0;
    let path = entry.stripped_path(config);
    let path_str = path.to_string_lossy();

    if let Some(parent) = path.parent() {
        offset = parent.to_string_lossy().len();
        for c in path_str.get(offset..).unwrap_or_default().chars() {
            if std::path::is_separator(c) {
                offset += c.len_utf8();
            } else {
                break;
            }
        }
    }

    if offset > 0 {
        let mut parent_str = Cow::from(path_str.get(..offset).unwrap_or_default());
        if let Some(separator) = &config.path_separator {
            *parent_str.to_mut() = replace_path_separator(&parent_str, separator);
        }

        let style = ls_colors
            .style_for_indicator(Indicator::Directory)
            .map(Style::to_nu_ansi_term_style)
            .unwrap_or_default();
        let safe_parent = sanitize_for_term(&parent_str, config.interactive_terminal);
        write!(
            stdout,
            "{}{}{}",
            style.prefix(),
            safe_parent,
            style.suffix()
        )?;
    }

    let style = entry
        .style(ls_colors)
        .map(Style::to_nu_ansi_term_style)
        .unwrap_or_default();
    let safe_basename = sanitize_for_term(
        path_str.get(offset..).unwrap_or_default(),
        config.interactive_terminal,
    );
    write!(
        stdout,
        "{}{}{}",
        style.prefix(),
        safe_basename,
        style.suffix()
    )?;

    print_trailing_slash(
        stdout,
        entry,
        config,
        ls_colors.style_for_indicator(Indicator::Directory),
    )?;

    Ok(())
}

fn print_entry_uncolorized_base<W: Write>(
    stdout: &mut W,
    entry: &DirEntry,
    config: &Config,
) -> io::Result<()> {
    let path = entry.stripped_path(config);

    let mut path_string = path.to_string_lossy();
    if let Some(separator) = &config.path_separator {
        *path_string.to_mut() = replace_path_separator(&path_string, separator);
    }
    let safe = sanitize_for_term(&path_string, config.interactive_terminal);
    write!(stdout, "{safe}")?;
    print_trailing_slash(stdout, entry, config, None)
}

#[cfg(not(unix))]
fn print_entry_uncolorized<W: Write>(
    stdout: &mut W,
    entry: &DirEntry,
    config: &Config,
) -> io::Result<()> {
    print_entry_uncolorized_base(stdout, entry, config)
}

#[cfg(unix)]
fn print_entry_uncolorized<W: Write>(
    stdout: &mut W,
    entry: &DirEntry,
    config: &Config,
) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;

    if config.interactive_terminal || config.path_separator.is_some() {
        print_entry_uncolorized_base(stdout, entry, config)
    } else {
        stdout.write_all(entry.stripped_path(config).as_os_str().as_bytes())?;
        print_trailing_slash(stdout, entry, config, None)
    }
}
