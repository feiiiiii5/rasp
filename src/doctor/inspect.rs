use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};

use super::config::{PackEntry, UrlPack};
use super::lock::{self, LOCAL_SIGNER, Lock, Locked};
use super::pack::{self, Category, Condition, Loaded, Mode, Resolver, Source};
use super::remote;
use super::store::{Store, sha256_hex};
use crate::style::plural;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum ShowFormat {
    Text,
    Json,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ShowArgs {
    #[arg(
        value_name = "PACK",
        help = "Pack name like acme/team, or the spec or URL as written in rasp.toml"
    )]
    name: String,
    #[arg(long, value_enum, default_value = "text", help = "Output format")]
    format: ShowFormat,
    #[arg(
        long,
        value_name = "PATH",
        help = "Use this rasp.toml instead of searching for one"
    )]
    config: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct VerifyArgs {
    #[arg(
        long,
        value_name = "PATH",
        help = "Use this rasp.toml instead of searching for one"
    )]
    config: Option<PathBuf>,
}

fn describe(condition: &Condition) -> String {
    let join = |all: &[Condition], word: &str| {
        all.iter()
            .map(describe)
            .collect::<Vec<_>>()
            .join(&format!(" {word} "))
    };
    match condition {
        Condition::Any(all) => format!("({})", join(all, "or")),
        Condition::All(all) => format!("({})", join(all, "and")),
        Condition::Not(inner) => format!("not {}", describe(inner)),
        Condition::Dependency(name) => format!("package.json lists {name}"),
        Condition::File(glob) => format!("a file matches {glob}"),
    }
}

fn origin(loaded: &Loaded, entry: Option<&Locked>, lock: Option<&Lock>) -> String {
    let signer = entry.map(|entry| entry.signer.as_str());
    match &loaded.source {
        Source::BuiltIn => "built into rasp".to_owned(),
        Source::Cache => "pack cache, from the signed index".to_owned(),
        Source::Index => "the signed index".to_owned(),
        Source::Locked => format!(
            "{}, signed by {}",
            lock::PATH,
            signer.unwrap_or("an unknown key")
        ),
        Source::Local(spec) => format!("{spec}, local file"),
        Source::Url(url) => {
            let pinned = lock.is_some_and(|lock| lock.find(url).is_some());
            format!("{url}, {}", super::update::trust(signer, pinned))
        }
    }
}

pub(crate) fn show(args: &ShowArgs) -> Result<ExitCode> {
    let project = super::update::project(args.config.as_deref())?;
    let lock = lock::read(&project.root)?;
    let store = Store::new().ok();
    let resolution = Resolver::with(
        &project.root,
        Mode::Run {
            lock: lock.as_ref(),
            locked: false,
        },
        store.as_ref(),
    )?
    .resolution(&project.specs)?;
    let name = resolution
        .locks
        .iter()
        .find(|entry| entry.spec == args.name)
        .map_or(args.name.as_str(), |entry| entry.name.as_str());
    let loaded = resolution
        .packs
        .iter()
        .find(|loaded| loaded.pack.name == name)
        .with_context(|| {
            format!(
                "this project uses no pack {}; rasp doctor packs list shows the ones it uses",
                args.name
            )
        })?;
    let entry = resolution
        .locks
        .iter()
        .find(|entry| entry.name == loaded.pack.name);
    let effective = super::merge::merge(std::slice::from_ref(loaded), |_| true, &BTreeMap::new());
    let messages: BTreeMap<&str, &str> = loaded
        .pack
        .custom
        .iter()
        .map(|custom| (custom.id.as_str(), custom.message.as_str()))
        .collect();
    let rules: Vec<(String, &'static str, Category, Option<&str>)> = effective
        .levels()
        .into_iter()
        .map(|(rule, level)| {
            let category = effective.category(&rule);
            let message = messages.get(rule.as_str()).copied();
            (rule, super::update::level(level), category, message)
        })
        .collect();
    let pack = &loaded.pack;
    let source = origin(loaded, entry, lock.as_ref());
    let sha256 = entry.map(|entry| entry.sha256.as_str());
    let when = pack.when.as_ref().map(describe);
    let overrides: Vec<String> = pack
        .overrides
        .iter()
        .map(|item| item.files.join(", "))
        .collect();
    let mut out = std::io::stdout().lock();
    if args.format == ShowFormat::Json {
        let value = json!({
            "name": pack.name,
            "version": pack.version.to_string(),
            "source": source,
            "sha256": sha256,
            "minRasp": pack.min_rasp.to_string(),
            "extends": pack.extends,
            "when": when,
            "rules": rules.iter().map(|(rule, level, category, message)| json!({
                "rule": rule,
                "level": level,
                "category": category.id(),
                "message": message,
            })).collect::<Vec<Value>>(),
            "overrides": overrides,
            "ignorePatterns": pack.ignore_patterns,
        });
        writeln!(out, "{}", serde_json::to_string_pretty(&value)?)?;
        return Ok(ExitCode::SUCCESS);
    }
    writeln!(out, "{} {}", pack.name, pack.version)?;
    writeln!(out, "source   {source}")?;
    if let Some(sha256) = sha256 {
        writeln!(out, "sha256   {sha256}")?;
    }
    writeln!(out, "needs    rasp {} or newer", pack.min_rasp)?;
    if !pack.extends.is_empty() {
        writeln!(out, "extends  {}", pack.extends.join(", "))?;
    }
    writeln!(
        out,
        "applies  {}",
        when.map_or_else(|| "always".to_owned(), |when| format!("when {when}"))
    )?;
    writeln!(out, "\nRules ({})", rules.len())?;
    let width = rules.iter().map(|rule| rule.0.len()).max().unwrap_or(0);
    for (rule, level, category, message) in &rules {
        let mut line = format!("  {rule:<width$}  {level:<5}  {}", category.title());
        if let Some(message) = message {
            _ = write!(line, ": {message}");
        }
        writeln!(out, "{line}")?;
    }
    if !overrides.is_empty() {
        writeln!(out, "Overrides  {}", overrides.join("; "))?;
    }
    if !pack.ignore_patterns.is_empty() {
        writeln!(out, "Ignored    {}", pack.ignore_patterns.join(", "))?;
    }
    crate::footer::say(format!("Showed {} {}", pack.name, pack.version));
    Ok(ExitCode::SUCCESS)
}

struct Checker<'a> {
    root: &'a Path,
    store: &'a Store,
    snapshot: Vec<pack::Built>,
    index: Option<super::index::Index>,
    options: BTreeMap<&'a str, &'a UrlPack>,
}

impl Checker<'_> {
    fn body(&self, entry: &Locked) -> Result<(Vec<u8>, &'static str)> {
        if let Some(bytes) = self.store.raw_body(&entry.sha256) {
            if sha256_hex(&bytes) != entry.sha256 {
                bail!(
                    "the cached copy {} does not match the lock",
                    self.store.body_file(&entry.sha256).display()
                );
            }
            return Ok((bytes, "pack cache"));
        }
        if let Some(built) = self
            .snapshot
            .iter()
            .find(|built| built.sha256 == entry.sha256)
        {
            return Ok((built.body.clone().into_bytes(), "built into rasp"));
        }
        if self.store.offline {
            bail!("not in the pack cache, and RASP_OFFLINE is set");
        }
        let options = self.options.get(entry.spec.as_str()).copied();
        let token = remote::token(&entry.spec, options)?;
        let bytes = self
            .store
            .remote_body(&entry.url, &entry.sha256, token.as_ref())?;
        Ok((bytes, "downloaded"))
    }

    fn signature(&self, entry: &Locked, body: &[u8]) -> Result<()> {
        let options = self.options.get(entry.spec.as_str()).copied();
        let key = remote::key(self.root, &entry.spec, options)?.with_context(|| {
            format!(
                "the lock says {}, but rasp.toml gives this pack no key",
                entry.signer
            )
        })?;
        if key.signer != entry.signer {
            bail!(
                "rasp.toml gives key {}, but the lock says {}",
                key.signer,
                entry.signer
            );
        }
        let signature = match self.store.cached_signature(&entry.sha256) {
            Some(signature) => signature,
            None if self.store.offline => {
                bail!("its signature is not in the pack cache, and RASP_OFFLINE is set")
            }
            None => {
                let token = remote::token(&entry.spec, options)?;
                let signature =
                    remote::download(&remote::signature_url(&entry.url)?, token.as_ref())?;
                self.store.keep_signature(&entry.sha256, &signature)?;
                signature
            }
        };
        key.verify(&entry.spec, body, &signature)
    }

    fn indexed(&self, entry: &Locked) -> Result<()> {
        let Some(index) = self
            .index
            .as_ref()
            .filter(|index| index.key_id == entry.signer)
        else {
            return Ok(());
        };
        let listed = index
            .packs
            .get(&entry.name)
            .into_iter()
            .flatten()
            .find(|listed| listed.version.to_string() == entry.version);
        match listed {
            Some(listed) if listed.sha256 != entry.sha256 => bail!(
                "the signed index lists another sha256 for {} {}",
                entry.name,
                entry.version
            ),
            _ => Ok(()),
        }
    }

    fn check(&self, entry: &Locked) -> Result<&'static str> {
        if entry.signer == LOCAL_SIGNER {
            let path = self.root.join(&entry.url);
            let bytes =
                std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
            if sha256_hex(&bytes) != entry.sha256 {
                bail!("the file changed since the lock was written");
            }
            return Ok("local file");
        }
        let (body, from) = self.body(entry)?;
        if entry.signer.starts_with("ed25519:") {
            self.signature(entry, &body)?;
        }
        self.indexed(entry)?;
        Ok(from)
    }
}

pub(crate) fn verify(args: &VerifyArgs) -> Result<ExitCode> {
    let project = super::update::project(args.config.as_deref())?;
    let Some(lock) = lock::read(&project.root)? else {
        writeln!(
            std::io::stderr().lock(),
            "rasp: there is no {}, so there is nothing to verify; run rasp doctor update and commit it",
            lock::PATH
        )?;
        crate::footer::say("Verified 0 packs");
        return Ok(ExitCode::from(2));
    };
    let store = Store::new()?;
    let checker = Checker {
        root: &project.root,
        store: &store,
        snapshot: pack::snapshot()?,
        index: store.cached_index(),
        options: project
            .specs
            .iter()
            .filter_map(|entry: &PackEntry| entry.options().map(|options| (entry.spec(), options)))
            .collect(),
    };
    let mut out = std::io::stdout().lock();
    let mut failed = 0;
    for entry in &lock.packs {
        let label = format!("{} {}", entry.name, entry.version);
        match checker.check(entry) {
            Ok(from) => writeln!(out, "ok    {label}  {from}")?,
            Err(error) => {
                failed += 1;
                writeln!(out, "FAIL  {label}  {error:#}")?;
            }
        }
    }
    if failed > 0 {
        writeln!(
            out,
            "{} of {} in {} failed; a normal run downloads a damaged pack again, and rasp doctor update re-pins a changed one",
            failed,
            plural(lock.packs.len(), "pack"),
            lock::PATH
        )?;
        crate::footer::say(format!("Verified {}", plural(lock.packs.len(), "pack")));
        return Ok(ExitCode::from(1));
    }
    crate::footer::say(format!("Verified {}", plural(lock.packs.len(), "pack")));
    Ok(ExitCode::SUCCESS)
}
