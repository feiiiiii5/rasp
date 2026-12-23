use std::process::{Command, Output, Stdio};

const ERB_VALUE: &str =
    "one:\n  fields:   <%= { indexed_by: :all, sorted_by: :newest }.to_json %>\n";
const ERB: &str = "production:\n<% if ENV[\"DATABASE_URL\"] %>\n  url:   <%= ENV[\"DATABASE_URL\"] %>\n<% else %>\n  database:   app\n<% end %>\n";

fn rasp(source: &str, args: &[&str]) -> (Output, String) {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("database.yml");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache"])
        .args(args)
        .arg("database.yml")
        .current_dir(project.path())
        .output()
        .unwrap();
    (output, std::fs::read_to_string(&path).unwrap())
}

fn assert_left(source: &str) {
    let (output, text) = rasp(source, &[]);
    assert!(output.status.success(), "{source:?} {output:?}");
    assert_eq!(text, source);
    let printed = printed(&output);
    assert!(
        printed.contains("database.yml is completed by ERB, so it was left unformatted"),
        "{source:?} {printed}"
    );
    let (output, text) = rasp(source, &["--check"]);
    assert_eq!(output.status.code(), Some(2), "{source:?} {output:?}");
    assert_eq!(text, source);
    let printed = self::printed(&output);
    assert!(
        printed.contains("the file is completed by ERB, so it was not checked"),
        "{source:?} {printed}"
    );
}

fn printed(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned() + &String::from_utf8_lossy(&output.stdout)
}

#[test]
fn yaml_that_erb_completes_stays_as_written() {
    for source in [ERB, ERB_VALUE] {
        assert_left(source);
    }
}

#[test]
fn ruby_inside_a_tag_is_never_rewritten() {
    for source in [
        "a: [<%= \"x,y\" %>]\n",
        "key: <%= foo(\"a\n      b\") %>\nb:    1\n",
        "a: [<%= \"x,y\" + \"<%\" %>]\n",
        "<% if x %>\n- - a\n  - b\n- c\n<% end %>\n",
    ] {
        assert_left(source);
    }
}

#[test]
fn a_file_skipped_for_its_missing_pragma_is_not_called_a_template() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join(".prettierrc"), "requirePragma: true\n").unwrap();
    std::fs::write(project.path().join("database.yml"), ERB_VALUE).unwrap();
    for args in [
        ["fmt", "--no-cache"].as_slice(),
        &["fmt", "--no-cache", "--check"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(args)
            .arg("database.yml")
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?} {output:?}");
        assert!(!printed(&output).contains("ERB"), "{args:?} {output:?}");
    }
}

#[test]
fn yaml_that_erb_completes_is_echoed_from_stdin_and_not_passed_by_check() {
    use std::io::Write as _;
    for (args, code) in [([].as_slice(), 0), (&["--check"], 2)] {
        let project = tempfile::tempdir().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "--stdin-filepath", "database.yml"])
            .args(args)
            .current_dir(project.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(ERB.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(code), "{args:?} {output:?}");
        if args.is_empty() {
            assert_eq!(String::from_utf8_lossy(&output.stdout), ERB);
        }
        assert!(printed(&output).contains("ERB"), "{args:?} {output:?}");
    }
}

#[test]
fn yaml_with_erb_values_is_formatted() {
    let (output, text) = rasp("a:   <%= x %>\nb:    1\n", &[]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text, "a: <%= x %>\nb: 1\n");
}

#[test]
fn quotes_around_an_erb_value_stay() {
    for (source, expected) in [
        (
            "password:   '<%= password %>'\nname:   'app'\n",
            "password: '<%= password %>'\nname: \"app\"\n",
        ),
        (
            "url:   '<%= ENV[\"URL\"] %>'\n",
            "url: '<%= ENV[\"URL\"] %>'\n",
        ),
        ("a:   \"it's <%= x %>\"\n", "a: \"it's <%= x %>\"\n"),
    ] {
        let (output, text) = rasp(source, &[]);
        assert!(output.status.success(), "{source:?} {output:?}");
        assert_eq!(text, expected);
        let (output, _) = rasp(expected, &["--check"]);
        assert!(output.status.success(), "{expected:?} {output:?}");
    }
}

#[test]
fn a_tag_that_writes_its_own_lines_keeps_its_indent() {
    assert_left("hosts:\n    - <%= hosts.join(\"\\n    - \") %>\nb: 1\n");
    let (output, text) = rasp("hosts:\n  - <%= hosts.join(\"\\n  - \") %>\nb:   1\n", &[]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text, "hosts:\n  - <%= hosts.join(\"\\n  - \") %>\nb: 1\n");
}

#[test]
fn a_long_tag_whose_later_lines_stay_in_place_is_not_joined_to_its_key() {
    assert_left("a:\n  <%= foo(x,\n  y) %>\n");
}

#[test]
fn a_long_output_tag_that_stays_in_place_does_not_stop_the_formatting() {
    let source = "run: |\n  <%= foo(x,\n    y) %>\nb:   1\n";
    for source in [source.to_owned(), source.replace('\n', "\r\n")] {
        let (output, text) = rasp(&source, &[]);
        assert!(output.status.success(), "{source:?} {output:?}");
        assert_eq!(
            text.replace('\r', ""),
            "run: |\n  <%= foo(x,\n    y) %>\nb: 1\n"
        );
        let (output, _) = rasp(&text, &["--check"]);
        assert!(output.status.success(), "{text:?} {output:?}");
    }
}

#[test]
fn broken_yaml_without_erb_is_an_error() {
    let (output, text) = rasp("a: b\n c: d\n", &[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(text, "a: b\n c: d\n");
}

#[test]
fn templates_with_generated_entries_stay_as_written() {
    for source in [
        "<% 3.times do |n| %>\nuser_<%= n %>:\n  name:   x\n<% end %>\n",
        "defaults:   &defaults\n  <%= adapter %>\nproduction:\n  <<: *defaults\n",
        "a:\r\n<% if x %>\r\n  b:   1\r\n<% else %>\r\n  b:   2\r\n<% end %>\r\n",
        "\u{feff}a:\n<% if x %>\n  b:   1\n<% end %>",
        "\u{feff}<%= adapter %>\nb:    1\n",
        "a:\n  <%= foo(x,\n    y) %>\n",
        "list:\n  <%= items.map { |i|\n    i\n  }.join %>\n",
        "key:\n  <% 1 -%>\n  - 1\n",
    ] {
        assert_left(source);
    }
}

#[test]
fn broken_yaml_beside_erb_is_still_an_error() {
    for source in [
        "a: <%= x %>\nb: c\n d: e\n",
        "<% if x %>\na:\n  - b\n c: d\n<% end %>\n",
        "a: [<%= x %>\n",
        "a: b\n c: d\n# <% x\n",
    ] {
        let (output, text) = rasp(source, &[]);
        assert_eq!(output.status.code(), Some(2), "{source:?} {output:?}");
        assert_eq!(text, source);
    }
}

#[test]
fn an_output_line_that_stays_in_place_does_not_stop_the_formatting() {
    let source = "env:   {A:    1}\nrun: |\n  cat <<EOF\n  <%= body %>\n  EOF\n";
    let (output, text) = rasp(source, &[]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        text,
        "env: { A: 1 }\nrun: |\n  cat <<EOF\n  <%= body %>\n  EOF\n"
    );
}

#[cfg(unix)]
#[test]
fn a_deeply_nested_template_from_stdin_fits_a_small_stack() {
    use std::io::Write as _;
    let project = tempfile::tempdir().unwrap();
    let source: String = (0..250)
        .map(|depth| format!("{}k:\n", "  ".repeat(depth)))
        .chain([format!("{}b: <%= x %>\n", "  ".repeat(250))])
        .collect();
    let mut child = Command::new("sh")
        .args(["-c", "ulimit -s 1024 && exec \"$0\" \"$@\""])
        .arg(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "--stdin-filepath", "database.yml"])
        .current_dir(project.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), source);
}
