use std::io::Write as _;
use std::process::{Command, Stdio};

const CONDITION: &str =
    "{{- if .Values.enabled }}\nmetadata:\n    name: {{ .Release.Name }}\n{{- end }}\n";
const VALUES: &str =
    "password: '{{ .Values.password }}'\ntext: |\n        {{ .Values.text | nindent 8 }}\n";
const PLAIN: &str = "a:   1\n";

fn rasp(project: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .arg("--no-cache")
        .current_dir(project)
        .output()
        .unwrap()
}

#[test]
fn the_templates_of_a_helm_chart_stay_as_written() {
    let project = tempfile::tempdir().unwrap();
    let files = [
        ("chart/Chart.yaml", "apiVersion: v2\n", "apiVersion: v2\n"),
        ("chart/values.yaml", PLAIN, "a: 1\n"),
        ("chart/templates/a.yaml", CONDITION, CONDITION),
        ("chart/templates/sub/b.yaml", VALUES, VALUES),
        ("chart/charts/c/Chart.yaml", "name: c\n", "name: c\n"),
        ("chart/charts/c/templates/c.yml", VALUES, VALUES),
        ("templates/d.yaml", PLAIN, "a: 1\n"),
    ];
    for (name, source, _) in files {
        let path = project.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }
    for args in [
        &["fmt"][..],
        &[
            "fmt",
            "chart/templates/a.yaml",
            "chart/templates/sub/b.yaml",
        ],
        &["fmt", "--check"],
    ] {
        let output = rasp(project.path(), args);
        assert!(
            output.status.success(),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        for (name, _, expected) in files {
            assert_eq!(
                std::fs::read_to_string(project.path().join(name)).unwrap(),
                expected,
                "{name} after {args:?}"
            );
        }
    }
}

#[test]
fn a_helm_template_on_stdin_comes_back_as_written() {
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(project.path().join("templates")).unwrap();
    std::fs::write(project.path().join("Chart.yaml"), "name: a\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "templates/a.yaml"])
        .current_dir(project.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(VALUES.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), VALUES);
}
