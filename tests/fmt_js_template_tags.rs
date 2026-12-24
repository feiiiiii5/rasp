#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn format(name: &str, source: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", name])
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
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_template_tag_that_is_a_script_statement_stays_on_its_line() {
    for (source, expected) in [
        ("{{ content }}\n", "{{ content }}\n"),
        (
            "const a = 'b'\n{{ content }}\nc()\n",
            "const a = \"b\";\n{{ content }}\nc();\n",
        ),
        (
            "function a() {\n    {{ page.title | upcase }}\n}\n",
            "function a() {\n  {{ page.title | upcase }}\n}\n",
        ),
        ("{{ 'a' }};\n", "{{ 'a' }};\n"),
        (
            "{{ data | json }};\n(function () {a()})()\n",
            "{{ data | json }};\n(function () {\n  a();\n})();\n",
        ),
        ("{{ 'a;b' }}\n", "{{ 'a;b' }}\n"),
        ("{{ a(); }}\n", "{\n  {\n    a();\n  }\n}\n"),
        ("{{ a }} // b\n", "{{ a }} // b\n"),
        ("{{ a /* b */ }}\n", "{{ a /* b */ }}\n"),
        (
            "if(a){{b()}}else{{c();d()}}\n",
            "if (a) {{b()}} else {\n  {\n    c();\n    d();\n  }\n}\n",
        ),
        ("{{\n  a()\n}}\n", "{\n  {\n    a();\n  }\n}\n"),
        ("{ { a() } }\n", "{\n  {\n    a();\n  }\n}\n"),
        ("{ a() }\n", "{\n  a();\n}\n"),
        ("{{}}\n", "{\n  {\n  }\n}\n"),
        ("if (a) {b({c})}\n", "if (a) {\n  b({ c });\n}\n"),
    ] {
        for name in ["a.js", "a.ts", "a.jsx"] {
            let printed = format(name, source);
            assert_eq!(printed, expected, "{name}: {source}");
            assert_eq!(format(name, &printed), expected, "{name}: {source}");
        }
    }
}
