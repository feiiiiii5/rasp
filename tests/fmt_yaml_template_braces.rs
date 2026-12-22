use std::process::Command;

const CASES: &[(&str, &str)] = &[
    ("a:   {{ .Values.a }}\n", "a: {{ .Values.a }}\n"),
    ("a:   {{.Values.a}} # why\n", "a: {{.Values.a}} # why\n"),
    ("a: {{ 'x' }}\nb:   1\n", "a: {{ 'x' }}\nb: 1\n"),
    ("a: [{{ x }},{{ y }}]\n", "a: [{{ x }}, {{ y }}]\n"),
    ("a: {b: {{ x }}}\n", "a: { b: {{ x }} }\n"),
    ("a:\n    - {{ x }}\n", "a:\n  - {{ x }}\n"),
    ("a:   {{{ x }}}\n", "a: {{{ x }}}\n"),
    ("{{ x }}:   1\n", "{{ x }}: 1\n"),
    ("{{ x }}\n", "{{ x }}\n"),
    ("a: {{b: c}}\n", "a: {{b: c}}\n"),
    ("a: { {b: c}: d}\n", "a: { { b: c }: d }\n"),
    ("a: {{b: c}: d}\n", "a: { { b: c }: d }\n"),
];

#[test]
fn template_braces_in_yaml_stay_together() {
    for (source, expected) in CASES {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("a.yaml");
        std::fs::write(&path, source).unwrap();
        for run in ["first", "second"] {
            let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
                .args(["fmt", "--no-cache", "a.yaml"])
                .current_dir(project.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{source:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                *expected,
                "{run} run of {source:?}"
            );
        }
    }
}
