use std::process::Command;

const DEPTH: usize = 30_000;

fn nested(open: &str, close: &str) -> String {
    format!("{}{}", open.repeat(DEPTH), close.repeat(DEPTH))
}

#[test]
fn code_nested_too_deep_inside_another_file_does_not_stop_the_run() {
    let lists = nested("[", "]");
    let rules = nested("a{", "}");
    for (name, text, refused) in [
        ("a.md", format!("```postcss\n{rules}\n```\n"), false),
        ("a.md", format!("```css\n{rules}\n```\n"), true),
        ("a.md", format!("```python3\nx = {lists}\n```\n"), true),
        ("a.md", format!("```py3\nx = {lists}\n```\n"), true),
        ("a.md", format!("```pyi\nx = {lists}\n```\n"), true),
        ("a.md", format!("```pycon\n>>> x = {lists}\n```\n"), true),
        ("a.js", format!("a = css`{rules}`;\n"), false),
        (
            "a.ts",
            format!("@Component({{ styles: [`{rules}`] }})\nclass A {{}}\n"),
            false,
        ),
    ] {
        let project = tempfile::tempdir().unwrap();
        let deep = project.path().join(name);
        let other = project.path().join("b.json");
        std::fs::write(&deep, &text).unwrap();
        std::fs::write(&other, "{\"a\":1}\n").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache"])
            .current_dir(project.path())
            .output()
            .unwrap();
        let start = text.get(..20).unwrap();
        assert_eq!(
            output.status.code(),
            Some(if refused { 2 } else { 0 }),
            "{start}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(&other).unwrap(),
            "{ \"a\": 1 }\n",
            "{start}"
        );
        let kept = std::fs::read_to_string(&deep).unwrap();
        assert!(kept.contains(&rules) || kept.contains(&lists), "{start}");
    }
}

#[test]
fn expressions_nested_too_deep_in_markup_do_not_stop_the_run() {
    let lists = nested("[", "]");
    for (name, text, refused) in [
        ("a.astro", format!("<p>{{/* a */ {lists}}}</p>\n"), true),
        (
            "a.astro",
            format!("{{a && <p><!-- {{` --><b>{{{lists}}}</b></p>}}\n"),
            false,
        ),
        (
            "a.astro",
            format!("---\nconst a = {lists};\n---\n<p>a</p>\n"),
            false,
        ),
        (
            "a.svelte",
            format!("<p>{{/a/.test(b) && {lists}}}</p>\n"),
            true,
        ),
        (
            "a.svelte",
            format!("<svelte:head><title>{{{lists}}}</title></svelte:head>\n"),
            true,
        ),
        (
            "a.component.html",
            format!("<p>{{{{{lists}}}}}</p>\n"),
            false,
        ),
    ] {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join(name);
        std::fs::write(&path, &text).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache"])
            .current_dir(project.path())
            .output()
            .unwrap();
        let start = text.get(..20).unwrap();
        assert_eq!(
            output.status.code(),
            Some(if refused { 2 } else { 0 }),
            "{start}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let kept = std::fs::read_to_string(&path).unwrap();
        assert!(kept.contains(&lists), "{start}");
    }
}
