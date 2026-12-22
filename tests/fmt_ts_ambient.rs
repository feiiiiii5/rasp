#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const TOLERATED: &[(&str, &str, &str)] = &[
    (
        "1036",
        "statement.ts",
        "declare namespace N {\n  foo( )\n}\n",
    ),
    (
        "1038",
        "declare-in-ambient.ts",
        "declare namespace N { declare const x:number }\n",
    ),
    ("1039", "initializer.ts", "declare class A { x=1 }\n"),
    (
        "1040",
        "override.ts",
        "class B { x!: number }\nclass A extends B { override  declare x: number }\n",
    ),
    (
        "1063",
        "export-assignment.ts",
        "namespace N { export = x }\n",
    ),
    (
        "1147",
        "import-require.ts",
        "namespace N { import x = require(\"y\") }\n",
    ),
    (
        "1183",
        "implementation.ts",
        "declare class ColumnMetadata { constructor(_opts:{args:{options:{readonly:boolean}}}) {} }\n",
    ),
    (
        "1194",
        "export-star.ts",
        "namespace N { export * from \"x\" }\n",
    ),
    ("1221", "generator.ts", "declare class A { *m():any }\n"),
    (
        "1222",
        "overload-generator.ts",
        "class A { *m(): any; *m() {} }\n",
    ),
    (
        "1316",
        "export-as-namespace.ts",
        "namespace N { export as namespace X }\n",
    ),
    (
        "1319",
        "export-default.ts",
        "namespace N { export default 1 }\n",
    ),
    (
        "1243",
        "declare-override.ts",
        "class B { x!: number }\nclass A extends B { declare  override x: number }\n",
    ),
    (
        "1243",
        "static-abstract.ts",
        "abstract class A { static  abstract m(): void }\n",
    ),
    (
        "1243",
        "abstract-static.ts",
        "abstract class A { abstract static m():void }\n",
    ),
    (
        "1243",
        "private-abstract.ts",
        "abstract class A { private abstract m(): void }\n",
    ),
    (
        "1243",
        "abstract-private.ts",
        "abstract class A { abstract private m():void }\n",
    ),
    (
        "1243",
        "async-abstract.ts",
        "abstract class A { async abstract m(): Promise<void> }\n",
    ),
    (
        "1243",
        "abstract-async.ts",
        "abstract class A { abstract async m():Promise<void> }\n",
    ),
    ("1545", "using.ts", "declare namespace N { using x = y }\n"),
    ("1546", "await-using.d.ts", "await using x = y\n"),
    (
        "1015",
        "optional-default.ts",
        "function  a(b?:string='x') {}\n",
    ),
    (
        "1016",
        "required-after-optional.ts",
        "function  a(b?:string, c:number) { return c }\n",
    ),
    (
        "1016",
        "required-after-optional-method.ts",
        "class A { constructor(b?:string, private c:number) {} m(b?:string, c:number):void {} }\n",
    ),
    (
        "1016",
        "required-after-optional-type.ts",
        "type A = (b?:string, c:number)=>void\n",
    ),
    (
        "1029",
        "modifier-order.ts",
        "class A { static public a=1; constructor(readonly private b:C) {} async static m() {} }\n",
    ),
    (
        "1047",
        "optional-rest.ts",
        "function a(...b?:string[]) {}\n",
    ),
    (
        "1049",
        "setter-parameters.ts",
        "class A { set a() {} set b(c,d) {} }\n",
    ),
    (
        "1051",
        "optional-setter-parameter.ts",
        "class A { set a(b?:string) {} }\n",
    ),
    (
        "1092",
        "constructor-type-parameter.ts",
        "class A { constructor<T>(a:T) {} }\n",
    ),
    (
        "1093",
        "constructor-return-type.ts",
        "class A { constructor(a:B):A {} }\n",
    ),
    (
        "1094",
        "accessor-type-parameter.ts",
        "class A { get a<T>() { return 1 } }\n",
    ),
    (
        "1095",
        "setter-return-type.ts",
        "class A { set a(b):void {} }\n",
    ),
    ("1248", "const-member.ts", "class A { static const a=1 }\n"),
    (
        "1257",
        "required-after-optional-element.ts",
        "type A = [a?:string, b:number]\n",
    ),
    (
        "1354",
        "readonly-type.ts",
        "type A = readonly  Array<string>\n",
    ),
    (
        "2206",
        "type-in-type-import.ts",
        "import type {type a, b as c} from 'd'\n",
    ),
    (
        "2207",
        "type-in-type-export.ts",
        "export type {type a, b as c} from 'd'\n",
    ),
    (
        "18010",
        "private-name-modifier.ts",
        "class A { private readonly #a=1 }\n",
    ),
    (
        "18019",
        "abstract-private-name.ts",
        "abstract class A { abstract #a():void }\n",
    ),
];

const REFUSED: &[(&str, &str)] = &[
    ("declare-function.ts", "declare function f(): void {}\n"),
    ("declare-let.ts", "declare let x = 1\n"),
    ("declare-typed-const.ts", "declare const x: number = 1\n"),
    ("declare-generator.ts", "declare function* g(): any\n"),
    ("generator-signature.d.ts", "export function* g(): any\n"),
    ("syntax-error.ts", "let = ;\n"),
    ("async-accessor.ts", "class A { async accessor x = 1 }\n"),
    (
        "context-and-syntax-error.ts",
        "declare class A { m() {} }\nlet = ;\n",
    ),
];

const INCOMPLETE: &[(&str, &str)] = &[
    ("optional-accessor.ts", "class A { accessor a?: string }\n"),
    (
        "index-parameters.ts",
        "interface A { [a: string, b: string]: string }\n",
    ),
    (
        "optional-index-parameter.ts",
        "interface A { [a?: string]: string }\n",
    ),
    ("shorthand-default.ts", "const a = { b = 1 };\n"),
];

fn prettier() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_PRETTIER") {
        return PathBuf::from(path);
    }
    let names: &[&str] = if cfg!(windows) {
        &["prettier.cmd", "prettier.exe"]
    } else {
        &["prettier"]
    };
    std::env::var_os("PATH")
        .map_or_default(|paths| {
            std::env::split_paths(&paths)
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("prettier must be installed to run the parity tests"))
}

fn diagnostic_codes(name: &str, text: &str) -> Vec<String> {
    let allocator = oxc_allocator::Allocator::default();
    let source_type =
        oxc_span::SourceType::from_path(name).unwrap_or_else(|error| panic!("{name}: {error:?}"));
    let parsed = oxc_parser::Parser::new(&allocator, text, source_type).parse();
    parsed
        .diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic.code.number.as_deref().map(str::to_owned))
        .collect()
}

fn format_stdin(program: &Path, prefix: &[&str], name: &str, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", name])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{}: {error}", program.display()));
    child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("no stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|error| panic!("{error}"));
    child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn typescript_that_only_breaks_checks_on_its_meaning_formats_like_prettier() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for (code, name, text) in TOLERATED {
        let codes = diagnostic_codes(name, text);
        assert!(
            codes.iter().any(|found| found == code),
            "{name} should hit TS{code}, oxc reported {codes:?}"
        );
        let expected = format_stdin(&prettier, &[], name, text);
        assert_eq!(
            expected.status.code(),
            Some(0),
            "prettier refused {name}: {}",
            String::from_utf8_lossy(&expected.stderr)
        );
        let actual = format_stdin(&rasp, &["fmt"], name, text);
        assert_eq!(
            actual.status.code(),
            Some(0),
            "rasp refused {name}: {}",
            String::from_utf8_lossy(&actual.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout),
            String::from_utf8_lossy(&expected.stdout),
            "{name}"
        );
    }
}

#[test]
fn typescript_whose_tree_misses_a_part_of_the_source_stays_refused() {
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for (name, text) in INCOMPLETE {
        let output = format_stdin(&rasp, &["fmt"], name, text);
        assert_eq!(
            output.status.code(),
            Some(2),
            "rasp on {name}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(output.stdout.is_empty(), "{name}");
    }
}

#[test]
fn typescript_that_prettier_refuses_is_still_refused() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for (name, text) in REFUSED {
        let expected = format_stdin(&prettier, &[], name, text);
        assert_eq!(expected.status.code(), Some(2), "prettier on {name}");
        let actual = format_stdin(&rasp, &["fmt"], name, text);
        assert_eq!(
            actual.status.code(),
            Some(2),
            "rasp on {name}: {}",
            String::from_utf8_lossy(&actual.stdout)
        );
        assert!(
            actual.stdout.is_empty(),
            "rasp printed output for {name}: {}",
            String::from_utf8_lossy(&actual.stdout)
        );
    }
}
