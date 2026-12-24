#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

const PACKAGE: &str = "{\"name\":\"app\",\"main\":\"index.ts\"}";

fn found(files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    report(dir.path())
}

fn report(root: &Path) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--lang", "js", "--reporter", "json"])
        .current_dir(root)
        .env("NO_COLOR", "1")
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

#[test]
fn imports_in_comments_keep_every_name() {
    let index = "/** @import { fromJson, other } from './read' */\r\n/**\r\n * @import Def, {\r\n *\tBar,\r\n *   Baz as Q\r\n * } from \"./types\"\r\n */\r\nexport const one = 1;\r\n";
    let read = "export type fromJson = 1;\nexport type other = 1;\nexport type idle = 1;\n";
    let types = "type Def = 1;\nexport default Def;\nexport type Bar = 1;\nexport type Baz = 1;\nexport type Idle = 1;\n";
    let out = found(&[
        ("package.json", PACKAGE),
        ("index.ts", index),
        ("read.ts", read),
        ("types.ts", types),
    ]);
    assert_eq!(out, ["types Idle", "types idle"]);
}

#[test]
fn a_config_beside_the_project_is_an_entry() {
    let out = found(&[
        (
            "package.json",
            "{\"name\":\"root\",\"workspaces\":[\"packages/*\"]}",
        ),
        ("eslint.shared.js", "import './rules.js';\n"),
        ("rules.js", "export {};\n"),
        (
            "packages/a/package.json",
            "{\"name\":\"a\",\"main\":\"index.ts\",\"scripts\":{\"lint\":\"eslint -c ../../eslint.shared.js .\"},\"devDependencies\":{\"eslint\":\"9.0.0\"}}",
        ),
        ("packages/a/index.ts", "export const one = 1;\n"),
    ]);
    assert_eq!(out, Vec::<String>::new());
}

#[test]
fn a_namespace_used_only_in_a_template_counts_whole() {
    let out = found(&[
        ("package.json", "{\"name\":\"app\",\"main\":\"index.gts\"}"),
        (
            "index.gts",
            "import * as views from './views';\nexport const View = <template><views.One /></template>;\n",
        ),
        ("views.ts", "export const One = 1;\nexport const Two = 2;\n"),
    ]);
    assert_eq!(out, Vec::<String>::new());
}

#[test]
fn patterns_that_name_no_entry_hide_nothing() {
    let vite = "export default {\n  test: { include: ['spec/**/*.spec.ts'], exclude: ['old/**'], coverage: { include: ['src/**'] } },\n  optimizeDeps: { include: ['src/**'], entries: ['src/**'] },\n  plugins: [scan({ include: ['src/**/*.ts'] })],\n  projects: ['src/**'],\n};\n";
    let out = found(&[
        (
            "package.json",
            "{\"name\":\"app\",\"main\":\"index.ts\",\"devDependencies\":{\"vitest\":\"3.0.0\"},\"scripts\":{\"test\":\"vitest\"}}",
        ),
        ("vitest.config.ts", vite),
        ("index.ts", "export const one = 1;\n"),
        ("spec/a.spec.ts", "export {};\n"),
        ("src/idle.ts", "export {};\n"),
        ("old/idle.ts", "export {};\n"),
    ]);
    assert_eq!(out, ["files old/idle.ts", "files src/idle.ts"]);
}

#[test]
fn a_file_that_a_config_leaves_out_is_not_used() {
    let eslint =
        "export default [{ ignores: ['src/a.ts'] }, { files: ['src/b.ts'], rules: {} }];\n";
    let out = found(&[
        (
            "package.json",
            "{\"name\":\"app\",\"main\":\"index.ts\",\"devDependencies\":{\"eslint\":\"9.0.0\",\"oxlint\":\"1.0.0\"},\"scripts\":{\"lint\":\"eslint . && oxlint\"}}",
        ),
        ("eslint.config.js", eslint),
        (
            ".oxlintrc.json",
            "{\n  // src/c.ts\n  \"ignorePatterns\": [\"src/c.ts\"]\n}\n",
        ),
        (
            ".github/workflows/ci.yml",
            "on:\n  push:\n    paths:\n      - src/d.ts\njobs:\n  a:\n    steps:\n      - uses: x/filter@v1\n        with:\n          filters: src/b.ts\n      - run: wrap node tools/e.ts\n",
        ),
        ("index.ts", "export const one = 1;\n"),
        ("src/a.ts", "export {};\n"),
        ("src/b.ts", "export {};\n"),
        ("src/c.ts", "export {};\n"),
        ("src/d.ts", "export {};\n"),
        ("tools/e.ts", "export {};\n"),
    ]);
    assert_eq!(
        out,
        [
            "files src/a.ts",
            "files src/b.ts",
            "files src/c.ts",
            "files src/d.ts"
        ]
    );
}

#[test]
fn a_manifest_named_as_a_config_uses_none_of_its_packages() {
    let out = found(&[
        (
            "package.json",
            "{\"name\":\"app\",\"main\":\"index.ts\",\"scripts\":{\"pre\":\"lint-staged --config package.json\"},\"lint-staged\":{\"*.css\":\"stylelint\"},\"devDependencies\":{\"lint-staged\":\"16.0.0\",\"stylelint\":\"16.0.0\",\"idle-lib\":\"1.0.0\"}}",
        ),
        (
            "package-lock.json",
            "{\"packages\":{\"node_modules/lint-staged\":{\"bin\":{\"lint-staged\":\"a.js\"}},\"node_modules/stylelint\":{\"bin\":{\"stylelint\":\"a.js\"}},\"node_modules/idle-lib\":{}}}",
        ),
        ("index.ts", "export const one = 1;\n"),
    ]);
    assert_eq!(out, ["devDependencies idle-lib"]);
}

#[test]
fn aliases_are_read_from_joined_paths_and_shared_constants() {
    let base = "const rootDirPro = '<rootDir>/pro/app$1';\nmodule.exports = (options) => {\n  const moduleNameMapper = {\n    '^~(/.*)$': '<rootDir>/app$1',\n    '^helpers/(.*)$': '<rootDir>/spec/helpers/$1',\n    '^only$': '<rootDir>/app/only.js',\n    '\\\\.css$': '<rootDir>/style.js',\n  };\n  if (options) Object.assign(moduleNameMapper, { '^pro(/.*)$': rootDirPro });\n  return { moduleNameMapper };\n};\n";
    let webpack = "const path = require('path');\nconst alias = { lib: path.resolve(__dirname, 'src', 'lib') };\nObject.assign(alias, { extra: `${__dirname}/src/extra` });\nmodule.exports = { resolve: { alias } };\n";
    let index = "import '~/a';\nimport 'helpers/b';\nimport 'pro/c';\nimport 'only';\nimport 'lib/d';\nimport 'extra/e';\n";
    let out = found(&[
        (
            "package.json",
            "{\"name\":\"app\",\"main\":\"index.js\",\"scripts\":{\"build\":\"webpack\",\"test\":\"jest\"},\"devDependencies\":{\"jest\":\"30.0.0\",\"webpack\":\"5.0.0\"}}",
        ),
        ("index.js", index),
        (
            "jest.config.js",
            "module.exports = require('./jest.config.base')(true);\n",
        ),
        ("jest.config.base.js", base),
        ("webpack.config.js", webpack),
        ("app/a.js", "export {};\n"),
        ("app/only.js", "export {};\n"),
        ("spec/helpers/b.js", "export {};\n"),
        ("pro/app/c.js", "export {};\n"),
        ("src/lib/d.js", "export {};\n"),
        ("src/extra/e.js", "export {};\n"),
    ]);
    assert_eq!(out, Vec::<String>::new());
}

#[test]
fn a_context_of_the_same_folder_stays_in_it() {
    let out = found(&[
        (
            "package.json",
            "{\"name\":\"app\",\"main\":\"src/test.js\"}",
        ),
        (
            "src/test.js",
            "const context = require.context('./', true, /\\.spec\\.js$/);\nexport default context;\n",
        ),
        ("src/a.spec.js", "export {};\n"),
        ("src/deep/b.spec.js", "export {};\n"),
        ("idle.spec.js", "export {};\n"),
    ]);
    assert_eq!(out, ["files idle.spec.js"]);
}

#[test]
fn a_function_config_keeps_names_apart() {
    let knip = "const entry = ['a.ts'];\nconst ws = (extra) => ({ entry: [extra] });\nexport default { workspaces: { '.': ws('b.ts'), 'packages/x': { entry } } };\n";
    let out = found(&[
        (
            "package.json",
            "{\"name\":\"app\",\"workspaces\":[\"packages/*\"]}",
        ),
        ("knip.ts", knip),
        ("b.ts", "export {};\n"),
        ("packages/x/package.json", "{\"name\":\"x\"}"),
        ("packages/x/a.ts", "export {};\n"),
        ("packages/x/c.ts", "export {};\n"),
    ]);
    assert_eq!(out, ["files packages/x/c.ts"]);
}

#[test]
fn a_page_leaves_out_only_its_own_scripts() {
    let page = |glob: &str| format!("<script type=\"module\">import.meta.glob({glob})</script>\n");
    let out = found(&[
        (
            "package.json",
            "{\"name\":\"app\",\"main\":\"index.ts\",\"scripts\":{\"build\":\"vite build index.html other.html\"},\"devDependencies\":{\"vite\":\"7.0.0\"}}",
        ),
        ("index.ts", "export const one = 1;\n"),
        ("index.html", &page("['./t/*.ts', '!./t/x.ts']")),
        ("other.html", &page("'./t/x.ts'")),
        ("t/a.ts", "export {};\n"),
        ("t/x.ts", "export {};\n"),
    ]);
    assert_eq!(out, Vec::<String>::new());
}
