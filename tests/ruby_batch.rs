use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const UGLY: &str = "x  =  1\nputs  x\n";
const NEAT: &str = "x = 1\nputs x\n";

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_RUBOCOP") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_RUBOCOP must point at the official rubocop in CI"
    );
    None
}

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn rasp(root: &Path, rubocop: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("RASP_RUBOCOP", rubocop)
        .env("RASP_NO_CACHE", "1")
        .env("RAYON_NUM_THREADS", "1")
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn alone(root: &Path, rubocop: &Path, rel: &str) -> String {
    let path = root.join(rel);
    let folder = path
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(root))
        .find(|dir| dir.join(".rubocop.yml").is_file())
        .unwrap_or_else(|| path.parent().unwrap());
    let name = path.strip_prefix(folder).unwrap();
    let output = Command::new(rubocop)
        .args([
            "--fix-layout",
            "--force-exclusion",
            "--stderr",
            "--format=quiet",
        ])
        .arg("--stdin")
        .arg(Path::new(".").join(name))
        .current_dir(folder)
        .stdin(std::fs::File::open(&path).unwrap())
        .output()
        .unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .replace("\r\n", "\n")
}

fn assert_like_alone(root: &Path, rubocop: &Path, names: &[&str]) {
    let expected: Vec<String> = names
        .iter()
        .map(|name| alone(root, rubocop, name))
        .collect();
    assert!(expected.iter().any(|text| text == NEAT), "{expected:?}");
    let text = rasp(root, rubocop, &["fmt"]);
    for (name, expected) in names.iter().zip(expected) {
        assert_eq!(read(root, name), expected, "{name}\n{text}");
    }
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel))
        .unwrap()
        .replace("\r\n", "\n")
}

#[test]
fn folders_that_rubocop_excludes_by_default_are_formatted_in_a_batch() {
    let Some(rubocop) = official() else {
        return;
    };
    let names = [
        "a.rb",
        "lib/tmp/y.rb",
        "lib/y.rb",
        "tmp/deep/x.rb",
        "tmp/x.rb",
    ];
    let (_dir, root) = project(&names.map(|name| (name, UGLY)));
    assert_like_alone(&root, &rubocop, &names);
}

const PLUGIN: &str = "require 'lint_roller'

module Extra
  class Plugin < LintRoller::Plugin
    def about
      LintRoller::About.new(name: 'extra', version: '1', homepage: '', description: '')
    end

    def supported?(context)
      context.engine == :rubocop
    end

    def rules(_context)
      LintRoller::Rules.new(type: :path, config_format: :rubocop, value: File.join(__dir__, 'extra.yml'))
    end
  end
end
";

#[test]
fn folders_that_a_plugin_excludes_by_default_count_from_the_folder_of_the_project() {
    let Some(rubocop) = official() else {
        return;
    };
    let (dir, root) = project(&[
        ("extra.rb", PLUGIN),
        (
            "extra.yml",
            "AllCops:\n  Exclude:\n    - bin/*\n    - skipped.rb\nLayout/ExtraSpacing:\n  Exclude:\n    - db/*\n",
        ),
        ("a.rb", UGLY),
        ("bin/b.rb", UGLY),
        ("db/c.rb", UGLY),
        ("lib/skipped.rb", UGLY),
        ("lib/z.rb", UGLY),
    ]);
    let plugin = dir.path().join("extra.rb").display().to_string();
    let config = format!(
        "plugins:\n  - extra:\n      require_path: '{plugin}'\n      plugin_class_name: Extra::Plugin\n"
    );
    std::fs::write(root.join(".rubocop.yml"), config).unwrap();
    let names = ["a.rb", "bin/b.rb", "db/c.rb", "lib/skipped.rb", "lib/z.rb"];
    assert_like_alone(&root, &rubocop, &names);
}

const STUCK: &str = "module Stuck
  def run(paths)
    loop { nil } if File.exist?(File.join(File.dirname(paths.first), 'stuck'))
    abort if File.exist?(File.join(File.dirname(paths.first), 'crash'))
    super
  end
end
RuboCop::Runner.prepend(Stuck)
";

fn stuck_project(marker: &str) -> (tempfile::TempDir, PathBuf) {
    let marker = format!("lib/m/{marker}");
    project(&[
        ("rasp.toml", "[limits]\ntimeout = 8\n"),
        (".rubocop.yml", "require: ./stuck.rb\n"),
        ("stuck.rb", STUCK),
        ("lib/a/a.rb", UGLY),
        ("lib/b/b.rb", UGLY),
        ("lib/m/m.rb", UGLY),
        (&marker, ""),
        ("lib/x/x.rb", UGLY),
        ("lib/y/y.rb", UGLY),
        ("lib/z/z.rb", UGLY),
    ])
}

const AROUND: [&str; 5] = [
    "lib/a/a.rb",
    "lib/b/b.rb",
    "lib/x/x.rb",
    "lib/y/y.rb",
    "lib/z/z.rb",
];

#[test]
fn a_file_that_never_ends_costs_one_time_limit() {
    let Some(rubocop) = official() else {
        return;
    };
    let (_dir, root) = stuck_project("stuck");
    let started = Instant::now();
    let text = rasp(&root, &rubocop, &["fmt"]);
    let took = started.elapsed();
    assert!(
        text.contains("lib/m/m.rb (rubocop") && text.contains("timed out after 8s)"),
        "{text}"
    );
    assert!(took >= Duration::from_secs(8), "{took:?}\n{text}");
    assert!(took < Duration::from_secs(24), "{took:?}\n{text}");
    assert_eq!(read(&root, "lib/m/m.rb"), UGLY);
    for name in AROUND {
        assert_eq!(read(&root, name), NEAT, "{name}\n{text}");
    }
}

#[test]
fn a_file_that_ends_rubocop_keeps_the_others_formatted() {
    let Some(rubocop) = official() else {
        return;
    };
    let (_dir, root) = stuck_project("crash");
    let text = rasp(&root, &rubocop, &["fmt"]);
    for name in AROUND {
        assert_eq!(read(&root, name), NEAT, "{name}\n{text}");
    }
}

#[test]
fn each_gem_of_a_repository_keeps_its_own_ruby_version() {
    let Some(rubocop) = official() else {
        return;
    };
    let gemspec = |ruby: &str| {
        format!("Gem::Specification.new do |s|\n  s.required_ruby_version = '>= {ruby}'\nend\n")
    };
    let short_hash = "def area(w, h)  =  { w:, h: }\n";
    let (_dir, root) = project(&[
        ("gems/a/a.gemspec", &gemspec("2.7")),
        ("gems/a/lib/a.rb", UGLY),
        ("gems/b/b.gemspec", &gemspec("3.2")),
        ("gems/b/lib/b.rb", short_hash),
        ("gems/b/lib/c.rb", UGLY),
    ]);
    let names = ["gems/a/lib/a.rb", "gems/b/lib/b.rb", "gems/b/lib/c.rb"];
    assert_like_alone(&root, &rubocop, &names);
    assert_ne!(read(&root, "gems/b/lib/b.rb"), short_hash);
}
