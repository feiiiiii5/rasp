#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const PAGE: &str = "<div>
<script type=\"text/x-template\">
      <div   class=\"a\">
        {{ x }}
      </div>
</script>
<script type=\"text/plain\">
    plain   text
      more
</script>
<script>
      const = ;
        if (x) {\t


      }
</script>
<style>
  a{color:red
</style>
</div>
";

const COMPONENT: &str = "<template><p>hi</p></template>
<script>
    export   default {a:1};
      x
</script>
<style lang=\"scss\">
  a{color:red}
</style>
";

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

fn format_stdin(program: &Path, prefix: &[&str], config: &str, name: &str, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join(".prettierrc"), config).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", name])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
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

#[test]
fn script_and_style_bodies_that_do_not_format_print_dedented_as_prettier_does() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for config in [
        "{}",
        "{\"embeddedLanguageFormatting\": \"off\"}",
        "{\"embeddedLanguageFormatting\": \"off\", \"vueIndentScriptAndStyle\": true}",
    ] {
        for (name, text) in [("page.html", PAGE), ("component.vue", COMPONENT)] {
            let expected = format_stdin(&prettier, &[], config, name, text);
            assert_eq!(
                expected.status.code(),
                Some(0),
                "prettier refused {name}: {}",
                String::from_utf8_lossy(&expected.stderr)
            );
            let actual = format_stdin(&rasp, &["fmt"], config, name, text);
            assert_eq!(
                actual.status.code(),
                Some(0),
                "rasp refused {name}: {}",
                String::from_utf8_lossy(&actual.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&actual.stdout),
                String::from_utf8_lossy(&expected.stdout),
                "{name} with {config}"
            );
        }
    }
}
