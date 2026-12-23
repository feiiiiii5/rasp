use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const LEAKING: [&str; 7] = [
    "RASP_",
    "GITHUB_",
    "GIT_",
    "CI",
    "NO_COLOR",
    "FORCE_COLOR",
    "CLICOLOR",
];

pub(crate) struct Sandbox {
    _dir: tempfile::TempDir,
    pub(crate) root: PathBuf,
    pub(crate) home: PathBuf,
}

#[derive(Debug, Clone)]
pub(crate) struct Run {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) line: String,
}

impl Run {
    pub(crate) fn from(line: String, output: &Output) -> Self {
        let run = Self {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            line,
        };
        assert!(
            run.code != Some(101) && !run.stderr.contains("panicked at"),
            "panic in {run}"
        );
        run
    }

    #[track_caller]
    pub(crate) fn exits(self, code: i32) -> Self {
        assert_eq!(self.code, Some(code), "{self}");
        self
    }

    #[track_caller]
    pub(crate) fn out(self, needle: &str) -> Self {
        assert!(
            self.stdout.contains(needle),
            "no `{needle}` on stdout of {self}"
        );
        self
    }

    #[track_caller]
    pub(crate) fn err(self, needle: &str) -> Self {
        assert!(
            self.stderr.contains(needle),
            "no `{needle}` on stderr of {self}"
        );
        self
    }

    #[track_caller]
    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|error| panic!("{error} in {self}"))
    }
}

impl std::fmt::Display for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "`{}`, exit {:?}\n--- stdout\n{}\n--- stderr\n{}",
            self.line, self.code, self.stdout, self.stderr
        )
    }
}

impl Sandbox {
    pub(crate) fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let base = dunce::simplified(&base).to_path_buf();
        let sandbox = Self {
            _dir: dir,
            root: base.join("repo"),
            home: base.join("home"),
        };
        std::fs::create_dir_all(&sandbox.root).unwrap();
        std::fs::create_dir_all(&sandbox.home).unwrap();
        std::fs::write(
            sandbox.home.join("gitconfig"),
            "[user]\nname = dev\nemail = dev@example.com\n[core]\nautocrlf = false\nsafecrlf = false\n[init]\ndefaultBranch = main\n[protocol \"file\"]\nallow = always\n",
        )
        .unwrap();
        for (path, text) in files {
            sandbox.write(path, text);
        }
        sandbox
    }

    pub(crate) fn repo(files: &[(&str, &str)]) -> Self {
        let sandbox = Self::new(files);
        sandbox.git(&["init", "-q"]);
        sandbox.commit("start");
        sandbox
    }

    pub(crate) fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    pub(crate) fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let path = self.path(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    pub(crate) fn read(&self, path: &str) -> String {
        String::from_utf8(std::fs::read(self.path(path)).unwrap()).unwrap()
    }

    #[track_caller]
    pub(crate) fn git(&self, args: &[&str]) {
        drop(self.git_in(&self.root, args));
    }

    pub(crate) fn try_git(&self, args: &[&str]) -> bool {
        let mut command = self.clean(Command::new("git"), &self.root);
        command.args(args).output().unwrap().status.success()
    }

    #[track_caller]
    pub(crate) fn git_in(&self, dir: &Path, args: &[&str]) -> String {
        let output = self
            .clean(Command::new("git"), dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub(crate) fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&[
            "commit",
            "-q",
            "--no-verify",
            "--allow-empty",
            "-m",
            message,
        ]);
    }

    pub(crate) fn clean(&self, mut command: Command, dir: &Path) -> Command {
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            if LEAKING.iter().any(|prefix| text.starts_with(prefix)) {
                _ = command.env_remove(&name);
            }
        }
        _ = command
            .current_dir(dir)
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("XDG_CACHE_HOME", self.home.join("cache"))
            .env("XDG_CONFIG_HOME", self.home.join("config"))
            .env("GIT_CONFIG_GLOBAL", self.home.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CEILING_DIRECTORIES", self.root.parent().unwrap())
            .env("RASP_CACHE_DIR", self.home.join("rasp-cache"))
            .env("RASP_TOOLS_DIR", tools_dir())
            .env("COLUMNS", "120")
            .stdin(Stdio::null());
        command
    }

    pub(crate) fn command<S: AsRef<OsStr>>(&self, args: &[S]) -> Command {
        self.command_in(&self.root, args)
    }

    pub(crate) fn command_in<S: AsRef<OsStr>>(&self, dir: &Path, args: &[S]) -> Command {
        let mut command = self.clean(Command::new(env!("CARGO_BIN_EXE_rasp")), dir);
        _ = command.args(args);
        command
    }

    pub(crate) fn rasp<S: AsRef<OsStr>>(&self, args: &[S]) -> Run {
        run(&mut self.command(args))
    }

    pub(crate) fn rasp_in<S: AsRef<OsStr>>(&self, dir: &str, args: &[S]) -> Run {
        run(&mut self.command_in(&self.path(dir), args))
    }

    pub(crate) fn files(&self) -> BTreeMap<String, Vec<u8>> {
        snapshot(&self.root)
    }
}

pub(crate) fn tools_dir() -> PathBuf {
    std::env::var_os("RASP_TOOLS_DIR").map_or_else(
        || Path::new(env!("CARGO_TARGET_TMPDIR")).join("rasp-tools"),
        PathBuf::from,
    )
}

pub(crate) fn run(command: &mut Command) -> Run {
    let line = std::iter::once("rasp".to_owned())
        .chain(
            command
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned()),
        )
        .collect::<Vec<_>>()
        .join(" ");
    Run::from(line, &command.output().unwrap())
}

pub(crate) fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().is_some_and(|name| name == ".git") {
                continue;
            }
            let meta = std::fs::symlink_metadata(&path).unwrap();
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_symlink() {
                let target = std::fs::read_link(&path).unwrap();
                drop(found.insert(name, target.to_string_lossy().into_owned().into_bytes()));
            } else {
                drop(found.insert(name, std::fs::read(&path).unwrap_or_default()));
            }
        }
    }
    found
}
