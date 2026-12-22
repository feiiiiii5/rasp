use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};
use clap::ValueEnum;

use super::parts::{self, Edited, Part};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub(crate) enum Target {
    Claude,
    Codex,
    Cursor,
    Gemini,
    Windsurf,
    Cline,
    Zed,
    Copilot,
    Opencode,
    Qwen,
    All,
}

impl Target {
    const EVERY: [Self; 10] = [
        Self::Claude,
        Self::Codex,
        Self::Cursor,
        Self::Gemini,
        Self::Windsurf,
        Self::Cline,
        Self::Zed,
        Self::Copilot,
        Self::Opencode,
        Self::Qwen,
    ];

    const fn markers(self) -> &'static [&'static str] {
        match self {
            Self::Claude | Self::All => &[".claude"],
            Self::Codex => &[".codex"],
            Self::Cursor => &[".cursor"],
            Self::Gemini => &[".gemini"],
            Self::Windsurf => &[".windsurf"],
            Self::Cline => &[".clinerules"],
            Self::Zed => &[".zed"],
            Self::Copilot => &[".github/copilot-instructions.md"],
            Self::Opencode => &[".opencode", "opencode.json", "opencode.jsonc"],
            Self::Qwen => &[".qwen"],
        }
    }

    fn is_used_in(self, root: &Path) -> bool {
        self.markers()
            .iter()
            .any(|marker| root.join(marker).exists())
    }
}

pub(crate) fn resolve(root: &Path, requested: &[Target]) -> Vec<Target> {
    let mut targets: Vec<Target> = if requested.contains(&Target::All) {
        Target::EVERY.to_vec()
    } else if requested.is_empty() {
        Target::EVERY
            .into_iter()
            .filter(|t| *t == Target::Claude || t.is_used_in(root))
            .collect()
    } else {
        requested.to_vec()
    };
    targets.sort();
    targets.dedup();
    targets
}

struct Edit {
    file: String,
    text: Option<String>,
    executable: bool,
}

#[derive(Default)]
struct Plan {
    edits: Vec<Edit>,
    changes: Vec<String>,
    kept: Vec<String>,
}

impl Plan {
    fn add(&mut self, root: &Path, part: Part) -> Result<()> {
        match part {
            Part::Json(mut settings) => {
                if !root.join(settings.file).exists()
                    && let Some(file) = settings
                        .alternatives
                        .iter()
                        .find(|file| root.join(file).exists())
                {
                    settings.file = file;
                }
                let text = read_text(root, settings.file)?;
                let edited = settings.add(&text, &mut self.changes)?;
                self.edit(root, settings.file, &text, edited)
            }
            Part::CodexServer(file) => {
                let text = read_text(root, file)?;
                let edited = parts::add_codex_server(file, &text, &mut self.changes)?;
                self.edit(root, file, &text, edited)
            }
            Part::Owned {
                file,
                content,
                executable,
            } => {
                if root.join(&file).exists() {
                    return Ok(());
                }
                self.changes.push(format!("{file}: created"));
                self.push(root, file, Some(content), executable)
            }
        }
    }

    fn remove(&mut self, root: &Path, part: Part) -> Result<()> {
        match part {
            Part::Json(mut settings) => {
                for file in
                    std::iter::once(settings.file).chain(settings.alternatives.iter().copied())
                {
                    settings.file = file;
                    let text = read_text(root, file)?;
                    if text.trim().is_empty() {
                        continue;
                    }
                    let edited = settings.remove(&text, &mut self.changes)?;
                    self.edit(root, file, &text, edited)?;
                }
                Ok(())
            }
            Part::CodexServer(file) => {
                let text = read_text(root, file)?;
                let edited = parts::remove_codex_server(file, &text, &mut self.changes)?;
                self.edit(root, file, &text, edited)
            }
            Part::Owned { file, content, .. } => {
                if !root.join(&file).exists() {
                    return Ok(());
                }
                if read_text(root, &file)?.replace("\r\n", "\n") != content {
                    self.kept.push(format!(
                        "{file}: kept, because it is not the file this version of rasp writes; delete it if you no longer want it"
                    ));
                    return Ok(());
                }
                self.changes.push(format!("{file}: removed"));
                self.push(root, file, None, false)
            }
        }
    }

    fn edit(&mut self, root: &Path, file: &str, before: &str, edited: Edited) -> Result<()> {
        let text = match edited {
            Edited::Unchanged => return Ok(()),
            Edited::Empty(text) if root.join(file).is_symlink() => Some(text.to_owned()),
            Edited::Empty(_) => None,
            Edited::Text(text) => Some(keep_formatted(root, file, before, text)),
        };
        self.push(root, file.to_owned(), text, false)
    }

    fn push(
        &mut self,
        root: &Path,
        file: String,
        text: Option<String>,
        executable: bool,
    ) -> Result<()> {
        stays_inside(root, &file)?;
        self.edits.push(Edit {
            file,
            text,
            executable,
        });
        Ok(())
    }

    fn apply(&self, root: &Path) -> Result<()> {
        for edit in &self.edits {
            let path = root.join(&edit.file);
            let Some(text) = &edit.text else {
                std::fs::remove_file(&path)
                    .with_context(|| format!("cannot remove {}", path.display()))?;
                remove_empty_parents(root, &path);
                continue;
            };
            write_file(&path, text)?;
            if edit.executable {
                make_executable(&path)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn run(root: &Path, requested: &[Target], undo: bool) -> Result<ExitCode> {
    let mut plan = Plan::default();
    let targets = if undo && requested.is_empty() {
        Target::EVERY.to_vec()
    } else {
        resolve(root, requested)
    };
    let mut parts: Vec<Part> = Vec::new();
    for part in targets.iter().copied().flat_map(parts::of) {
        if !parts.iter().any(|known| known.file() == part.file()) {
            parts.push(part);
        }
    }
    if undo {
        for file in used_by_others(root, &targets, &parts) {
            parts.retain(|part| part.file() != file);
            plan.kept
                .push(format!("{file}: kept, because another agent uses it"));
        }
    }
    for part in parts {
        if undo {
            plan.remove(root, part)?;
        } else {
            plan.add(root, part)?;
        }
    }
    plan.apply(root)?;
    let mut out = std::io::stdout().lock();
    crate::footer::say(format!(
        "{} {}",
        if undo { "Removed" } else { "Wrote" },
        crate::style::plural(plan.changes.len(), "agent setting")
    ));
    for line in plan.changes.iter().chain(&plan.kept) {
        writeln!(out, "{line}")?;
    }
    if plan.changes.is_empty() && plan.kept.is_empty() {
        writeln!(
            out,
            "{}",
            if undo {
                "no rasp agent integration found, nothing changed"
            } else {
                "rasp agent integration already configured, nothing changed"
            }
        )?;
    }
    Ok(ExitCode::SUCCESS)
}

fn used_by_others(root: &Path, targets: &[Target], parts: &[Part]) -> BTreeSet<String> {
    let mut used = BTreeSet::new();
    for other in Target::EVERY {
        if targets.contains(&other) {
            continue;
        }
        let (shared, own): (Vec<_>, Vec<_>) = parts::of(other)
            .into_iter()
            .partition(|part| parts.iter().any(|known| known.file() == part.file()));
        let mut plan = Plan::default();
        let is_set_up = own
            .into_iter()
            .any(|part| plan.remove(root, part).is_err() || !plan.changes.is_empty());
        if is_set_up {
            used.extend(
                shared
                    .iter()
                    .map(|part| part.file().to_owned())
                    .filter(|file| root.join(file).exists()),
            );
        }
    }
    used
}

fn stays_inside(root: &Path, file: &str) -> Result<()> {
    let inside = root
        .canonicalize()
        .with_context(|| format!("cannot resolve {}", root.display()))?;
    let path = root.join(file);
    let existing = path
        .ancestors()
        .find(|ancestor| ancestor.symlink_metadata().is_ok())
        .unwrap_or(root);
    let resolved = existing.canonicalize().with_context(|| {
        format!(
            "{} is a broken link; fix or remove it and rerun",
            existing.display()
        )
    })?;
    if !resolved.starts_with(&inside) {
        bail!(
            "{file} leads outside the project, to {}; nothing was changed",
            resolved.display()
        );
    }
    Ok(())
}

fn remove_empty_parents(root: &Path, path: &Path) {
    for parent in path.ancestors().skip(1) {
        if parent == root || std::fs::remove_dir(parent).is_err() {
            return;
        }
    }
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .with_context(|| format!("cannot make {} executable", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<()> {
    Ok(())
}

fn read_text(root: &Path, file: &str) -> Result<String> {
    let path = root.join(file);
    match crate::engine::read_text(&path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn write_file(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    crate::write::replace(path, text).with_context(|| format!("cannot write {}", path.display()))
}

fn keep_formatted(root: &Path, file: &str, before: &str, text: String) -> String {
    let was_formatted = before.trim().is_empty()
        || format_settings(root, file, before).is_some_and(|formatted| formatted == before);
    if !was_formatted {
        return text;
    }
    let text = if text.ends_with('\n') {
        text
    } else {
        text + "\n"
    };
    format_settings(root, file, &text).unwrap_or(text)
}

fn format_settings(root: &Path, file: &str, text: &str) -> Option<String> {
    let loaded = crate::config::load(root, None).ok()?;
    let resolver =
        crate::fmt::Resolver::new(root, &loaded.config.fmt, crate::fmt::Discovery::Auto, &[])
            .ok()?;
    crate::fmt::format_file(root, &resolver, &root.join(file), file, text, None)
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::{Target, resolve};

    #[test]
    fn bare_flag_detects_agents_and_all_expands() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".cursor")).unwrap();
        assert_eq!(
            resolve(dir.path(), &[]),
            vec![Target::Claude, Target::Cursor],
            "detected"
        );
        assert_eq!(resolve(dir.path(), &[Target::All]).len(), 10, "all");
        assert_eq!(
            resolve(dir.path(), &[Target::Zed]),
            vec![Target::Zed],
            "explicit"
        );
    }
}
