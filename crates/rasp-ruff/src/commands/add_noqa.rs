use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use log::{debug, error};
#[cfg(not(target_family = "wasm"))]
use rayon::prelude::*;

use ruff_db::diagnostic::Diagnostic;
use ruff_diagnostics::Edit;
use ruff_linter::directives::{Flags, extract_directives};
use ruff_linter::linter::{check_path, parse_unchecked_source};
use ruff_linter::package::PackageRoot;
use ruff_linter::preview::is_human_readable_names_enabled;
use ruff_linter::settings::{LinterSettings, flags};
use ruff_linter::source_kind::SourceKind;
use ruff_linter::suppression::Suppressions;
use ruff_linter::{Locator, SuppressionKind, generate_suppression_edits, warn_user_once};
use ruff_python_ast::{PySourceType, SourceType};
use ruff_python_codegen::Stylist;
use ruff_python_index::Indexer;
use ruff_text_size::{Ranged, TextRange, TextSize};
use ruff_workspace::resolver::{ResolvedFile, RootProject, match_exclusion, project_files_in_path};
use ruff_workspace::script::{ScriptSettingsError, script};

use crate::args::ConfigArguments;

/// Add suppression directives to a collection of files.
pub(crate) fn add_noqa(
    files: &[PathBuf],
    root_project: &RootProject,
    config_arguments: &ConfigArguments,
    reason: Option<&str>,
    suppression_kind: SuppressionKind,
) -> Result<usize> {
    // Collect all the files to check.
    let start = Instant::now();
    let (mut paths, resolver) = project_files_in_path(files, root_project, config_arguments)?;
    let duration = start.elapsed();
    debug!("Identified files to lint in: {duration:?}");

    // Filter out paths for file types not supported for linting
    paths.retain(|path| {
        if let Ok(ResolvedFile::Root(path) | ResolvedFile::Nested(path)) = path {
            matches!(
                SourceType::from(path),
                SourceType::Python(PySourceType::Python | PySourceType::Stub)
            )
        } else {
            true
        }
    });

    if paths.is_empty() {
        warn_user_once!("No Python files found under the given path(s)");
        return Ok(0);
    }

    // Discover the package root for each Python file.
    let package_roots = resolver.package_roots(
        &paths
            .iter()
            .flatten()
            .map(ResolvedFile::path)
            .collect::<Vec<_>>(),
    );

    let start = Instant::now();
    let modifications: usize = paths
        .par_iter()
        .flatten()
        .map(|resolved_file| -> Result<usize> {
            let source_type = SourceType::from(resolved_file.path());
            let path = resolved_file.path();
            let package = resolved_file
                .path()
                .parent()
                .and_then(|parent| package_roots.get(parent))
                .and_then(|package| *package);
            let project = resolver.resolve_with_path(path);
            let settings = &project.settings;
            if (settings.file_resolver.force_exclude || !resolved_file.is_root())
                && match_exclusion(
                    resolved_file.path(),
                    resolved_file.file_name(),
                    &settings.linter.exclude,
                )
            {
                return Ok(0);
            }
            let source_kind = match SourceKind::from_path(path, source_type) {
                Ok(Some(source_kind)) => source_kind,
                Ok(None) => return Ok(0),
                Err(e) => {
                    error!("Failed to extract source from {}: {e}", path.display());
                    return Ok(0);
                }
            };
            let script = script(
                project,
                config_arguments,
                config_arguments.script_configuration(),
                Some(path),
                source_type,
                source_kind.source_code(),
            )
            .map_err(ScriptSettingsError::into_anyhow)?;
            let package = script.as_ref().map_or(package, |script| {
                script.package_root(path, &settings.linter, package, &package_roots)
            });
            let linter = match &script {
                Some(script) => &script.settings(settings).linter,
                None => &settings.linter,
            };
            match add_suppressions_to_path(
                path,
                package,
                &source_kind,
                source_type.expect_python(),
                linter,
                reason,
                suppression_kind,
            ) {
                Ok(count) => Ok(count),
                Err(e) => {
                    error!("Failed to add suppression to {}: {e}", path.display());
                    Ok(0)
                }
            }
        })
        .sum::<Result<usize>>()?;

    let duration = start.elapsed();
    debug!("Added suppressions to files in: {duration:?}");

    Ok(modifications)
}

fn add_suppressions_to_path(
    path: &Path,
    package: Option<PackageRoot<'_>>,
    source_kind: &SourceKind,
    source_type: PySourceType,
    settings: &LinterSettings,
    reason: Option<&str>,
    suppression_kind: SuppressionKind,
) -> Result<usize> {
    let target_version = settings.resolve_target_version(path);
    let parsed = parse_unchecked_source(source_kind, source_type, target_version.parser_version());
    let locator = Locator::new(source_kind.source_code());
    let stylist = Stylist::from_tokens(parsed.tokens(), locator.contents());
    let indexer = Indexer::from_tokens(parsed.tokens(), locator.contents());
    let directives = extract_directives(
        parsed.tokens(),
        Flags::from_settings(settings),
        &locator,
        &indexer,
    );
    let suppressions =
        Suppressions::from_tokens(locator.contents(), parsed.tokens(), &indexer, settings);
    let diagnostics = check_path(
        path,
        package,
        &locator,
        &stylist,
        &indexer,
        &directives,
        settings,
        flags::Noqa::Disabled,
        source_kind,
        source_type,
        &parsed,
        target_version,
        &suppressions,
    );
    let edits = generate_suppression_edits(
        path,
        &diagnostics,
        &locator,
        indexer.comment_ranges(),
        &settings.external,
        &directives.noqa_line_for,
        stylist.line_ending(),
        &suppressions,
        suppression_kind,
        settings.preview,
    );

    let mut by_line: BTreeMap<TextSize, (Edit, Vec<&str>)> = BTreeMap::new();
    for (diagnostic, edit) in diagnostics.iter().zip(edits) {
        let Some(edit) = edit else { continue };
        let identifier = identifier(diagnostic, suppression_kind, settings);
        let (_, identifiers) = by_line
            .entry(edit.start())
            .or_insert_with(|| (edit, Vec::new()));
        if !identifiers.contains(&identifier) {
            identifiers.push(identifier);
        }
    }
    if by_line.is_empty() {
        return Ok(0);
    }

    let contents = locator.contents();
    let mut output = String::with_capacity(contents.len());
    let mut last_append = TextSize::default();
    for (edit, identifiers) in by_line.values() {
        output.push_str(&contents[TextRange::new(last_append, edit.start())]);
        output.push_str(
            &join_suppressions(
                edit.content().unwrap_or_default(),
                identifiers,
                stylist.line_ending().as_str(),
                reason,
                suppression_kind,
            )
            .context("unexpected suppression comment")?,
        );
        last_append = edit.end();
    }
    output.push_str(&contents[TextRange::new(last_append, TextSize::of(contents))]);

    rasp_write::replace(path, output)?;
    Ok(by_line.len())
}

fn identifier<'a>(
    diagnostic: &'a Diagnostic,
    suppression_kind: SuppressionKind,
    settings: &LinterSettings,
) -> &'a str {
    match suppression_kind {
        SuppressionKind::Ignore if is_human_readable_names_enabled(settings.preview) => {
            diagnostic.name()
        }
        SuppressionKind::Ignore | SuppressionKind::Noqa => diagnostic.secondary_code_or_id(),
    }
}

/// Join the comment for the first of `identifiers` with the other ones on the same line.
fn join_suppressions(
    comment: &str,
    identifiers: &[&str],
    line_ending: &str,
    reason: Option<&str>,
    suppression_kind: SuppressionKind,
) -> Option<String> {
    let (open, close) = match suppression_kind {
        SuppressionKind::Noqa => ("# noqa: ", ""),
        SuppressionKind::Ignore => ("# ruff: ignore[", "]"),
    };
    let (indent, rest) = comment.split_once(open)?;
    let mut codes: Vec<&str> = rest
        .strip_suffix(line_ending)?
        .strip_suffix(close)?
        .split(", ")
        .chain(identifiers.iter().copied().skip(1))
        .collect();
    codes.sort_unstable();
    let reason = reason.map_or_else(String::new, |reason| format!(" {reason}"));
    Some(format!(
        "{indent}{open}{}{close}{reason}{line_ending}",
        codes.join(", ")
    ))
}
