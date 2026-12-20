use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use oxc_diagnostics::OxcDiagnostic;
use oxlint::js_config::{JsConfigLoaderCb, JsConfigResult, parse_js_config_response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cache;
use crate::child::{self, Outcome};

const TIMEOUT: Duration = Duration::from_secs(30);

const MARK: &str = "\u{1}rasp-oxlint-config\u{1}";

const SCRIPT: &str = r#"
const { pathToFileURL, fileURLToPath } = await import("node:url");
const { registerHooks } = await import("node:module");
const file = process.argv.at(-1);
const loaded = typeof registerHooks === "function" ? new Set() : null;
loaded && registerHooks({
  resolve(specifier, context, next) {
    const resolved = next(specifier, context);
    if (resolved.url.startsWith("file:")) loaded.add(fileURLToPath(resolved.url));
    return resolved;
  },
});
try {
  const module = await import(pathToFileURL(file).href);
  if (module.default === undefined) throw new Error("Configuration file has no default export.");
  const printed = { config: module.default, loaded: loaded && [...loaded] };
  process.stdout.write(MARK + JSON.stringify(printed), () => process.exit(0));
} catch (error) {
  process.stderr.write(String(error?.message ?? error), () => process.exit(1));
}
"#;

const LOCKFILES: &[&str] = &[
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "deno.lock",
];

const NO_RUNTIME: &str =
    "Install Node.js 22.18 or newer (or Bun or Deno), or convert the file to .oxlintrc.json.";

const FAILED: &str = "rasp runs the config with the runtime on PATH and installs nothing: install the project's dependencies so its imports resolve, or convert the file to .oxlintrc.json.";

#[derive(Debug, Clone, Copy)]
enum Kind {
    Node,
    Bun,
    Deno,
}

impl Kind {
    const fn name(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Bun => "bun",
            Self::Deno => "deno",
        }
    }
}

#[derive(Debug, Deserialize)]
struct Evaluated {
    config: Value,
    loaded: Option<Vec<PathBuf>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Read {
    path: PathBuf,
    content: Option<String>,
    fingerprint: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    runtimes: String,
    read: Vec<Read>,
    config: Value,
}

#[derive(Debug)]
struct Runtime {
    kind: Kind,
    path: PathBuf,
}

impl Runtime {
    const fn name(&self) -> &'static str {
        self.kind.name()
    }

    fn command(&self, script: &str, file: &Path) -> Command {
        let mut command = Command::new(&self.path);
        _ = match self.kind {
            Kind::Node => command.args(["--input-type=module", "-e"]),
            Kind::Bun => command.args(["--no-install", "-e"]),
            Kind::Deno => command.args(["eval", "--cached-only"]),
        };
        _ = command.arg(script).arg(file);
        if let Some(dir) = file.parent() {
            _ = command.current_dir(dir);
        }
        command
    }
}

pub(super) fn loader() -> JsConfigLoaderCb {
    Box::new(|paths| load(&paths, &runtimes(), TIMEOUT))
}

fn runtimes() -> Vec<Runtime> {
    [Kind::Node, Kind::Bun, Kind::Deno]
        .into_iter()
        .filter_map(|kind| child::on_path(kind.name()).map(|path| Runtime { kind, path }))
        .collect()
}

fn identity(runtimes: &[Runtime]) -> String {
    let mut identity = String::new();
    for runtime in runtimes {
        let meta = std::fs::metadata(&runtime.path).ok();
        let modified = meta
            .as_ref()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |time| time.as_nanos());
        _ = write!(
            identity,
            "{}={}:{}:{modified};",
            runtime.name(),
            runtime.path.display(),
            meta.map_or(0, |meta| meta.len()),
        );
    }
    identity
}

fn load(
    paths: &[String],
    runtimes: &[Runtime],
    limit: Duration,
) -> Result<Vec<JsConfigResult>, Vec<OxcDiagnostic>> {
    let root = std::env::current_dir().unwrap_or_default();
    let store = store(&root);
    let identity = identity(runtimes);
    let mut loaded = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        let file = Path::new(path);
        let slot = store.as_ref().map(|dir| slot(dir, file));
        let cached = slot.as_deref().and_then(|slot| cached(slot, &identity));
        let evaluated: Result<Value, String> = cached.map_or_else(
            || {
                let evaluated = evaluate(file, runtimes, limit)?;
                if let (Some(slot), Some(read)) = (slot.as_deref(), &evaluated.loaded) {
                    keep(slot, &identity, file, read, &evaluated.config);
                }
                Ok(evaluated.config)
            },
            Ok,
        );
        match evaluated {
            Ok(config) => loaded.push(json!({ "path": path, "config": config })),
            Err(error) => {
                let help = if runtimes.is_empty() {
                    NO_RUNTIME
                } else {
                    FAILED
                };
                errors.push(OxcDiagnostic::error(error).with_help(help));
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    parse_js_config_response(&json!({ "Success": loaded }).to_string())
}

fn store(root: &Path) -> Option<PathBuf> {
    if cache::disabled() {
        return None;
    }
    cache::repo_dir(root).map(|dir| dir.join("oxlint-config"))
}

fn slot(store: &Path, file: &Path) -> PathBuf {
    let key = cache::content(file.as_os_str().as_encoded_bytes());
    store.join(format!("{key:032x}.json"))
}

fn cached(slot: &Path, identity: &str) -> Option<Value> {
    let entry: Entry = serde_json::from_slice(&std::fs::read(slot).ok()?).ok()?;
    (entry.runtimes == identity && entry.read.iter().all(unchanged)).then_some(entry.config)
}

fn unchanged(read: &Read) -> bool {
    let Ok(bytes) = std::fs::read(&read.path) else {
        return read.content.is_none();
    };
    if read.fingerprint.is_some() && read.fingerprint == cache::fingerprint(&read.path) {
        return true;
    }
    read.content.as_deref() == Some(&hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    format!("{:032x}", cache::content(bytes))
}

fn keep(slot: &Path, identity: &str, file: &Path, loaded: &[PathBuf], config: &Value) {
    let mut paths: Vec<PathBuf> = loaded.to_vec();
    paths.push(file.to_path_buf());
    for dir in file.ancestors().skip(1) {
        paths.extend(LOCKFILES.iter().map(|name| dir.join(name)));
        if dir.join(".git").exists() {
            break;
        }
    }
    paths.sort();
    paths.dedup();
    let read = paths
        .into_iter()
        .map(|path| {
            let content = std::fs::read(&path).ok().map(|bytes| hex(&bytes));
            let fingerprint = content.as_ref().and_then(|_| cache::fingerprint(&path));
            Read {
                path,
                content,
                fingerprint,
            }
        })
        .collect();
    let entry = Entry {
        runtimes: identity.to_owned(),
        read,
        config: config.clone(),
    };
    let Ok(bytes) = serde_json::to_vec(&entry) else {
        return;
    };
    if let Some(dir) = slot.parent()
        && std::fs::create_dir_all(dir).is_ok()
    {
        let staged = slot.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&staged, bytes).is_ok() {
            drop(std::fs::rename(&staged, slot));
        }
    }
}

fn evaluate(file: &Path, runtimes: &[Runtime], limit: Duration) -> Result<Evaluated, String> {
    if runtimes.is_empty() {
        return Err(format!(
            "{} needs a JavaScript runtime to load, and rasp found none on PATH: it runs the file with Node.js 22.18 or newer, Bun or Deno.",
            file.display()
        ));
    }
    let script = SCRIPT.replace("MARK", &serde_json::to_string(MARK).unwrap_or_default());
    let mut failures = String::new();
    for runtime in runtimes {
        match run(runtime, &script, file, limit) {
            Ok(evaluated) => return Ok(evaluated),
            Err(error) => _ = write!(failures, "\n  {}: {error}", runtime.name()),
        }
    }
    Err(format!("Could not load {}:{failures}", file.display()))
}

fn run(runtime: &Runtime, script: &str, file: &Path, limit: Duration) -> Result<Evaluated, String> {
    let output = match child::run(&mut runtime.command(script, file), limit) {
        Outcome::Finished(output) => output,
        Outcome::Missing => return Err("not found".to_owned()),
        Outcome::TimedOut => return Err(format!("took longer than {} s", limit.as_secs())),
        Outcome::Failed(error) => return Err(error),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(stderr
            .trim()
            .lines()
            .next()
            .unwrap_or("exited with an error")
            .to_owned());
    }
    let printed = stdout
        .rsplit_once(MARK)
        .map(|(_, json)| json)
        .ok_or_else(|| "printed no config".to_owned())?;
    serde_json::from_str(printed).map_err(|error| error.to_string())
}
