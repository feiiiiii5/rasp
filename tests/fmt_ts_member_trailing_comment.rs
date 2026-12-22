#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCES: &[&str] = &[
    "export type P = {\n  /** the command */\n  command: Array<string>; /** an id */\n  processId?: string | null;\n};\n",
    "interface I {\n  a: string; /* one */\n  b(): void; /* two */\n  new (): I; /* three */\n  [key: string]: unknown; /* four */\n  (x: number): void; /* five */\n  d: boolean; /* last */\n}\n",
    "type L = {\n  a: string, /* comma */\n  b: number,\n};\n",
    "interface B {\n  c: number /* before */;\n  e: string; /* x */ /* y */\n  f: string; // line\n  g: string /* both */; /* after */\n}\n",
    "type Q = { a: string; /* x */ b: number };\ntype R = { a: string; /* x */ };\ntype S = { a: string /* x */ };\n",
    "type T = {\n  a: string; /* x */ b: number;\n};\n",
    "interface N {\n  a: string /* none */\n  c(): void /* method */\n  d: () => void; /** more\n   * lines\n   */\n  e: { n: 1; /* nested */ }; /* outer */\n\n  f: boolean /* last */\n}\n",
    "type F = { a: string; /* x */\n  b: number };\ntype G = { static; /* x */\n  b: number };\n",
    "interface O {\n  a: string; /* same line */\n  /* own line */\n  b: number;\n  // prettier-ignore\n  q:   string; /* ignored */\n  /* own line last */\n}\n",
    "interface K {\n  static; /* x */\n  (): void;\n  a; /* call */\n  (): void;\n  get; /* y */\n  b: 1;\n  set; // line\n  c: 1;\n}\ntype H = { get; b; static };\ntype J = { a; (): void };\n",
    "interface C {\n  a /* call */;\n  (): void;\n  b; // line\n  (): void;\n  c; /* one */ /* two */\n  <T>(x: T): void;\n  static; /* x */\n}\ntype U = { a /* flat */; (): void };\n",
    "declare global {\n  interface Window {\n    a: string; /** doc */\n    b: number;\n  }\n}\n",
];

fn prettier() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_PRETTIER") {
        return PathBuf::from(path);
    }
    let names: &[&str] = if cfg!(windows) {
        &["prettier.cmd", "prettier.exe"]
    } else {
        &["prettier"]
    };
    std::env::var_os("PATH")
        .map_or_default(|paths| {
            std::env::split_paths(&paths)
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("prettier must be installed to run the parity tests"))
}

fn format_stdin(program: &Path, prefix: &[&str], semi: bool, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join(".prettierrc"), format!("{{\"semi\":{semi}}}"))
        .unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", "members.ts"])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{}: {error}", program.display()));
    child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("no stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|error| panic!("{error}"));
    child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"))
}

fn formatted(program: &Path, prefix: &[&str], semi: bool, text: &str) -> String {
    let output = format_stdin(program, prefix, semi, text);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{} refused {text:?}: {}",
        program.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn block_comments_after_a_type_member_match_prettier_and_stay_put() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for semi in [true, false] {
        for source in SOURCES {
            let once = formatted(&rasp, &["fmt"], semi, source);
            assert_eq!(
                once,
                formatted(&prettier, &[], semi, source),
                "semi {semi}: {source:?}"
            );
            assert_eq!(
                formatted(&rasp, &["fmt"], semi, &once),
                once,
                "second pass, semi {semi}: {source:?}"
            );
        }
    }
}

#[test]
fn a_comment_between_a_computed_member_and_a_call_signature_stays_put() {
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let source = "interface I {\n  [k]; /* computed */\n  (): void\n}\n";
    let once = formatted(&rasp, &["fmt"], false, source);
    assert_eq!(once, source);
    assert_eq!(formatted(&rasp, &["fmt"], false, &once), once);
}
