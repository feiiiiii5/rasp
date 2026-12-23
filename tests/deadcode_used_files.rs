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

#[test]
fn scripts_run_in_the_folder_they_change_to() {
    let workflow = "on: push\ndefaults:\n  run:\n    working-directory: common\njobs:\n  a:\n    steps:\n      - run: node first.js\n      - working-directory: my tools\n        run: node t.js\n      - working-directory: ${{ matrix.dir }}\n        run: node ./scripts/run\n";
    let files = [
        (
            "package.json",
            "{\"name\":\"w\",\"scripts\":{\"a\":\"cd web && cd deep && node start.js && cd .. && node up\",\"b\":\"(cd web && node x.js) && (cd api 2>/dev/null && node inspect y.js)\",\"c\":\"cd web && node build\"}}",
        ),
        (".github/workflows/ci.yml", workflow),
        ("common/first.js", EMPTY),
        ("my tools/t.js", EMPTY),
        ("scripts/run.js", EMPTY),
        ("web/deep/start.js", EMPTY),
        ("web/up.js", EMPTY),
        ("web/x.js", EMPTY),
        ("web/build.js", EMPTY),
        ("api/y.js", EMPTY),
        ("build.js", EMPTY),
        ("web/idle.js", EMPTY),
        ("my tools/idle.js", EMPTY),
    ];
    assert_eq!(
        unused(&files),
        [
            "files build.js",
            "files my tools/idle.js",
            "files web/idle.js"
        ]
    );
}

#[test]
fn a_comment_sign_inside_an_attribute_hides_no_script() {
    let page = "<p title=it's>a</p>\n<div data-x='<!-- '>b</div>\n<script type=\"module\" src=\"/boot.js\"></script>\n<!-- <script src=\"/old.js\"></script> -->\n";
    let files = [
        (
            "package.json",
            "{\"name\":\"h\",\"scripts\":{\"build\":\"vite build\"},\"devDependencies\":{\"vite\":\"6.0.0\"}}",
        ),
        ("index.html", page),
        ("boot.js", EMPTY),
        ("old.js", EMPTY),
    ];
    assert_eq!(unused(&files), ["files old.js"]);
}

#[test]
fn pages_of_vitepress_load_components_later() {
    let page = "# Page\n\n<script setup>\nimport { defineAsyncComponent } from 'vue'\nconst Lazy = defineAsyncComponent(() => import('./lazy.vue'))\nimport(/* @vite-ignore */ './first.js')\nconst b = () => import(/* later */ './second.js')\n</script>\n\n<Lazy />\n";
    let files = [
        (
            "package.json",
            "{\"name\":\"v\",\"scripts\":{\"docs\":\"vitepress dev\"},\"devDependencies\":{\"vitepress\":\"1.0.0\",\"vue\":\"3.0.0\"}}",
        ),
        (".vitepress/config.ts", "export default {};\n"),
        ("page.md", page),
        ("first.js", EMPTY),
        ("second.js", EMPTY),
        ("lazy.vue", "<template><p>a</p></template>\n"),
        ("idle.vue", "<template><p>a</p></template>\n"),
    ];
    assert_eq!(unused(&files), ["files idle.vue"]);
}

#[test]
fn settings_in_the_manifest_name_files() {
    let files = [
        (
            "package.json",
            "{\"name\":\"j\",\"devDependencies\":{\"jest\":\"29.0.0\"},\"jest\":{\"globalSetup\":\"<rootDir>/start.cjs\",\"setupFiles\":[\"./setup.js\"],\"testMatch\":[\"<rootDir>/checks/**/*.js\"],\"testPathIgnorePatterns\":[\"<rootDir>/old.js\"]}}",
        ),
        ("start.cjs", "module.exports = () => {};\n"),
        ("setup.js", EMPTY),
        ("checks/a/b.js", EMPTY),
        ("old.js", EMPTY),
    ];
    assert_eq!(unused(&files), ["files old.js"]);
    let files = [
        (
            "package.json",
            "{\"name\":\"m\",\"scripts\":{\"test\":\"mocha\"},\"devDependencies\":{\"mocha\":\"10.0.0\"},\"mocha\":{\"recursive\":true,\"require\":\"./hooks.js\"}}",
        ),
        ("hooks.js", EMPTY),
        ("test/deep/a.js", EMPTY),
        ("idle.js", EMPTY),
    ];
    assert_eq!(unused(&files), ["files idle.js"]);
}

#[test]
fn test_files_of_bun_and_tsx_are_used() {
    for (script, want) in [
        ("bun test", vec!["files src/idle.ts", "files test/plain.ts"]),
        (
            "tsx --test",
            vec!["files src/a.spec.ts", "files src/idle.ts"],
        ),
        (
            "mocha --recursive -r tsx",
            vec![
                "files src/a.spec.ts",
                "files src/a.test.ts",
                "files src/idle.ts",
            ],
        ),
    ] {
        let manifest = format!(
            "{{\"name\":\"b\",\"scripts\":{{\"check\":\"{script}\"}},\"devDependencies\":{{\"tsx\":\"4.0.0\",\"mocha\":\"10.0.0\"}}}}"
        );
        let files = [
            ("package.json", manifest.as_str()),
            ("src/a.test.ts", EMPTY),
            ("src/a.spec.ts", EMPTY),
            ("src/idle.ts", EMPTY),
            ("test/plain.ts", EMPTY),
        ];
        assert_eq!(unused(&files), want, "{script}");
    }
}

#[test]
fn bun_runs_the_tests_of_the_named_folders() {
    for (script, want) in [
        ("bun test ./one", vec!["files two/b.test.ts"]),
        ("bun test two/", vec!["files one/a.test.ts"]),
        ("bun test b.test", vec!["files one/a.test.ts"]),
        ("bun test --timeout 900 ./one", vec![]),
        ("bun test .", vec![]),
        ("bun test ./one/a.test.ts", vec!["files two/b.test.ts"]),
    ] {
        let manifest = format!("{{\"name\":\"b\",\"scripts\":{{\"check\":\"{script}\"}}}}");
        let files = [
            ("package.json", manifest.as_str()),
            ("one/a.test.ts", EMPTY),
            ("two/b.test.ts", EMPTY),
        ];
        assert_eq!(unused(&files), want, "{script}");
    }
}

#[test]
fn ignored_files_report_no_missing_packages() {
    let files = [
        (
            "package.json",
            "{\"name\":\"i\",\"main\":\"index.js\",\"scripts\":{\"go\":\"node tools/go.js\"}}",
        ),
        ("knip.json", "{\"ignore\":[\"tools/**\"]}"),
        ("index.js", "import 'seen-package';\n"),
        ("tools/go.js", "import 'hidden-package';\n"),
    ];
    assert_eq!(found(&files), ["unlisted seen-package"]);
}

#[test]
fn files_of_karma_node_flags_and_npx_are_used() {
    let files = [
        (
            "package.json",
            "{\"name\":\"k\",\"scripts\":{\"test\":\"karma start\",\"a\":\"npx tsx ./tools/a.ts\",\"b\":\"node --disable-warning ExperimentalWarning tools/b.js\",\"c\":\"node --test-reporter=./tools/c.mjs tools/d.js\",\"e\":\"npx webpack --progress --config build/pack.js\"},\"devDependencies\":{\"karma\":\"6.0.0\",\"tsx\":\"4.0.0\",\"webpack\":\"5.0.0\"}}",
        ),
        (
            "karma.conf.js",
            "module.exports = (config) => config.set({ files: ['spec/one.js', 'spec/test_*.js'], exclude: ['spec/idle_*.js'] });\n",
        ),
        (
            "build/pack.js",
            "module.exports = { entry: './app/main.js' };\n",
        ),
        ("app/main.js", EMPTY),
        ("spec/one.js", EMPTY),
        ("spec/test_a.js", EMPTY),
        ("spec/idle_a.js", EMPTY),
        ("tools/a.ts", EMPTY),
        ("tools/b.js", EMPTY),
        ("tools/c.mjs", EMPTY),
        ("tools/d.js", EMPTY),
        ("tools/idle.js", EMPTY),
    ];
    assert_eq!(
        unused(&files),
        ["files spec/idle_a.js", "files tools/idle.js"]
    );
}

#[test]
fn test_runners_follow_folders_and_exclusions() {
    let files = [
        (
            "package.json",
            "{\"name\":\"r\",\"workspaces\":[\"packages/*\"],\"scripts\":{\"a\":\"cd web && bun test ./one\",\"b\":\"cd web; ava 'spec/*.js' '!spec/skip*.js'\",\"c\":\"node --watch web/serve.js\",\"d\":\"npx -c 'node web/call.js'\"},\"devDependencies\":{\"mocha\":\"10.0.0\"},\"mocha\":{\"recursive\":true,\"spec\":[\"checks\"]}}",
        ),
        ("web/one/a.test.ts", EMPTY),
        ("web/two/a.test.ts", EMPTY),
        ("web/spec/a.js", EMPTY),
        ("web/spec/skip.js", EMPTY),
        ("web/serve.js", EMPTY),
        ("web/call.js", EMPTY),
        ("checks/deep/b.js", EMPTY),
    ];
    assert_eq!(
        unused(&files),
        ["files web/spec/skip.js", "files web/two/a.test.ts"]
    );
    for (script, want) in [
        ("bun test", vec![]),
        ("bun run test", vec!["files packages/p/src/a.test.ts"]),
    ] {
        let manifest = format!(
            "{{\"name\":\"r\",\"workspaces\":[\"packages/*\"],\"scripts\":{{\"check\":\"{script}\"}}}}"
        );
        let files = [
            ("package.json", manifest.as_str()),
            ("packages/p/package.json", "{\"name\":\"p\"}"),
            ("packages/p/src/a.test.ts", EMPTY),
        ];
        assert_eq!(unused(&files), want, "{script}");
    }
}

#[test]
fn an_exclusion_counts_only_for_its_own_command() {
    for (script, want) in [
        ("mocha 'checks/*.js' '!checks/b*.js'", vec![]),
        ("mocha checks '!checks/b.js'", vec![]),
        ("node --test 'checks/*.js' '!checks/b*.js'", vec![]),
        ("npx tsx --test 'checks/*.js' '!checks/b*.js'", vec![]),
        (
            "ava 'checks/*.js' '!checks/b*.js'",
            vec!["files p/a/checks/b.js"],
        ),
        (
            "ava 'checks/*.js' '!checks/b*.js' && ava 'checks/b*.js'",
            vec![],
        ),
        (
            "concurrently \\\"ava 'checks/*.js' '!checks/b*.js'\\\" \\\"npx ava 'checks/b*.js'\\\"",
            vec![],
        ),
        ("cd checks && ava '*.js' '!b*.js'; ava 'b*.js'", vec![]),
    ] {
        let manifest = format!("{{\"name\":\"a\",\"scripts\":{{\"go\":\"{script}\"}}}}");
        let files = [
            ("package.json", "{\"name\":\"r\",\"workspaces\":[\"p/*\"]}"),
            ("p/a/package.json", manifest.as_str()),
            ("p/a/checks/a.js", EMPTY),
            ("p/a/checks/b.js", EMPTY),
        ];
        assert_eq!(unused(&files), want, "{script}");
    }
    let files = [
        (
            "package.json",
            "{\"name\":\"m\",\"scripts\":{\"go\":\"mocha\"},\"devDependencies\":{\"mocha\":\"10.0.0\"}}",
        ),
        (
            ".mocharc.json",
            "{\"spec\":[\"checks/*.js\",\"!checks/b.js\"]}",
        ),
        ("checks/a.js", EMPTY),
        ("checks/b.js", EMPTY),
    ];
    assert_eq!(unused(&files), Vec::<String>::new());
}

#[test]
fn karma_and_ava_leave_out_what_they_exclude() {
    let manifest = "{\"name\":\"k\",\"scripts\":{\"test\":\"karma start && karma start web/karma.conf.js && ava\"},\"devDependencies\":{\"karma\":\"6.0.0\",\"ava\":\"6.0.0\"},\"ava\":{\"files\":[\"checks/**/*.js\",\"!checks/helpers\"]}}";
    for (path, config) in [
        (
            "karma.conf.js",
            "module.exports = function (c) {\r\n  c.set({ files: ['web/**/*.js'], exclude: ['web/off/*.js'] });\r\n};\r\n",
        ),
        (
            "web/karma.conf.js",
            "module.exports = (c) => { c.set({ basePath: '..', files: [{ pattern: 'web/**/*.js' }], exclude: ['web/off/b.js'] }); };\n",
        ),
        (
            "karma.conf.js",
            "module.exports = (c) => c.set({ basePath: 'web', files: ['**/*.js'], exclude: ['off/*.js'] });\n",
        ),
    ] {
        let files = [
            ("package.json", manifest),
            (path, config),
            ("web/a.js", EMPTY),
            ("web/off/b.js", EMPTY),
            ("idle.js", EMPTY),
            ("checks/a.js", EMPTY),
            ("checks/helpers/b.js", EMPTY),
        ];
        assert_eq!(
            unused(&files),
            [
                "files checks/helpers/b.js",
                "files idle.js",
                "files web/off/b.js"
            ],
            "{config}"
        );
    }
}

#[test]
fn every_way_to_start_a_script_keeps_it() {
    for script in [
        "{ cd tools && node a.js; }",
        "if [ -f x ]; then node tools/a.js; fi",
        "echo \\\"$(cd tools && node a.js)\\\"",
        "echo \\\"now `node tools/a.js`\\\"",
        "cross-env-shell \\\"cd tools && node a.js\\\"",
        "start-server-and-test \\\"node tools/a.js\\\" 3000 \\\"echo done\\\"",
        "yarn tsx tools/a.js",
        "pnpm tsx tools/a.js",
        "pnpm dlx tsx tools/a.js",
        "tsx watch --ignore ./src tools/a.js",
        "c8 --reporter lcov node tools/a.js",
        "c8 mocha tools",
        "nyc mocha tools/a.js",
        "nyc --require tsx mocha tools/a.js",
        "if [ -f x ]; then otherwise; fi; node tools/a.js",
        "node --test b.js tools/a.js",
        "node --test 'tools/a*.js'",
        "bun ./tools/a",
        "bun --preload ./b.js tools/a.js",
        "babel-node --presets env tools/a.js",
        "node tools/a.js 2>&1 | tee log",
        "! node tools/a.js",
        "cross-env NODE_OPTIONS='-r ./tools/a.js' node b.js",
        "cross-env-shell A=1 node tools/a.js",
        "c8 ./node_modules/.bin/mocha 'tools/*.js'",
        "node --test 'tools/{a,z}.js'",
        "(cd lib && node x.js 2>&1) && mocha 'tools/*.js'",
        "(cd lib && node x.js >/dev/null) && mocha 'tools/*.js'",
        "if [ -d lib ]; then cd lib; fi; mocha 'tools/*.js'",
        "echo \\\"$(printf ')'; node tools/a.js)\\\"",
        "echo \\\"$(node -e 'f(1))' && node tools/a.js)\\\"",
        "echo \\\"$((N + 1))\\\" $((N+2)) && node tools/a.js",
        "V=\\\"$(sed 's/(.*//' v.txt)\\\" && node tools/a.js",
        "V=\\\"`grep '(' x`\\\" && node tools/a.js",
        "V=\\\"$(case x in x) echo 1;; esac)\\\" && node tools/a.js",
        "esno watch tools/a.js",
        "nodemon inspect tools/a.js",
        "if [ -d lib ]; then cd lib; node x; else node tools/a; fi",
        "[ -d lib ] && { cd lib; exit; }; node tools/a",
        "NODE_OPTIONS=\\\"$NODE_OPTIONS --require ./tools/a.js\\\" node b.js",
        "yarn run tsx tools/a.js",
        "pnpm dlx tsx@4 tools/a.js",
        "git commit -m \\\"zx scripts\\\" && node tools/a.js",
        "if [ -d tools ]; then cd tools; fi; node a.js",
        "if [ -d tools ]\\nthen\\n  cd tools\\nfi\\nnode a",
        "if ! cd tools; then exit 1; fi; node a",
        "[ -d lib ] && cd lib; node tools/a",
        "A=\\\"$(cat <<E\\nWe don't.\\nE\\n)\\\"\\n(cd tools && node a.js)\\nB=\\\"$(cat <<E\\nIt's.\\nE\\n)\\\"",
        "X=$((node tools/a.js || true) | tail -1)",
        "OUT=\\\"$((cd tools && node a.js) 2>&1)\\\"",
        "node b.js > \\\"a b.log\\\" && node tools/a.js",
        "node b.js > logs/$(date +%F).txt && node tools/a.js",
        "yarn node --stack-size 2000 tools/a.js",
        "echo $(( $(node tools/a.js) / 1024 ))",
        "echo \\\"$(( $(node tools/a.js) / 1024 ))\\\"",
        "X=$((node tools/a.js) || (echo fail))",
        "cat > o.html <<E\\n<p>Don't</p>\\nE\\nnode tools/a.js",
        "cat < $(basename x; node tools/a.js)",
        "cat < \\\"$(node tools/a.js)\\\"",
        "node b.js > $(node tools/a.js)",
        "git commit -m \\\"$(cat <<'E'\\nUpdate files\\nE\\n)\\\"; node tools/a.js",
        "cross-env-shell MSG=\\\"hello world\\\" node tools/a.js \\\"x y\\\"",
        "cross-env NODE_OPTIONS=\\\"-r ./tools/a.js\\\" -- node b.js",
        "c8 tools/a.js",
        "cat <<E >> b.md\\n> Don't edit\\nE\\ncd tools\\nnode a",
        "cat <<E >> b.md\\n<b>Don't edit\\nE\\nnode tools/a",
        "case $1 in a) cd lib ;; esac; node tools/a",
        "cat <<'E' | sh\\nnode tools/a.js\\nE",
        "cd server && node b.js & cd tools && node a.js",
        "cd server && node b.js & cd tools && node a",
        "ls &> x.log & cd tools; node a",
        "X=\\\"$(\\n# don't\\necho 1)\\\"; Y=\\\"$(node tools/a.js)\\\"",
        "nyc -r tsx -r ts-node mocha tools/a.js",
        "read -r A <<< \\\"$(date)\\\"\\nsh <<E\\ncd tools\\nnode a.js\\nE",
        "echo x >> \\\"my log.txt\\\"\\nsh <<E\\nnode tools/a\\nE",
        "case $1 in a) { cd lib && ls; } ;; esac; X=`cd tools; node a.js`",
        "if cd lib; then ls; fi; (cd tools; node a)",
        "mocha --require tools/a b.js",
        "mocha --file=./tools/a b.js",
        "yarn cross-env A=1 node tools/a.js",
        "cd tools && mocha -r a ../b.js",
        "release-it --hook \\\"tsx tools/a.js\\\"",
        "node ./node_modules/.bin/tsx tools/a.js",
        "firebase emulators:exec \\\"node tools/a.js\\\"",
        "NODE_OPTIONS='--max-old-space-size=4096 -r ./tools/a.js' node b.js",
    ] {
        let manifest = format!(
            "{{\"name\":\"s\",\"main\":\"b.js\",\"scripts\":{{\"go\":\"{script}\"}},\"devDependencies\":{{\"tsx\":\"4.0.0\",\"c8\":\"10.0.0\",\"nyc\":\"17.0.0\",\"mocha\":\"10.0.0\"}}}}"
        );
        let files = [
            ("package.json", manifest.as_str()),
            ("b.js", EMPTY),
            ("tools/a.js", EMPTY),
            ("idle.js", EMPTY),
        ];
        let found = found(&files);
        assert!(found.contains(&"files idle.js".to_owned()), "{script}");
        assert!(!found.contains(&"files tools/a.js".to_owned()), "{script}");
        let started = script.split(' ').next().unwrap();
        let odd = found
            .iter()
            .filter_map(|line| line.strip_prefix("binaries "));
        assert_eq!(
            odd.filter(|name| *name != started).count(),
            0,
            "{script} {found:?}"
        );
    }
}

#[test]
fn mocha_settings_name_folders_and_ignored_files() {
    let settings = "{\"spec\":[\"checks/**/{a,b}.js\",\"more\"],\"recursive\":true,\"ignore\":[\"checks/off/**\",\"more/kept\"]}";
    let yaml = "recursive: true\nspec: [\"checks/**/{a,b}.js\", more]\nignore: [\"checks/off/**\", more/kept]\n";
    let script = format!("module.exports = {settings};\n");
    let noted = format!(
        "\u{feff}{}",
        settings.replace("{\"spec", "{ /* tests */\r\n// all\r\n\"spec")
    );
    let start = "{\"name\":\"m\",\"scripts\":{\"test\":\"mocha\"},\"devDependencies\":{\"mocha\":\"10.0.0\"}";
    let whole = format!("{start}}}");
    let within = format!("{start},\"mocha\":{settings}}}");
    for (manifest, extra, text) in [
        (&within, "README.md", ""),
        (&whole, ".mocharc.json", settings),
        (&whole, ".mocharc.jsonc", &noted),
        (&whole, ".mocharc.yml", yaml),
        (&whole, ".mocharc.js", &script),
    ] {
        let files = [
            ("package.json", manifest.as_str()),
            (extra, text),
            ("checks/sub/a.js", EMPTY),
            ("checks/off/b.js", EMPTY),
            ("more/sub/a.js", EMPTY),
            ("more/kept/b.js", EMPTY),
        ];
        let found = unused(&files);
        assert!(
            !found.iter().any(|line| line.contains("more/")),
            "{extra} {found:?}"
        );
        assert!(
            !found.contains(&"files checks/sub/a.js".to_owned()),
            "{extra} {found:?}"
        );
        if extra == "README.md" {
            assert_eq!(found, ["files checks/off/b.js"]);
        }
    }
}

#[test]
fn settings_that_load_nothing_keep_no_file() {
    let files = [
        (
            "package.json",
            "{\"name\":\"s\",\"scripts\":{\"a\":\"deno run -P tools/go.ts\",\"b\":\"vite build\"},\"devDependencies\":{\"vite\":\"6.0.0\",\"ava\":\"6.0.0\"},\"ava\":{\"files\":[\"checks/*.js\"],\"watchMode\":{\"ignoreChanges\":[\"src/quiet.js\"]}}}",
        ),
        (
            "vite.config.js",
            "import { routes } from './src/routes.js';\nexport default { define: routes };\n",
        ),
        (
            "src/routes.js",
            "export const routes = { input: './dead.js' };\n",
        ),
        ("src/dead.js", EMPTY),
        ("src/quiet.js", EMPTY),
        ("checks/a.js", EMPTY),
        ("tools/go.ts", EMPTY),
    ];
    assert_eq!(unused(&files), ["files src/dead.js", "files src/quiet.js"]);
}

#[test]
fn a_project_flag_names_no_script() {
    let files = [
        (
            "package.json",
            "{\"name\":\"p\",\"scripts\":{\"build\":\"ts-node -P ./tasks/tsconfig.json -r ./hook.js ./tasks/build.ts\"},\"devDependencies\":{\"ts-node\":\"10.0.0\"}}",
        ),
        ("hook.js", EMPTY),
        ("tasks/build.ts", EMPTY),
        ("tasks/idle.ts", EMPTY),
    ];
    assert_eq!(unused(&files), ["files tasks/idle.ts"]);
}

#[test]
fn entries_of_shared_configs_and_named_pages_are_used() {
    let shared = "const path = require('path');\nmodule.exports = { entry: { a: { import: path.join(__dirname, 'app', 'a.js') } }, module: { rules: [{ use: ['css-loader'] }] } };\n";
    let files = [
        (
            "package.json",
            "{\"name\":\"s\",\"scripts\":{\"build\":\"webpack --config webpack.prod.js\"},\"devDependencies\":{\"webpack\":\"5.0.0\",\"css-loader\":\"7.0.0\",\"idle-loader\":\"1.0.0\"}}",
        ),
        (
            "webpack.prod.js",
            "module.exports = require('./webpack.common.js');\n",
        ),
        ("webpack.common.js", shared),
        ("app/a.js", EMPTY),
        ("app/idle.js", EMPTY),
    ];
    assert_eq!(
        found(&files),
        ["devDependencies idle-loader", "files app/idle.js"]
    );
    let files = [
        (
            "package.json",
            "{\"name\":\"p\",\"scripts\":{\"dev\":\"parcel src/*.html --no-hmr\"},\"devDependencies\":{\"parcel\":\"2.0.0\"}}",
        ),
        (
            "src/first.html",
            "<script type=\"module\" src=\"./a.ts\"></script>\n",
        ),
        ("src/a.ts", EMPTY),
        ("src/idle.ts", EMPTY),
    ];
    assert_eq!(unused(&files), ["files src/idle.ts"]);
    let files = [
        (
            "package.json",
            "{\"name\":\"v\",\"scripts\":{\"build\":\"vite build --config config/vite.config.js\"},\"devDependencies\":{\"vite\":\"6.0.0\"}}",
        ),
        (
            "config/vite.config.js",
            "import { resolve } from 'node:path';\nexport default { build: { rollupOptions: { input: [resolve(__dirname, '../web/back.html')] } } };\n",
        ),
        (
            "web/back.html",
            "<script type=\"module\" src=\"./back.js\"></script>\n",
        ),
        ("web/back.js", EMPTY),
        ("web/idle.js", EMPTY),
    ];
    assert_eq!(unused(&files), ["files web/idle.js"]);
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
    let page = format!("{page}{}", "<a x=\">\" ".repeat(40_000));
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
    let moves = "cd a && node b.js; ".repeat(20_000);
    let words = (0..20_000)
        .map(|n| format!(" w{n}"))
        .collect::<Vec<_>>()
        .concat();
    let tests = "bun test; ".repeat(40_000);
    let manifest = format!(
        "{{\"name\":\"t\",\"scripts\":{{\"x\":\"{moves}\",\"y\":\"{tests}\",\"z\":\"bun test{words}\"}}}}"
    );
    ends_soon(&[("package.json", &manifest)]);
    let nested = "$((".repeat(20_000);
    let deep = format!(
        "{}{}",
        "cd some-long-folder-name;".repeat(13),
        "(".repeat(300_000)
    );
    let manifest = format!("{{\"name\":\"t\",\"scripts\":{{\"x\":\"{deep}\"}}}}");
    ends_soon(&[("package.json", &manifest)]);
    let folders = (0..200).map(|n| format!("(cd d{n});"));
    let folders = folders.collect::<Vec<_>>().concat();
    let starts = (0..3000).map(|n| format!("node f{n}.js;"));
    let starts = starts.collect::<Vec<_>>().concat();
    let manifest = format!(
        "{{\"name\":\"t\",\"scripts\":{{\"x\":\"{nested}\",\"y\":\"[ x ];{folders}{starts}\"}}}}"
    );
    ends_soon(&[("package.json", &manifest)]);
}

#[test]
fn a_folder_entered_after_a_branch_may_be_in_either_one() {
    let script = "if test -d x; then cd left; else cd right; fi; cd tools; node a";
    let manifest = format!("{{\"name\":\"t\",\"scripts\":{{\"x\":\"{script}\"}}}}");
    let files = [
        ("package.json", manifest.as_str()),
        ("left/tools/a.js", EMPTY),
        ("right/tools/a.js", EMPTY),
        ("other/tools/a.js", EMPTY),
    ];
    assert_eq!(unused(&files), ["files other/tools/a.js"]);
}

#[test]
fn a_file_that_mocha_does_not_ignore_stays() {
    let manifest = "{\"name\":\"m\",\"scripts\":{\"test\":\"mocha\"},\"mocha\":{\"spec\":[\"./checks\",\"./more/*.js\"],\"ignore\":[\"./checks/a.js\",\"./more/a.js\"]}}";
    let files = [
        ("package.json", manifest),
        ("checks/a.js", EMPTY),
        ("more/a.js", EMPTY),
        ("idle.js", EMPTY),
    ];
    assert_eq!(unused(&files), ["files idle.js"]);
}

#[test]
fn a_command_that_yarn_or_pnpm_runs_is_used() {
    let files = [
        (
            "package.json",
            "{\"name\":\"y\",\"scripts\":{\"a\":\"yarn prisma generate\",\"b\":\"pnpm rimraf dist\",\"c\":\"mocha -r ts-node/register b.js\",\"del-cli\":\"del-cli dist\"},\"devDependencies\":{\"prisma\":\"5.0.0\",\"rimraf\":\"5.0.0\",\"del-cli\":\"5.0.0\",\"left-pad\":\"1.0.0\",\"mocha\":\"10.0.0\",\"ts-node\":\"10.0.0\"}}",
        ),
        ("b.js", EMPTY),
    ];
    let found = found(&files);
    let unused = found.iter().filter(|line| line.starts_with("devDep"));
    assert_eq!(unused.collect::<Vec<_>>(), ["devDependencies left-pad"]);
}

#[test]
fn many_folders_do_not_hide_the_current_one() {
    let lanes = (0..40).map(|n| format!("(cd packages/component-library-{n} && ls); "));
    let steps = (0..40).map(|n| format!("cd part-{n}; cd ..; "));
    for middle in [lanes.collect::<Vec<_>>(), steps.collect::<Vec<_>>()] {
        let script = format!("cd tools; {}if [ -f x ]; then node a; fi", middle.concat());
        let manifest = format!("{{\"name\":\"t\",\"scripts\":{{\"x\":\"{script}\"}}}}");
        let found = unused(&[("package.json", &manifest), ("tools/a.js", EMPTY)]);
        assert!(!found.contains(&"files tools/a.js".to_owned()), "{found:?}");
    }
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
