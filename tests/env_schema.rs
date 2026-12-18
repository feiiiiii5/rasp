use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn rasp(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .output()
        .unwrap()
}

fn write(dir: &Path, path: &str, content: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "rasp.toml", "root = true\n");
    dir
}

fn report(out: &Output) -> Value {
    serde_json::from_str(&text(&out.stdout))
        .unwrap_or_else(|e| panic!("{e}: {}{}", text(&out.stdout), text(&out.stderr)))
}

fn messages(report: &Value) -> Vec<String> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            format!(
                "{} {}:{} {}",
                d["rule"].as_str().unwrap(),
                d["path"].as_str().unwrap(),
                d["line"],
                d["message"].as_str().unwrap()
            )
        })
        .collect()
}

fn has(list: &[String], needle: &str) -> bool {
    list.iter().any(|m| m.contains(needle))
}

const SECRET: &str = "sk_test_mockvalue7f3a91c2";

#[test]
fn env_check_types_required_example_sync_and_never_prints_values() {
    let dir = project();
    let root = dir.path();
    write(
        root,
        "rasp.toml",
        r#"root = true

[env.vars.PORT]
type = "int"
min = 1
max = 65535
required = true

[env.vars.MODE]
type = "enum"
values = ["development", "production"]
default = "development"

[env.vars.API_KEY]
type = "regex"
pattern = "sk_(live|test)_[a-z0-9]+"
required = true
secret = true
"#,
    );
    write(
        root,
        ".env.schema",
        "# @type=url @required @secret\nDATABASE_URL=\n\n# @type=bool\nDEBUG=false\n\n# @type=email\nADMIN=\n",
    );
    write(
        root,
        ".env",
        &format!(
            "PORT=99999\nMODE=staging\nAPI_KEY={SECRET}\nDATABASE_URL=not a url\nDEBUG=maybe\nADMIN=ops@example.com\nSTRAY=1\n"
        ),
    );
    write(root, ".env.production", "PORT=8080\nAPI_KEY=nope\n");
    write(
        root,
        ".env.example",
        &format!(
            "PORT=3000\nMODE=development\nAPI_KEY={SECRET}\nDATABASE_URL=\nDEBUG=\nLEGACY=1\n"
        ),
    );
    let out = rasp(root, &["env", "check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(1), "errors fail");
    let all = text(&out.stdout) + &text(&out.stderr);
    assert!(!all.contains(SECRET), "secret values never printed: {all}");
    assert!(
        !all.contains("not a url") && !all.contains("staging") && !all.contains("maybe"),
        "values never printed: {all}"
    );
    let found = messages(&report(&out));
    for expected in [
        "env-type .env:1 PORT must be at most 65535",
        "env-type .env:2 MODE must be one of development, production",
        "env-type .env:4 DATABASE_URL must be an absolute URL",
        "env-type .env:5 DEBUG must be a boolean",
        "env-unknown .env:7 STRAY is not declared",
        "env-type .env.production:2 API_KEY must match",
        "env-example-missing .env:7 STRAY is set here but missing from .env.example",
        "env-example-missing .env.example:1 ADMIN is declared in the env schema",
        "env-example-extra .env.example:6 LEGACY is listed here but not set in .env",
        "env-example-secret .env.example:3 API_KEY is secret",
        "env-unknown .env.example:6 LEGACY is not declared",
    ] {
        assert!(has(&found, expected), "missing `{expected}` in {found:#?}");
    }
    assert!(
        !has(&found, ".env.production:1 PORT"),
        "valid override: {found:#?}"
    );
    assert!(
        !has(&found, "env-missing .env.production"),
        "base .env supplies the rest: {found:#?}"
    );

    write(root, ".env", "MODE=production\n");
    let out = rasp(root, &["env", "check", "--format", "json", ".env"]);
    let found = messages(&report(&out));
    for key in ["PORT", "API_KEY", "DATABASE_URL"] {
        assert!(
            has(&found, &format!("env-missing .env:1 {key} is required")),
            "{key}: {found:#?}"
        );
    }
    assert!(
        !has(&found, "env-missing .env:1 MODE"),
        "default makes it optional"
    );
    let pretty = text(&rasp(root, &["env", "check"]).stdout);
    assert!(pretty.contains("PORT is required but not set"), "{pretty}");
}

#[test]
fn env_check_process_and_clean_pass() {
    let dir = project();
    let root = dir.path();
    write(
        root,
        "rasp.toml",
        "root = true\n[env.vars.RASP_TEST_PORT]\ntype = \"int\"\nrequired = true\n",
    );
    write(root, ".env", "RASP_TEST_PORT=80\n");
    write(root, ".env.example", "RASP_TEST_PORT=\n");
    let out = rasp(root, &["env", "check"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stdout));
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["env", "check", "--process", "--format", "json"])
        .current_dir(root)
        .env("RASP_TEST_PORT", "eighty")
        .output()
        .unwrap();
    let found = messages(&report(&out));
    assert!(
        has(
            &found,
            "env-type (process environment):1 RASP_TEST_PORT must be an integer"
        ),
        "{found:#?}"
    );
    let bad = project();
    write(
        bad.path(),
        "rasp.toml",
        "root = true\n[env.vars.X]\ntype = \"enum\"\n",
    );
    let out = rasp(bad.path(), &["env", "check"]);
    assert_eq!(out.status.code(), Some(2), "bad schema definition");
    assert!(
        text(&out.stderr).contains("needs `values`"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn env_check_one_file_is_layered_on_an_unchecked_env() {
    let dir = project();
    let root = dir.path();
    write(
        root,
        "rasp.toml",
        "root = true\n[env.vars.DATABASE_URL]\ntype = \"url\"\nrequired = true\n[env.vars.PORT]\ntype = \"int\"\n",
    );
    write(
        root,
        ".env",
        "DATABASE_URL=postgres://db.example.test/app\nPORT=abc\n",
    );
    write(root, ".env.production", "PORT=8080\n");
    write(root, "deploy/app.env", "PORT=8080\n");

    let out = rasp(
        root,
        &["env", "check", ".env.production", "--format", "json"],
    );
    let found = messages(&report(&out));
    assert!(found.is_empty(), "{found:#?}");
    assert_eq!(out.status.code(), Some(0), "{found:#?}");

    let out = rasp(root, &["env", "check", "--format", "json"]);
    let found = messages(&report(&out));
    assert!(
        has(&found, "env-type .env:2 PORT must be an integer"),
        "{found:#?}"
    );
    assert!(!has(&found, ".env.production"), "{found:#?}");

    let out = rasp(
        root,
        &["env", "check", "deploy/app.env", "--format", "json"],
    );
    let found = messages(&report(&out));
    assert!(
        has(
            &found,
            "env-missing deploy/app.env:1 DATABASE_URL is required"
        ),
        "{found:#?}"
    );

    write(root, ".env", "PORT=80\n");
    let out = rasp(
        root,
        &["env", "check", ".env.production", "--format", "json"],
    );
    let found = messages(&report(&out));
    assert!(
        has(
            &found,
            "env-missing .env.production:1 DATABASE_URL is required"
        ),
        "{found:#?}"
    );
    assert_eq!(out.status.code(), Some(1), "{found:#?}");
}

const SERVICE_SCHEMA: &str = r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object",
  "required": ["name", "port"],
  "properties": {
    "name": { "type": "string", "minLength": 1 },
    "port": { "type": "integer", "maximum": 65535 },
    "pair": { "type": "array", "prefixItems": [{ "type": "string" }, { "type": "integer" }], "items": false },
    "contact": { "$ref": "defs.json#/$defs/email" }
  }
}"#;

#[test]
fn schema_validate_mappings_discovery_and_formats() {
    let dir = project();
    let root = dir.path();
    write(root, "schemas/service.json", SERVICE_SCHEMA);
    write(
        root,
        "schemas/defs.json",
        r#"{"$defs":{"email":{"type":"string","format":"email"}}}"#,
    );
    write(
        root,
        "rasp.toml",
        "root = true\n[[schema.mappings]]\nfiles = [\"services/*.json\", \"services/*.toml\"]\nschema = \"schemas/service.json\"\n",
    );
    write(
        root,
        "services/good.json",
        r#"{"name":"api","port":80,"pair":["a",1],"contact":"ops@example.com"}"#,
    );
    write(
        root,
        "services/bad.json",
        "{\n  \"name\": \"\",\n  \"port\": 70000,\n  \"pair\": [\"a\", 1, 2],\n  \"contact\": \"nope\"\n}\n",
    );
    write(root, "services/bad.toml", "name = 'api'\nport = 'eighty'\n");
    write(
        root,
        "deploy.yaml",
        "# yaml-language-server: $schema=schemas/service.json\nname: web\nport: \"80\"\n",
    );
    write(
        root,
        "invalid.yaml",
        "# yaml-language-server: $schema=schemas/service.json\nname: web\nport: -\n",
    );
    write(
        root,
        "multi.yaml",
        "# yaml-language-server: $schema=schemas/service.json\n---\nname: a\nport: 1\n---\nname: b\nport: x\n",
    );
    write(
        root,
        "app.toml",
        "#:schema schemas/service.json\nname = \"x\"\n",
    );
    write(
        root,
        "inline.json",
        "{\n  \"$schema\": \"./schemas/service.json\",\n  \"name\": \"x\",\n  \"port\": 1.5\n}\n",
    );
    write(
        root,
        "broken.json",
        "{\"$schema\": \"./schemas/service.json\",",
    );
    write(root, "plain.json", "{\"anything\": true}\n");
    let out = rasp(
        root,
        &["schema", "validate", "--format", "json", "--show-values"],
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    let found = messages(&report(&out));
    for expected in [
        "schema services/bad.json:2 /name:",
        "schema services/bad.json:3 /port: 70000 is greater than the maximum of 65535 (schemas/service.json)",
        "schema services/bad.json:4 /pair/2:",
        "schema services/bad.json:5 /contact:",
        "schema services/bad.toml:2 /port: \"eighty\" is not of type \"integer\"",
        "schema deploy.yaml:3 /port:",
        "schema multi.yaml:7 /port:",
        "schema app.toml:1 /: \"port\" is a required property",
        "schema inline.json:4 /port: 1.5 is not of type \"integer\"",
        "schema-parse broken.json:1",
        "schema-parse invalid.yaml:3 cannot parse the file",
    ] {
        assert!(has(&found, expected), "missing `{expected}` in {found:#?}");
    }
    assert!(
        !has(&found, "good.json") && !has(&found, "plain.json"),
        "{found:#?}"
    );
    assert!(
        !has(&found, "multi.yaml:5"),
        "first document is valid: {found:#?}"
    );
    let out = rasp(root, &["schema", "validate", "services/good.json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stdout));
    let out = rasp(
        root,
        &["schema", "validate", "plain.json", "--format", "json"],
    );
    assert!(
        has(&messages(&report(&out)), "schema-missing plain.json"),
        "explicit files without a schema warn"
    );
    let out = rasp(
        root,
        &[
            "schema",
            "validate",
            "plain.json",
            "--schema",
            "schemas/service.json",
            "--format",
            "json",
        ],
    );
    assert!(
        has(&messages(&report(&out)), "\"name\" is a required property"),
        "forced schema"
    );
    let out = rasp(root, &["schema", "validate", "--format", "sarif"]);
    let sarif: Value = serde_json::from_str(&text(&out.stdout)).unwrap();
    assert!(
        !sarif["runs"][0]["results"].as_array().unwrap().is_empty(),
        "sarif"
    );
}

#[test]
fn schema_rules_in_rasp_toml_and_catalog() {
    let dir = project();
    let root = dir.path();
    write(
        root,
        "rasp.toml",
        r#"root = true

[schema]
catalog = "catalog.json"

[[schema.rules]]
name = "app config"
files = "config/*.yaml"
strict = true

[schema.rules.shape]
name = "string"
replicas = { type = "int", min = 1, max = 10 }
mode = { type = "enum", values = ["blue", "green"] }
owners = { type = "array", items = "email", min = 1 }
tags = "string[]?"
db = { type = "object", strict = true, shape = { url = "url", pool = "int?" } }
"#,
    );
    write(
        root,
        "catalog.json",
        r#"{"schemas":[{"name":"Widget","fileMatch":["widget.json","**/*.widget.json"],"url":"widget.schema.json"}]}"#,
    );
    write(
        root,
        "widget.schema.json",
        r#"{"type":"object","required":["size"]}"#,
    );
    write(
        root,
        "config/good.yaml",
        "name: web\nreplicas: 2\nmode: blue\nowners: [ops@example.com]\ndb:\n  url: https://db.example.com\n",
    );
    write(
        root,
        "config/bad.yaml",
        "name: web\nreplicas: 0\nmode: red\nowners: []\nextra: 1\ndb:\n  url: https://db.example.com\n  timeout: 3\n",
    );
    write(root, "nested/widget.json", "{}\n");
    write(root, "a.widget.json", "{\"size\": 1}\n");
    let out = rasp(root, &["schema", "validate", "--format", "json"]);
    let found = messages(&report(&out));
    for expected in [
        "schema config/bad.yaml:2 /replicas: *** is less than the minimum of 1 (app config)",
        "schema config/bad.yaml:3 /mode:",
        "schema config/bad.yaml:4 /owners: *** has less than 1 item",
        "schema config/bad.yaml:5 /: Additional properties are not allowed ('extra' was unexpected)",
        "schema config/bad.yaml:8 /db: Additional properties are not allowed ('timeout' was unexpected)",
        "schema nested/widget.json:1 /: \"size\" is a required property (Widget (SchemaStore))",
    ] {
        assert!(has(&found, expected), "missing `{expected}` in {found:#?}");
    }
    assert!(
        !has(&found, "good.yaml") && !has(&found, "a.widget.json"),
        "{found:#?}"
    );
    write(
        root,
        "rasp.toml",
        "root = true\n[[schema.rules]]\nfiles = \"x.json\"\nshape = { a = \"wat\" }\n",
    );
    let out = rasp(root, &["schema", "validate"]);
    assert_eq!(out.status.code(), Some(2), "bad rule");
    assert!(
        text(&out.stderr).contains("unknown type `wat`"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn schema_command_without_subcommand_prints_the_config_schema() {
    let dir = project();
    let out = rasp(dir.path(), &["schema"]);
    assert_eq!(out.status.code(), Some(0), "prints");
    assert!(serde_json::from_slice::<Value>(&out.stdout).is_ok(), "json");
}

#[test]
fn schema_validate_masks_values_and_never_prints_secrets() {
    let dir = project();
    let root = dir.path();
    write(
        root,
        "schemas/app.json",
        r##"{
  "type": "object",
  "properties": {
    "port": { "type": "integer" },
    "apiToken": { "type": "integer" },
    "db": { "type": "object", "properties": { "password": { "minLength": 99 } } },
    "pin": { "$ref": "#/$defs/pin" },
    "tags": { "type": "array", "items": { "type": "integer" } }
  },
  "$defs": { "pin": { "type": "integer", "secret": true } }
}"##,
    );
    write(
        root,
        "rasp.toml",
        "root = true\n[[schema.mappings]]\nfiles = [\"app.json\"]\nschema = \"schemas/app.json\"\n",
    );
    write(
        root,
        "app.json",
        r#"{"port":"plain-port","apiToken":"tok-value-1","db":{"password":"pw-value-2"},"pin":"pin-value-3","tags":["tag-value"]}"#,
    );
    let masked = rasp(root, &["schema", "validate", "--format", "json"]);
    let shown = rasp(
        root,
        &["schema", "validate", "--format", "json", "--show-values"],
    );
    let masked_text = text(&masked.stdout);
    let shown_text = text(&shown.stdout);
    for secret in ["tok-value-1", "pw-value-2", "pin-value-3"] {
        assert!(!masked_text.contains(secret), "{masked_text}");
        assert!(!shown_text.contains(secret), "{shown_text}");
    }
    for value in ["plain-port", "tag-value"] {
        assert!(!masked_text.contains(value), "{masked_text}");
        assert!(shown_text.contains(value), "{shown_text}");
    }
    let found = messages(&report(&masked));
    assert_eq!(found.len(), 5, "{found:#?}");
    assert!(found.iter().all(|m| m.contains("***")), "{found:#?}");
}
