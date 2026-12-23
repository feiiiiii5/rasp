#![cfg(feature = "js")]

use std::process::Command;

fn write(root: &std::path::Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn deadcode(root: &std::path::Path, args: &[&str]) -> (String, String, Option<i32>) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("deadcode")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.code(),
    )
}

#[test]
fn fix_keeps_the_files_that_a_route_table_names() {
    for app in ["app", "source/web"] {
        let dir = tempfile::tempdir().unwrap();
        let file = |rel: &str| format!("{app}/{rel}");
        let page = "export const loader = () => 1;\nexport default () => null;\n";
        let config = format!("export default {{ appDirectory: '{app}' }};\n");
        write(
            dir.path(),
            &[
                (
                    "package.json",
                    "{\"name\":\"site\",\"private\":true,\"devDependencies\":{\"@react-router/dev\":\"1.0.0\"}}\n",
                ),
                ("react-router.config.ts", &config),
                (
                    &file("routes.ts"),
                    "import { index, layout, route } from '@react-router/dev/routes';\nimport { flatRoutes } from '@react-router/fs-routes';\nexport default [\n  index('home.tsx'),\n  route('/', 'home.tsx', { id: '' }),\n  layout('./shell/frame.tsx', [route('a/:id', 'shell/item.tsx')]),\n  ...(await flatRoutes({ rootDirectory: 'pages' })),\n];\n",
                ),
                (&file("home.tsx"), page),
                (&file("shell/frame.tsx"), page),
                (&file("shell/item.tsx"), page),
                (&file("pages/about.tsx"), page),
                (&file("lost.tsx"), page),
            ],
        );
        for _ in 0..2 {
            drop(deadcode(dir.path(), &["--fix", "--allow-remove-files"]));
        }
        for kept in [
            "home.tsx",
            "shell/frame.tsx",
            "shell/item.tsx",
            "pages/about.tsx",
        ] {
            let text = std::fs::read_to_string(dir.path().join(file(kept))).unwrap();
            assert_eq!(text, page, "{app}: {kept}");
        }
        assert!(dir.path().join(file("routes.ts")).is_file(), "{app}");
        assert!(!dir.path().join(file("lost.tsx")).exists(), "{app}");
    }
}

#[test]
fn fix_keeps_the_files_of_a_site_that_a_script_starts_in_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            (
                "package.json",
                "{\"name\":\"site\",\"private\":true,\"scripts\":{\"dev\":\"vitepress dev --port 80 ./manual/\"},\"devDependencies\":{\"left-pad\":\"1.0.0\",\"vitepress\":\"1.0.0\",\"tone-kit\":\"1.0.0\"}}\n",
            ),
            (
                "node_modules/vitepress/package.json",
                "{\"name\":\"vitepress\",\"bin\":{\"vitepress\":\"cli.js\"}}\n",
            ),
            (
                "manual/.vitepress/config.ts",
                "import { nav } from './nav';\nexport default { nav };\n",
            ),
            (
                "node_modules/left-pad/package.json",
                "{\"name\":\"left-pad\"}\n",
            ),
            ("manual/.vitepress/nav.ts", "export const nav = [];\n"),
            (
                "manual/.vitepress/theme/index.ts",
                "import Box from './Box.vue';\nexport default { Box };\n",
            ),
            (
                "manual/.vitepress/theme/Box.vue",
                "<template><b /></template>\n",
            ),
            (
                "manual/list.data.ts",
                "export declare const data: string[];\nexport default { load: () => [] };\n",
            ),
            (
                "manual/guide/index.md",
                "# Guide\n\n<script setup>\nimport { data } from '../list.data'\nimport { tone } from 'tone-kit'\nimport Card from '../parts/Card.vue'\nimport {\n  wide,\n} from '@/parts/wide'\n</script>\n\n<<< @/samples/first.ts\n<<< ../samples/second.ts#part{1}\n",
            ),
            ("manual/parts/Card.vue", "<template><i /></template>\n"),
            ("manual/parts/wide.ts", "export const wide = 1;\n"),
            ("manual/samples/first.ts", "export const first = 1;\n"),
            ("manual/samples/second.ts", "export const second = 1;\n"),
            ("manual/parts/lost.ts", "export const lost = 1;\n"),
        ],
    );
    for _ in 0..2 {
        drop(deadcode(dir.path(), &["--fix", "--allow-remove-files"]));
    }
    for kept in [
        ".vitepress/config.ts",
        ".vitepress/nav.ts",
        ".vitepress/theme/index.ts",
        ".vitepress/theme/Box.vue",
        "list.data.ts",
        "parts/Card.vue",
        "parts/wide.ts",
        "samples/first.ts",
        "samples/second.ts",
    ] {
        assert!(dir.path().join("manual").join(kept).is_file(), "{kept}");
    }
    let data = std::fs::read_to_string(dir.path().join("manual/list.data.ts")).unwrap();
    assert!(data.contains("export declare const data"), "{data}");
    assert!(!dir.path().join("manual/parts/lost.ts").exists());
    let manifest = std::fs::read_to_string(dir.path().join("package.json")).unwrap();
    assert!(manifest.contains("tone-kit"), "{manifest}");
    assert!(!manifest.contains("left-pad"), "{manifest}");
}

#[test]
fn the_mdx_components_file_of_next_is_used() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            (
                "package.json",
                "{\"name\":\"site\",\"private\":true,\"dependencies\":{\"next\":\"1.0.0\"}}\n",
            ),
            ("app/page.jsx", "export default () => null;\n"),
            (
                "mdx-components.jsx",
                "import { heading } from './heading';\nexport const useMDXComponents = () => ({ h1: heading });\n",
            ),
            ("heading.jsx", "export const heading = 'h1';\n"),
            ("lost.jsx", "export const lost = 1;\n"),
        ],
    );
    drop(deadcode(dir.path(), &["--fix", "--allow-remove-files"]));
    let components = std::fs::read_to_string(dir.path().join("mdx-components.jsx")).unwrap();
    assert!(
        components.contains("export const useMDXComponents"),
        "{components}"
    );
    assert!(dir.path().join("heading.jsx").is_file());
    assert!(!dir.path().join("lost.jsx").exists());
}
