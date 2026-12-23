#![cfg(feature = "js")]

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const APP: &str = "{\"name\":\"app\",\"type\":\"module\",\"main\":\"index.js\"}";
const EMPTY: &str = "export {};\n";

fn write(root: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn report(root: &Path) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--lang", "js", "--reporter", "json"])
        .current_dir(root)
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut out = Vec::new();
    for issue in value["js"]["issues"].as_array().unwrap() {
        for (kind, items) in issue.as_object().unwrap() {
            for item in items.as_array().into_iter().flatten() {
                let name = item["name"].as_str().unwrap_or_default();
                out.push(format!("{kind} {name}"));
            }
        }
    }
    out.sort();
    out
}

fn found(files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), files);
    report(dir.path())
}

fn unused(files: &[(&str, &str)]) -> Vec<String> {
    found(files)
        .into_iter()
        .filter(|line| line.starts_with("files ") || line.starts_with("unresolved "))
        .collect()
}

#[test]
fn an_export_opened_again_below_a_null_target_is_used() {
    let manifest = "{\"name\":\"x\",\"exports\":{\"./*\":\"./src/*.js\",\"./internal/*\":null,\"./internal/public/*\":\"./src/internal/public/*.js\"}}";
    let files = [
        ("package.json", manifest),
        ("src/a.js", EMPTY),
        ("src/internal/b.js", EMPTY),
        ("src/internal/public/p.js", EMPTY),
    ];
    assert_eq!(unused(&files), ["files src/internal/b.js"]);
}

#[test]
fn a_template_tag_in_text_hides_no_import() {
    let app = "// Uses the <template> tag, see the docs.\nimport { used } from \"./used.ts\";\nconst text = \"<template>\";\nconst tick = /`/;\nconst star = /[/*]/;\nconst half = 4 / 2;\nimport { also } from './also.ts';\nconst end = `</template>`;\nexport default class X { x = [used, also, text, end]; <template>{{this.x}} it's</template> }\n";
    let files = [
        ("package.json", "{\"name\":\"h1\",\"main\":\"main.ts\"}"),
        ("main.ts", "import X from \"./app.gts\";\nnew X();\n"),
        ("app.gts", app),
        ("used.ts", "export const used = 1;\n"),
        ("also.ts", "export const also = 1;\n"),
        ("idle.ts", EMPTY),
    ];
    assert_eq!(unused(&files), ["files idle.ts"]);
}

#[test]
fn a_file_name_with_loader_signs_is_found() {
    let files = [
        ("package.json", APP),
        (
            "index.js",
            "import './bang!.js';\nimport './c#x/z.js';\nimport './plain.js?raw';\n",
        ),
        ("bang!.js", EMPTY),
        ("c#x/z.js", EMPTY),
        ("plain.js", EMPTY),
        ("idle.js", EMPTY),
    ];
    assert_eq!(unused(&files), ["files idle.js"]);
}

#[test]
fn prose_in_a_comment_is_no_import() {
    let index = "/**\n * @import url(\"theme.css\") is added by the build.\n */\nexport const a = 1;\n/**\n * @import statements aren't handled here\n */\nexport const b = 1;\n// @import is not allowed here, use \"foo\" instead\n// @type {import(\"left-pad\")}\n/** @import { T } from './types.ts' */\n";
    let files = [
        ("package.json", APP),
        ("index.js", index),
        ("types.ts", "export type T = 1;\n"),
    ];
    assert_eq!(found(&files), Vec::<String>::new());
}

#[test]
fn a_workspace_pattern_that_matches_the_root_reads_it_once() {
    let files = [
        (
            "package.json",
            "{\"name\":\"root\",\"main\":\"index.js\",\"workspaces\":[\"**\"],\"dependencies\":{\"idle-package\":\"1.0.0\"}}",
        ),
        ("index.js", EMPTY),
        ("a/package.json", "{\"name\":\"a\",\"main\":\"index.js\"}"),
        ("a/index.js", EMPTY),
    ];
    assert_eq!(found(&files), ["dependencies idle-package"]);
}

#[test]
fn react_router_files_are_found_in_every_app_folder() {
    let routes = "import { index, route, relative } from \"@react-router/dev/routes\";\nimport { admin } from \"./admin-routes\";\nconst r = relative(\"src/app/feat\");\nconst dir = \"deep\";\nexport default [index(\"./home.tsx\"), route(\"x\", \"../features/x/route.tsx\"), r.route(\"y\", \"y.tsx\"), route(\"z\", `${dir}/z.tsx`), ...admin];\n";
    let component = "export default function View() { return null; }\n";
    let files = [
        (
            "package.json",
            "{\"name\":\"c2\",\"devDependencies\":{\"@react-router/dev\":\"7.0.0\"}}",
        ),
        (
            "react-router.config.ts",
            "export default { ssr: true, appDirectory: 'src/app' };\n",
        ),
        ("src/app/routes.ts", routes),
        (
            "src/app/admin-routes.ts",
            "import { route } from \"@react-router/dev/routes\";\nexport const admin = [route(\"admin\", \"admin.tsx\")];\n",
        ),
        ("src/app/root.tsx", component),
        ("src/app/entry.client.tsx", EMPTY),
        ("src/app/home.tsx", component),
        ("src/app/admin.tsx", component),
        ("src/app/feat/y.tsx", component),
        ("src/app/deep/z.tsx", component),
        ("src/features/x/route.tsx", component),
        ("src/features/idle.tsx", component),
    ];
    assert_eq!(unused(&files), ["files src/features/idle.tsx"]);
}

#[test]
fn webpack_entries_start_at_the_context_and_at_joined_paths() {
    let config = "const path = require('path');\nmodule.exports = (env) => ({ context: __dirname + '/client', entry: { main: './app.js', b: ['./b'], c: path.resolve(__dirname, 'web', 'start.js'), d: `${__dirname}/cl/four.js` } });\n";
    let files = [
        (
            "package.json",
            "{\"name\":\"a2\",\"scripts\":{\"build\":\"webpack\"},\"devDependencies\":{\"webpack\":\"5.0.0\"}}",
        ),
        ("webpack.config.js", config),
        ("client/app.js", "import './part.js';\n"),
        ("client/part.js", EMPTY),
        ("client/b.js", EMPTY),
        ("web/start.js", EMPTY),
        ("cl/four.js", EMPTY),
        ("client/idle.js", EMPTY),
        ("web/idle.js", EMPTY),
    ];
    assert_eq!(
        unused(&files),
        ["files client/idle.js", "files web/idle.js"]
    );
}

#[test]
fn vite_pages_and_absolute_imports_start_at_the_root_setting() {
    let manifest = "{\"name\":\"c1\",\"scripts\":{\"build\":\"vite build\"},\"devDependencies\":{\"vite\":\"6.0.0\"}}";
    for config in [
        "import { resolve } from 'node:path';\nimport { defineConfig } from 'vite';\nconst root = resolve(__dirname, 'web');\nexport default defineConfig(({ mode }) => ({ root, mode }));\n",
        "export default { root: 'web' };\n",
    ] {
        let files = [
            ("package.json", manifest),
            ("vite.config.js", config),
            (
                "web/index.html",
                "<SCRIPT TYPE=\"module\" SRC=\"/boot.js\"></SCRIPT>\n<script>var a = \"<!--\";</script>\n<script type=module src=./late.js></script>\n",
            ),
            ("web/boot.js", "import '/lib/k.js';\n"),
            ("web/late.js", EMPTY),
            ("web/lib/k.js", EMPTY),
            ("web/idle.js", EMPTY),
        ];
        assert_eq!(unused(&files), ["files web/idle.js"], "{config}");
    }
}

#[test]
fn test_patterns_start_at_the_jest_root() {
    for (config, want) in [
        (
            "module.exports = { rootDir: '..', testMatch: ['<rootDir>/verify/**/*.js'] };\n",
            vec!["files other/c.js"],
        ),
        (
            "module.exports = () => {\n  const top = '..';\n  return { rootDir: top, testMatch: ['<rootDir>/verify/**/*.js'] };\n};\n",
            vec!["files other/c.js"],
        ),
        (
            "const env = { context: 'browser' };\nmodule.exports = { testEnvironmentOptions: env, testMatch: ['<rootDir>/../verify/**/*.js'] };\n",
            vec!["files other/c.js"],
        ),
        (
            "const path = require('path');\nmodule.exports = { rootDir: path.dirname(require.resolve('./package.json')), testMatch: ['<rootDir>/../verify/**/*.js'] };\n",
            vec!["files other/c.js"],
        ),
        (
            "const resolve = require('./wrap');\nmodule.exports = resolve('base', { testMatch: ['<rootDir>/../verify/**/*.js'], setupFiles: ['../other/c.js'] });\n",
            Vec::new(),
        ),
    ] {
        let files = [
            (
                "package.json",
                "{\"name\":\"j\",\"scripts\":{\"test\":\"jest --config cfg/jest.config.js\"},\"devDependencies\":{\"jest\":\"29.0.0\"}}",
            ),
            ("cfg/jest.config.js", config),
            (
                "cfg/wrap.js",
                "module.exports = (name, config) => config;\n",
            ),
            ("verify/a/b.js", EMPTY),
            ("other/c.js", EMPTY),
        ];
        let mut found = unused(&files);
        found.retain(|line| line != "files cfg/wrap.js");
        assert_eq!(found, want, "{config}");
    }
}

#[test]
fn storybook_folders_of_stories_are_read() {
    let files = [
        (
            "package.json",
            "{\"name\":\"s\",\"scripts\":{\"book\":\"storybook dev\"},\"devDependencies\":{\"@storybook/react\":\"8.0.0\"}}",
        ),
        (
            ".storybook/main.ts",
            "export default { stories: [{ directory: '../kit', files: '*.story.tsx' }] };\n",
        ),
        ("kit/a.story.tsx", "export default {};\n"),
        ("kit/idle.tsx", EMPTY),
    ];
    assert_eq!(unused(&files), ["files kit/idle.tsx"]);
}

#[test]
fn published_files_are_found_in_the_source_folder() {
    let files = [
        (
            "package.json",
            "{\"name\":\"r\",\"exports\":{\"./x/*\":\"./dist/x/*.js\",\"./y\":\"./dist/y.js\"}}",
        ),
        (
            "tsconfig.json",
            "{\"compilerOptions\":{\"outDir\":\"dist\",\"rootDir\":\"lib\"}}",
        ),
        ("lib/x/a.ts", EMPTY),
        ("lib/x/n/b.tsx", EMPTY),
        ("lib/y.ts", EMPTY),
        ("lib/idle.ts", EMPTY),
    ];
    assert_eq!(unused(&files), ["files lib/idle.ts"]);
}

#[test]
fn a_source_is_used_before_and_after_a_build() {
    let sources = [
        (
            "package.json",
            "{\"name\":\"r\",\"main\":\"./dist/api.js\"}",
        ),
        (
            "tsconfig.json",
            "{\"compilerOptions\":{\"outDir\":\"dist\",\"rootDir\":\"lib\"}}",
        ),
        (".gitignore", "dist\n"),
        ("lib/api.ts", EMPTY),
        ("src/api.ts", EMPTY),
    ];
    assert_eq!(unused(&sources), ["files src/api.ts"]);
    let built = [sources.as_slice(), &[("dist/api.js", EMPTY)]].concat();
    assert_eq!(unused(&built), ["files src/api.ts"]);
}

#[test]
fn an_alias_built_from_a_constant_is_followed() {
    let config = "const path = require('path');\nconst src = path.join(__dirname, 'web');\nmodule.exports = { resolve: { alias: { $l: `${src}/lib` } } };\n";
    let files = [
        (
            "package.json",
            "{\"name\":\"al\",\"main\":\"index.js\",\"scripts\":{\"build\":\"webpack\"},\"devDependencies\":{\"webpack\":\"5.0.0\"}}",
        ),
        ("webpack.config.js", config),
        ("index.js", "import '$l/b';\n"),
        ("web/lib/b.js", EMPTY),
        ("web/lib/idle.js", EMPTY),
    ];
    assert_eq!(unused(&files), ["files web/lib/idle.js"]);
}

#[test]
fn mocha_reads_the_folders_it_is_given() {
    for (script, want) in [
        ("mocha --recursive spec", vec!["files idle.js"]),
        ("mocha spec", vec!["files idle.js", "files spec/deep/c.js"]),
        ("mocha spec/ --recursive", vec!["files idle.js"]),
        (
            "mocha --delay --timeout 5000 spec",
            vec!["files idle.js", "files spec/deep/c.js"],
        ),
    ] {
        let manifest = format!(
            "{{\"name\":\"m\",\"scripts\":{{\"check\":\"{script}\"}},\"devDependencies\":{{\"mocha\":\"10.0.0\"}}}}"
        );
        let files = [
            ("package.json", manifest.as_str()),
            ("spec/b.js", EMPTY),
            ("spec/deep/c.js", EMPTY),
            ("idle.js", EMPTY),
        ];
        assert_eq!(unused(&files), want, "{script}");
    }
}

#[test]
fn a_worker_named_with_a_template_is_used() {
    let files = [
        ("package.json", APP),
        (
            "index.js",
            "new Worker(new URL(`./worker.js`, import.meta.url));\n",
        ),
        ("worker.js", EMPTY),
        ("idle.js", EMPTY),
    ];
    assert_eq!(unused(&files), ["files idle.js"]);
}

#[test]
fn flat_routes_of_the_app_folder_leave_helpers_out() {
    let files = [
        (
            "package.json",
            "{\"name\":\"y1\",\"devDependencies\":{\"@react-router/dev\":\"7.0.0\"}}",
        ),
        ("react-router.config.ts", "export default { ssr: true };\n"),
        (
            "app/routes.ts",
            "import { flatRoutes } from \"@react-router/fs-routes\";\nexport default flatRoutes({ rootDirectory: \".\" });\n",
        ),
        ("app/root.tsx", EMPTY),
        ("app/about.tsx", EMPTY),
        ("app/team/route.tsx", EMPTY),
        ("app/components/idle.tsx", EMPTY),
    ];
    assert_eq!(unused(&files), ["files app/components/idle.tsx"]);
}

#[test]
fn a_null_target_hides_only_the_folder_it_names() {
    let files = [
        (
            "package.json",
            "{\"name\":\"t4\",\"exports\":{\"./*\":\"./build/*.js\",\"./internal/*\":null}}",
        ),
        (
            "tsconfig.json",
            "{\"compilerOptions\":{\"outDir\":\"${configDir}/build\",\"rootDir\":\"${configDir}\"}}",
        ),
        ("code/a.ts", EMPTY),
        ("code/internal/x.ts", EMPTY),
        ("internal/y.ts", EMPTY),
    ];
    assert_eq!(unused(&files), ["files internal/y.ts"]);
}

fn ends_soon(files: &[(&str, &str)]) {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), files);
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--lang", "js"])
        .current_dir(dir.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(30) {
            child.kill().unwrap();
            drop(child.wait());
            panic!("rasp deadcode took more than 30 seconds");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn long_comments_pages_and_configs_take_little_time() {
    let bundle = "x=>import(\"./a.js\").then(function(){return 1});".repeat(20_000);
    let tags = " * @import x\n".repeat(30_000);
    let index = format!("/* {bundle} */\nexport const a = 1;\n/**\n{tags} */\n");
    let page = "<p>lorem ipsum</p><!-- x --><script>a()</script>".repeat(30_000);
    let config = "const f=(x)=>[x,x];const g=(x)=>f(f(f(f(f(f(x))))));const h=(x)=>g(g(g(g(x))));export default {root:\"web\",x:h(1)};\n";
    let doubled = (1..40)
        .map(|n| format!("const a{n}=path.join(a{0},a{0});", n - 1))
        .collect::<Vec<_>>()
        .concat();
    let config = format!("const a0=\"abcdefgh\";{doubled}{config}");
    ends_soon(&[
        (
            "package.json",
            "{\"name\":\"t\",\"main\":\"index.js\",\"scripts\":{\"build\":\"vite\"},\"devDependencies\":{\"vite\":\"6.0.0\"}}",
        ),
        ("index.js", &index),
        ("index.html", &page),
        ("vite.config.js", &config),
    ]);
}

#[test]
fn knip_paths_win_over_an_installed_package_of_the_same_name() {
    let files = [
        (
            "package.json",
            "{\"name\":\"app\",\"dependencies\":{\"utils\":\"1.0.0\"}}",
        ),
        (
            "knip.json",
            "{\"entry\":[\"src/index.ts\"],\"paths\":{\"utils/*\":[\"./src/utils/*\"]}}",
        ),
        (
            "node_modules/utils/package.json",
            "{\"name\":\"utils\",\"version\":\"1.0.0\"}",
        ),
        ("node_modules/utils/fmt.js", "module.exports = {};\n"),
        (
            "src/index.ts",
            "import { fmt } from \"utils/fmt\";\nconsole.log(fmt);\n",
        ),
        ("src/utils/fmt.ts", "export const fmt = 1;\n"),
    ];
    assert_eq!(unused(&files), Vec::<String>::new());
}
