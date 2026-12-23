use std::path::Path;
use std::process::{Command, Output};

const PRINTS_ON_LOAD: &str = "puts 'Fetching https://example.com/gem.git'\n";

const PRINTS_ONCE: &str = "marker = File.join(__dir__, 'marker')
unless File.exist?(marker)
  File.write(marker, '')
  puts 'Fetching https://example.com/gem.git'
end
";

fn project(cops: &str) -> Option<tempfile::TempDir> {
    if std::env::var_os("RASP_PARITY_RUBOCOP").is_none() {
        assert!(
            std::env::var_os("CI").is_none(),
            "RASP_PARITY_RUBOCOP must point at the official rubocop in CI"
        );
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write(".rubocop.yml", "require: ./cops.rb\n");
    write("cops.rb", cops);
    write("a.rb", "X = {a: 1}.freeze\n");
    write("b.rb", "Y = {b: 2}.freeze\n");
    Some(dir)
}

fn rasp(dir: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(arguments)
        .current_dir(dir)
        .env(
            "RASP_RUBOCOP",
            std::env::var_os("RASP_PARITY_RUBOCOP").unwrap(),
        )
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn read(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("a.rb")).unwrap()
}

#[test]
fn a_line_printed_while_the_config_loads_stays_out_of_the_file() {
    for cops in [PRINTS_ON_LOAD, PRINTS_ONCE] {
        let Some(dir) = project(cops) else {
            return;
        };
        let output = rasp(dir.path(), &["fmt", "a.rb"]);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!(read(dir.path()), "X = { a: 1 }.freeze\n", "{errors}");

        let Some(dir) = project(cops) else {
            return;
        };
        let output = rasp(dir.path(), &["fmt", "."]);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!(read(dir.path()), "X = { a: 1 }.freeze\n", "{errors}");
        let second = std::fs::read_to_string(dir.path().join("b.rb")).unwrap();
        assert_eq!(second, "Y = { b: 2 }.freeze\n", "{errors}");
    }
}

#[test]
fn a_line_printed_while_the_config_loads_does_not_stop_lint() {
    let Some(dir) = project(PRINTS_ON_LOAD) else {
        return;
    };
    let output = rasp(dir.path(), &["lint", "--output-format", "concise", "a.rb"]);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("Layout/SpaceInsideHashLiteralBraces"),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    drop(rasp(dir.path(), &["lint", "--fix", "a.rb"]));
    assert!(read(dir.path()).ends_with("X = { a: 1 }.freeze\n"));
}
