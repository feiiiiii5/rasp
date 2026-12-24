#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCES: &[&str] = &[
    "this.exports=(\n// START\nfunction f(a){return a}\n)(x);\n",
    "a=(\n/* b */\nfunction(){return 1}\n)();\n",
    "const a=(\n// c\n()=>1\n)();\n",
    "(\n// d\nfunction(){return 1}\n)();\n",
    "foo((\n// e\nfunction(){return 1}\n)());\n",
    "a=(// h\nfunction(){return 1}\n)();\n",
    "a=(\n// j\nfunction(){return 1}\n)`x`;\n",
    "function k(){return (\n// k\nfunction(){return 1}\n)()}\n",
    "a=(function(){return 1} /* t */)();\n",
    "a=(function(){return 1} // t\n)();\n",
    "a=(function(){return 1}\n// t\n)();\n",
    "a=(function(){return 1} /* t */)(1);\n",
    "a=(function(){return 1} /* t */)`x`;\n",
    "a=(function(){return 1}) /* o */ ();\n",
    "a=(/* b */ function(){})();\n",
    "a=(/* c */()=>1)();\n",
    "a=(\n// prettier-ignore\nfunction (  ){  return 1 }\n)();\n",
    "a=(\n// c\nfunction(){return 1}\n)().then(b).then(c).catch(d);\n",
    "a=(\n// c\n()=>{return 1}\n)?.();\n",
    "a=((\n// c\nfunction(){return 1}\n))();\n",
    "a=(/* 1 */(/* 2 */function(){return 1}))();\n",
    "!(\n// c\nfunction(){return 1}\n)();\n",
    "(/* s */function(){return 1})();\n",
    "a=(\n/* c */\nasync function*f(){return 1}\n)(function(){return 2});\n",
    "const {a}=(\n// c\nfunction(){return 1}\n)();\n",
    "if((\n// c\nfunction(){return 1}\n)()){x}\n",
    "a = /* x */ (/* y */function(){return 1})();\n",
    "a=(/* y */function(){return 1})(/* d */ 1);\n",
    "export default (\n// e\nfunction(){return 1}\n)();\n",
    "a = b ? (\n// e\nfunction(){return 1}\n)() : 2;\n",
    "a = {b: (\n// e\nfunction(){return 1}\n)()};\n",
    "a = (\n// e\nfunction(){return 1}\n)().b;\n",
    "a = /* x */ (function(){return 1})();\n",
    "a=(function(){return 1})(/* d */);\n",
    "a=(function(){return 1})`${/* i */1}`;\n",
    "a=(/** @type {F} */(function(){return 1}))();\n",
    "a=(function(){return 1} /* t */)().then(b).then(c).catch(d);\n",
    "a=(()=>1 /* t */)();\n",
    "a=(()=>{return 1} /* t */)?.();\n",
    "a=(function(){return 1} /* t */)().b /* u */;\n",
    "x((function(){return 1} /* t */)() /* u */, 1) // v\n",
    "a=(\n// l\nfunction(){return 1} /* t */)();\nb() // w\n",
    "a=(function(){return 1 /* i */} /* t */ /* u */)();\n",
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

fn format_stdin(program: &Path, prefix: &[&str], name: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", name])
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
    let Output {
        status,
        stdout,
        stderr,
    } = child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(
        status.success(),
        "{} on {name}: {}",
        program.display(),
        String::from_utf8_lossy(&stderr)
    );
    String::from_utf8(stdout).unwrap_or_else(|error| panic!("{error}"))
}

fn rasp(name: &str, text: &str) -> String {
    format_stdin(Path::new(env!("CARGO_BIN_EXE_rasp")), &["fmt"], name, text)
}

#[test]
fn comments_around_a_called_function_stay_inside_its_parentheses() {
    let prettier = prettier();
    let mut wrong = Vec::new();
    for source in SOURCES {
        let once = rasp("a.js", source);
        let expected = format_stdin(&prettier, &[], "a.js", source);
        if once != expected {
            wrong.push(format!("{source}rasp:\n{once}prettier:\n{expected}"));
        }
        let twice = rasp("a.js", &once);
        if twice != once {
            wrong.push(format!("{source}first:\n{once}second:\n{twice}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
