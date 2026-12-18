use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(30);

const MARK: &str = "\u{1}rasp-prettier-config\u{1}";

const SCRIPT: &str = r#"
const [, file, spec] = process.argv;
const { pathToFileURL } = require("node:url");
const { createRequire } = require("node:module");
const ignored = new Set(["MODULE_NOT_FOUND", "ERR_REQUIRE_ESM", "ERR_PACKAGE_PATH_NOT_EXPORTED", "ERR_REQUIRE_ASYNC_MODULE"]);
async function load() {
  if (!spec) return (await import(pathToFileURL(file).href)).default;
  const require = createRequire(file);
  try {
    const required = require(spec);
    return process.features.require_module && required.__esModule ? required.default : required;
  } catch (error) {
    if (!ignored.has(error?.code)) throw error;
  }
  return (await import(pathToFileURL(require.resolve(spec)).href)).default;
}
const plain = (key, value) =>
  key === "plugins" && Array.isArray(value)
    ? value.map((plugin) => (typeof plugin === "string" ? plugin : "[plugin object]"))
    : typeof value === "bigint" ? String(value) : value;
load().then(
  (config) => process.stdout.write(MARK + JSON.stringify(config ?? null, plain), () => process.exit(0)),
  (error) => process.stderr.write(String(error?.message ?? error), () => process.exit(1)),
);
"#;

#[derive(Debug, Clone)]
pub(super) enum NodeError {
    Missing,
    Failed(String),
    TimedOut(Duration),
}

type Slot = Arc<OnceLock<Result<Value, NodeError>>>;
type Key = (PathBuf, Option<String>);
type Cache = Mutex<HashMap<Key, (Option<SystemTime>, Slot)>>;

static CACHE: OnceLock<Cache> = OnceLock::new();

pub(super) fn evaluate(config: &Path, spec: Option<&str>) -> Result<Value, NodeError> {
    let modified = std::fs::metadata(config)
        .and_then(|meta| meta.modified())
        .ok();
    let key = (config.to_path_buf(), spec.map(str::to_owned));
    let mut cache = CACHE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let entry = cache
        .entry(key)
        .or_insert_with(|| (modified, Slot::default()));
    if entry.0 != modified {
        *entry = (modified, Slot::default());
    }
    let slot = Arc::clone(&entry.1);
    drop(cache);
    slot.get_or_init(|| run(config, spec, TIMEOUT)).clone()
}

pub(super) fn run(config: &Path, spec: Option<&str>, limit: Duration) -> Result<Value, NodeError> {
    let script = SCRIPT.replace("MARK", &serde_json::to_string(MARK).unwrap_or_default());
    let config = dunce::simplified(config);
    let mut command = Command::new("node");
    _ = command.arg("-e").arg(script).arg(config).args(spec);
    if let Some(dir) = config.parent() {
        _ = command.current_dir(dir);
    }
    _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(NodeError::Missing),
        Err(error) => return Err(NodeError::Failed(error.to_string())),
    };
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let status = wait(&mut child, limit)?;
    let output = Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = stderr
            .trim()
            .lines()
            .next()
            .unwrap_or("node exited with an error");
        return Err(NodeError::Failed(message.to_owned()));
    }
    let json = stdout
        .rsplit_once(MARK)
        .map(|(_, json)| json)
        .ok_or_else(|| NodeError::Failed("node printed no config".to_owned()))?;
    serde_json::from_str(json).map_err(|error| NodeError::Failed(error.to_string()))
}

struct Output {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            drop(pipe.read_to_end(&mut bytes));
        }
        bytes
    })
}

fn wait(child: &mut Child, limit: Duration) -> Result<ExitStatus, NodeError> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if started.elapsed() >= limit => {
                drop(child.kill());
                drop(child.wait());
                return Err(NodeError::TimedOut(limit));
            }
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(error) => return Err(NodeError::Failed(error.to_string())),
        }
    }
}
