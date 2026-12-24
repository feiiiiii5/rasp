use std::path::PathBuf;
use std::process::Command;

fn rubocop() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_RUBOCOP") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_RUBOCOP must point at the official rubocop in CI"
    );
    None
}

fn fixed(source: &str) -> Option<String> {
    let rubocop = rubocop()?;
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write("a.rb", source);
    write(
        ".rubocop.yml",
        "require: ./cops.rb\nAllCops:\n  NewCops: disable\n",
    );
    write(
        "cops.rb",
        "module Example
  class Broken < RuboCop::Cop::Base
    extend RuboCop::Cop::AutoCorrector

    def on_send(node)
      return unless node.method?(:old)

      add_offense(node, message: 'Write new.') { |corrector| corrector.replace(node, 'new(') }
    end
  end
end
",
    );
    drop(
        Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["lint", "--fix", "a.rb"])
            .current_dir(dir.path())
            .env("RASP_RUBOCOP", rubocop)
            .env("RASP_NO_CACHE", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap(),
    );
    Some(std::fs::read_to_string(dir.path().join("a.rb")).unwrap())
}

fn assert_fixed(source: &str, expected: &str) {
    if let Some(fixed) = fixed(source) {
        assert_eq!(fixed, expected);
    }
}

#[test]
fn an_escaped_interpolation_in_a_regexp_stays_escaped() {
    assert_fixed(
        "# frozen_string_literal: true\n\nputs(/[^#\\{b}]/, /\\A[#\\{]/, /a\\'b/)\n",
        "# frozen_string_literal: true\n\nputs(/[^#\\{b}]/, /\\A[#\\{]/, /a'b/)\n",
    );
}

#[test]
fn a_fix_that_breaks_the_syntax_is_left_out() {
    assert_fixed(
        "# frozen_string_literal: true\n\nputs \"a\"\nold 1\n",
        "# frozen_string_literal: true\n\nputs 'a'\nold 1\n",
    );
}

#[test]
fn a_fix_that_breaks_the_syntax_is_left_out_with_windows_line_ends() {
    let source = "# frozen_string_literal: true\r\n\r\nputs \"a\"\r\nold 1\r\n";
    if let Some(fixed) = fixed(source) {
        assert_eq!(
            fixed.replace("\r\n", "\n"),
            "# frozen_string_literal: true\n\nputs 'a'\nold 1\n"
        );
    }
}

#[test]
fn assertions_and_operators_keep_their_operands() {
    let source = "# frozen_string_literal: true

describe 'x' do
  it 'adds' do
    result = 1 + 1
    result.should == 2
    result.should_not == nil
    result.should != nil
    expect(result).to be == nil
    insist { result } == 'two'
    result.should === 2
  end
end
";
    assert_fixed(source, source);
}

#[test]
fn code_next_to_an_access_modifier_stays() {
    assert_fixed(
        "class A; private; X = 1; end\n",
        "class A\n  private\n\n  X = 1\nend\n",
    );
}

#[test]
fn local_variables_of_a_settings_file_stay() {
    let source = "# frozen_string_literal: true

http_path = '/'
css_dir = 'public/stylesheets'
output_style = :compressed
";
    assert_fixed(source, source);
}

#[test]
fn values_and_places_stay_as_written() {
    let source = "# frozen_string_literal: true

eval('raise', nil, 'template.erb', 40)
list = 1, *[2, 3]
text = '%s %s' % %w[a b]
(first, _), last = [1, 2], 3
puts list, text, first, last
";
    assert_fixed(
        source,
        &source.replace("(first, _), last", "(first,), last"),
    );
}

#[cfg(unix)]
#[test]
fn a_running_rubocop_server_keeps_working() {
    let Some(rubocop) = rubocop() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let caches = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
    let run = |program: &std::path::Path, args: &[&str]| {
        let mut command = Command::new(program);
        _ = command.args(args).current_dir(dir.path());
        _ = command.env("RUBOCOP_CACHE_ROOT", caches.path());
        _ = command.env("RASP_RUBOCOP", &rubocop);
        _ = command.env("RASP_NO_CACHE", "1");
        _ = command.env_remove("GITHUB_ACTIONS");
        command
            .stderr(std::process::Stdio::null())
            .output()
            .unwrap()
    };
    let source = "# frozen_string_literal: true\n\nputs \"a\"\n";
    let wanted = "# frozen_string_literal: true\n\nputs 'a'\n";
    write(".rubocop.yml", "AllCops:\n  NewCops: disable\n");
    write("Gemfile", "");
    write("a.rb", source);
    write("b.rb", source);
    drop(run(&rubocop, &["--start-server"]));
    let status = || String::from_utf8(run(&rubocop, &["--server-status"]).stdout).unwrap();
    let running = status();
    assert!(running.contains("is running"), "{running}");
    write(".rubocop", "--server\n");
    drop(run(
        env!("CARGO_BIN_EXE_rasp").as_ref(),
        &["lint", "--fix", "a.rb"],
    ));
    std::fs::remove_file(dir.path().join(".rubocop")).unwrap();
    let after = status();
    drop(run(&rubocop, &["--autocorrect", "b.rb"]));
    drop(run(&rubocop, &["--stop-server"]));
    assert_eq!(after, running);
    assert_eq!(read("a.rb"), wanted);
    assert_eq!(read("b.rb"), wanted);
}

#[cfg(unix)]
#[test]
fn a_file_is_fixed_whatever_its_name_and_not_when_its_encoding_would_change() {
    let Some(rubocop) = rubocop() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let source = b"# frozen_string_literal: true\n\nputs \"a\"\n";
    let wanted = b"# frozen_string_literal: true\n\nputs 'a'\n";
    let latin =
        b"# encoding: iso-8859-1\n# frozen_string_literal: true\n\nputs \"\xe9\".bytesize, \"a\"\n";
    let names = ["-dash.rb", "[g]lob*.rb", "a b.rb"];
    std::fs::write(
        dir.path().join(".rubocop.yml"),
        "AllCops:\n  NewCops: disable\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("latin.rb"), latin).unwrap();
    for name in names {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--fix", "."])
        .current_dir(dir.path())
        .env("RASP_RUBOCOP", rubocop)
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains("latin.rb was not fixed, because it is written in iso-8859-1"),
        "{said}"
    );
    assert_eq!(std::fs::read(dir.path().join("latin.rb")).unwrap(), latin);
    for name in names {
        assert_eq!(
            std::fs::read(dir.path().join(name)).unwrap(),
            wanted,
            "{name}"
        );
    }
}

#[test]
fn a_file_in_another_encoding_is_not_formatted() {
    let Some(rubocop) = rubocop() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let source = "# encoding: iso-8859-1\n\nputs   \"\u{e9}\".bytesize\n";
    let path = dir.path().join("a.rb");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(dir.path())
        .env("RASP_RUBOCOP", rubocop)
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains("a.rb names another encoding than UTF-8"),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
}

#[cfg(unix)]
#[test]
fn a_rubocop_that_writes_a_file_itself_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("rubocop");
    std::fs::write(
        &fake,
        "#!/bin/sh\nfor a in \"$@\"; do\n  case $a in\n    --out=*) printf '{\"files\":[]}' > \"${a#--out=}\" ;;\n    a.rb|*/a.rb) printf 'changed\\n' > \"$a\" ;;\n  esac\ndone\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("a.rb"), "puts 'a'\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--fix", "a.rb"])
        .current_dir(&project)
        .env("RASP_RUBOCOP", &fake)
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("RuboCop wrote a.rb itself"), "{stderr}");
}
