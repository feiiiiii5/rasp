use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::Value;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn rasp(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("CI", "1")
        .env_remove("GITHUB_ACTIONS")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn code(dir: &Path, args: &[&str], expected: i32) -> String {
    let out = rasp(dir, args);
    assert_eq!(
        out.status.code(),
        Some(expected),
        "rasp {args:?}: {}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    text(&out.stdout)
}

fn write(dir: &Path, path: &str, content: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    dir
}

fn diagnostics(dir: &Path, extra: &[&str], expected: i32) -> Vec<(String, String, usize, String)> {
    let mut args = vec!["i18n", "check", "--format", "json"];
    args.extend_from_slice(extra);
    let out = code(dir, &args, expected);
    let value: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["rule"]
                    .as_str()
                    .unwrap()
                    .trim_start_matches("i18n/")
                    .to_owned(),
                d["path"].as_str().unwrap().to_owned(),
                usize::try_from(d["line"].as_u64().unwrap()).unwrap(),
                d["message"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn has(found: &[(String, String, usize, String)], rule: &str, path: &str, needle: &str) -> bool {
    found
        .iter()
        .any(|(r, p, _, m)| r == rule && p == path && m.contains(needle))
}

fn next_intl(dir: &Path) {
    write(
        dir,
        "package.json",
        r#"{"dependencies":{"next-intl":"4.0.0"}}"#,
    );
    write(
        dir,
        "messages/en.json",
        r#"{
  "Home": {
    "title": "Welcome {name}",
    "items": "{count, plural, one {# item} other {# items}}",
    "gender": "{g, select, male {He} female {She} other {They}}",
    "rich": "Read the <link>docs</link>",
    "ok": "OK",
    "unused": "Never used"
  },
  "Nav": { "home": "Home" }
}
"#,
    );
    write(
        dir,
        "messages/fr.json",
        r#"{
  "Home": {
    "title": "Bienvenue {nom}",
    "items": "{count, plural, one {# article} other {# articles}}",
    "gender": "{g, select, male {Il} other {Iels}}",
    "rich": "Lire la <link>doc",
    "ok": "OK",
    "unused": "",
    "stale": "Old"
  },
  "Nav": { "home": "Accueil" }
}
"#,
    );
    write(
        dir,
        "messages/ru.json",
        r#"{
  "Home": {
    "title": "Добро пожаловать {name}",
    "items": "{count, plural, one {# товар} other {# товаров}}",
    "gender": "{g, select, male {Он} female {Она} other {Они}}",
    "rich": "Читать <link>доки</link>",
    "ok": "OK",
    "unused": "Никогда"
  },
  "Nav": { "home": "Home", "home": "Главная" }
}
"#,
    );
    write(
        dir,
        "src/app/page.tsx",
        "import { useTranslations } from 'next-intl';\nexport default function Page() {\n  const t = useTranslations('Home');\n  return <div>{t('title', { name: 'x' })}{t('items', { count: 1 })}{t('gender', { g: 'male' })}{t.rich('rich')}{t('ok')}{t('missing.key')}</div>;\n}\n",
    );
    write(
        dir,
        "src/components/Nav.tsx",
        "export function Nav() { const t = useTranslations('Nav'); return <a>{t('home')}</a>; }\n",
    );
}

#[test]
fn next_intl_layout_reports_every_kind_of_problem() {
    let dir = project();
    next_intl(dir.path());
    let found = diagnostics(dir.path(), &[], 1);
    let fr = "messages/fr.json";
    let ru = "messages/ru.json";
    assert!(
        has(&found, "placeholder-mismatch", fr, "missing `{name}`"),
        "{found:#?}"
    );
    assert!(
        has(&found, "placeholder-mismatch", fr, "unexpected `{nom}`"),
        "{found:#?}"
    );
    assert!(
        has(&found, "select-mismatch", fr, "missing `female`"),
        "{found:#?}"
    );
    assert!(
        has(&found, "markup-mismatch", fr, "missing `</link>`"),
        "{found:#?}"
    );
    assert!(
        has(&found, "plural-forms", fr, "`many` required by fr"),
        "{found:#?}"
    );
    assert!(has(&found, "empty-value", fr, "Home.unused"), "{found:#?}");
    assert!(has(&found, "extra-key", fr, "Home.stale"), "{found:#?}");
    assert!(
        has(&found, "plural-forms", ru, "`few`, `many` required by ru"),
        "{found:#?}"
    );
    assert!(has(&found, "duplicate-key", ru, "Nav.home"), "{found:#?}");
    assert!(
        !found
            .iter()
            .any(|(r, _, _, m)| r == "untranslated" && m.contains("Home.ok")),
        "OK is allowed: {found:#?}"
    );
    assert!(
        has(
            &found,
            "undefined-key",
            "src/app/page.tsx",
            "Home.missing.key"
        ),
        "{found:#?}"
    );
    assert!(
        has(&found, "unused-key", "messages/en.json", "Home.unused"),
        "{found:#?}"
    );
    assert!(
        !found
            .iter()
            .any(|(r, _, _, m)| r == "unused-key" && m.contains("Nav.home")),
        "{found:#?}"
    );
    let line = found
        .iter()
        .find(|(r, p, _, _)| r == "extra-key" && p == fr)
        .unwrap()
        .2;
    assert_eq!(line, 9, "extra key line");
}

#[test]
fn pretty_output_has_completion_and_config_tunes_rules() {
    let dir = project();
    next_intl(dir.path());
    let out = code(dir.path(), &["i18n", "check"], 1);
    assert!(
        out.contains("messages/{locale}.json (next-intl)  source en"),
        "{out}"
    );
    assert!(out.contains("fr"), "{out}");
    write(
        dir.path(),
        "rasp.toml",
        "[i18n]\nallow-untranslated = [\"Home\"]\nkey-style = \"camelCase\"\n[i18n.rules]\nplaceholder-mismatch = \"off\"\nunused-key = \"error\"\n[i18n.usage]\nignore-unused = [\"Home.unused\"]\n",
    );
    let found = diagnostics(dir.path(), &[], 1);
    assert!(
        !found.iter().any(|(r, _, _, _)| r == "placeholder-mismatch"),
        "{found:#?}"
    );
    assert!(
        has(&found, "key-naming", "messages/en.json", "`Home`"),
        "{found:#?}"
    );
    assert!(
        !found.iter().any(|(r, _, _, _)| r == "unused-key"),
        "{found:#?}"
    );
    let sarif = code(dir.path(), &["i18n", "check", "--format", "sarif"], 1);
    assert!(
        sarif.contains("A translation's HTML or rich-text tags differ"),
        "{sarif}"
    );
    let github = code(
        dir.path(),
        &["i18n", "check", "--format", "github", "--locale", "ru"],
        1,
    );
    assert!(github.contains("::error file=messages/ru.json"), "{github}");
    assert!(!github.contains("messages/fr.json"), "{github}");
}

#[test]
fn check_writes_junit_and_gitlab_reports() {
    let dir = project();
    let d = dir.path();
    next_intl(d);
    let junit = code(d, &["i18n", "check", "--format", "junit"], 1);
    assert!(junit.starts_with("<?xml"), "{junit}");
    assert!(junit.contains("<failure"), "{junit}");
    assert!(junit.contains("file=\"messages/ru.json\""), "{junit}");
    let gitlab: Value =
        serde_json::from_str(&code(d, &["i18n", "check", "--format", "gitlab"], 1)).unwrap();
    let issues = gitlab.as_array().unwrap();
    assert!(!issues.is_empty(), "{gitlab}");
    for issue in issues {
        assert!(issue["check_name"].is_string(), "{issue}");
        assert!(issue["fingerprint"].is_string(), "{issue}");
        assert!(issue["location"]["path"].is_string(), "{issue}");
        assert!(issue["location"]["lines"]["begin"].is_u64(), "{issue}");
    }
    assert!(
        issues
            .iter()
            .any(|issue| issue["location"]["path"] == "messages/ru.json"),
        "{gitlab}"
    );
}

#[test]
fn unknown_rules_and_locales_fail_and_counts_match() {
    let dir = project();
    let d = dir.path();
    next_intl(d);
    let out = code(d, &["i18n", "check"], 1);
    let summary = out.lines().find(|l| l.starts_with('✗')).unwrap();
    let in_files: usize = summary
        .rsplit(" in ")
        .next()
        .and_then(|tail| tail.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap();
    let checked: usize = out
        .lines()
        .find_map(|l| l.strip_prefix("Checked "))
        .and_then(|tail| tail.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap();
    assert!(in_files <= checked, "{out}");

    let out = rasp(d, &["i18n", "check", "--locale", "xx"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stdout));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("unknown locale xx; found "), "{stderr}");
    assert!(stderr.contains("fr"), "{stderr}");

    write(d, "rasp.toml", "[i18n.rules]\nundefined-keys = \"error\"\n");
    let out = rasp(d, &["i18n", "check"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stdout));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains(
            "unknown rule `undefined-keys` in [i18n.rules] (did you mean `undefined-key`?)"
        ),
        "{stderr}"
    );
}

#[test]
fn i18next_namespaces_plural_suffixes_and_missing_files() {
    let dir = project();
    let d = dir.path();
    write(
        d,
        "package.json",
        r#"{"dependencies":{"react-i18next":"15.0.0","i18next":"24.0.0"}}"#,
    );
    write(
        d,
        "public/locales/en/common.json",
        r#"{"cart":{"items_one":"{{count}} item","items_other":"{{count}} items"},"hi":"Hello {{name}}","nested":"$t(hi)"}"#,
    );
    write(d, "public/locales/en/admin.json", r#"{"title":"Admin"}"#);
    write(
        d,
        "public/locales/ru/common.json",
        r#"{"cart":{"items_one":"{{count}} товар","items_other":"{{count}} товаров"},"hi":"Привет {{ name }}","nested":"$t(hi)"}"#,
    );
    write(d, "public/locales/ru/admin.json", r#"{"title":"Админ"}"#);
    write(
        d,
        "public/locales/ja/common.json",
        r#"{"cart":{"items_one":"x","items_other":"{{count}} 個"},"hi":"こんにちは {{name}}","nested":"$t(hi)"}"#,
    );
    let found = diagnostics(d, &["--no-usage"], 1);
    assert!(
        has(
            &found,
            "missing-key",
            "public/locales/ru/common.json",
            "cart.items_few"
        ),
        "{found:#?}"
    );
    assert!(
        has(
            &found,
            "missing-key",
            "public/locales/ru/common.json",
            "cart.items_many"
        ),
        "{found:#?}"
    );
    assert!(
        has(
            &found,
            "plural-forms",
            "public/locales/ja/common.json",
            "`cart.items_one` is not a plural category of ja"
        ),
        "{found:#?}"
    );
    assert!(
        has(
            &found,
            "missing-file",
            "public/locales/ja/admin.json",
            "namespace `admin`"
        ),
        "{found:#?}"
    );
    assert!(
        !found.iter().any(|(r, _, _, _)| r == "placeholder-mismatch"),
        "{found:#?}"
    );
}

#[test]
fn gettext_po_with_template_and_lingui() {
    let dir = project();
    let d = dir.path();
    write(
        d,
        "package.json",
        r#"{"dependencies":{"@lingui/core":"5.0.0"}}"#,
    );
    write(
        d,
        "src/locales/en/messages.po",
        "msgid \"\"\nmsgstr \"\"\n\"Language: en\\n\"\n\nmsgid \"Hello {name}\"\nmsgstr \"Hello {name}\"\n\nmsgid \"Bye\"\nmsgstr \"Bye\"\n",
    );
    write(
        d,
        "src/locales/pl/messages.po",
        "msgid \"\"\nmsgstr \"\"\n\"Language: pl\\n\"\n\"Plural-Forms: nplurals=3; plural=(n==1 ? 0 : 1);\\n\"\n\n#, fuzzy\nmsgid \"Hello {name}\"\nmsgstr \"Cześć {imie}\"\n",
    );
    let found = diagnostics(d, &["--no-usage"], 1);
    assert!(
        has(
            &found,
            "placeholder-mismatch",
            "src/locales/pl/messages.po",
            "missing `{name}`"
        ),
        "{found:#?}"
    );
    assert!(
        has(
            &found,
            "fuzzy",
            "src/locales/pl/messages.po",
            "Hello {name}"
        ),
        "{found:#?}"
    );
    assert!(
        has(&found, "missing-key", "src/locales/pl/messages.po", "`Bye`"),
        "{found:#?}"
    );
    let gettext = project();
    let g = gettext.path();
    write(
        g,
        "po/app.pot",
        "msgid \"\"\nmsgstr \"\"\n\nmsgid \"%d file\"\nmsgid_plural \"%d files\"\nmsgstr[0] \"\"\nmsgstr[1] \"\"\n\nmsgid \"Open\"\nmsgstr \"\"\n",
    );
    write(
        g,
        "po/de.po",
        "msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\nmsgid \"%d file\"\nmsgid_plural \"%d files\"\nmsgstr[0] \"%d Datei\"\nmsgstr[1] \"%d Dateien\"\n\nmsgid \"Open\"\nmsgstr \"\"\n",
    );
    write(
        g,
        "po/ru.po",
        "msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=3;\\n\"\n\nmsgid \"%d file\"\nmsgid_plural \"%d files\"\nmsgstr[0] \"%d файл\"\nmsgstr[1] \"%d файла\"\n\nmsgid \"Open\"\nmsgstr \"Открыть\"\n",
    );
    let found = diagnostics(g, &["--no-usage"], 1);
    assert!(
        has(&found, "empty-value", "po/de.po", "`Open`"),
        "{found:#?}"
    );
    assert!(
        has(
            &found,
            "plural-forms",
            "po/ru.po",
            "has 2 plural forms, ru needs 3"
        ),
        "{found:#?}"
    );
    assert!(
        !found
            .iter()
            .any(|(r, p, _, _)| r == "plural-forms" && p == "po/de.po"),
        "{found:#?}"
    );
}

#[test]
fn flutter_arb_android_and_rails_layouts() {
    let dir = project();
    let d = dir.path();
    write(
        d,
        "pubspec.yaml",
        "dependencies:\n  flutter_localizations:\n    sdk: flutter\n",
    );
    write(
        d,
        "l10n.yaml",
        "arb-dir: lib/l10n\ntemplate-arb-file: app_en.arb\n",
    );
    write(
        d,
        "lib/l10n/app_en.arb",
        r#"{"@@locale":"en","hello":"Hello {name}","@hello":{"placeholders":{"name":{}}},"count":"{n, plural, =0{none} one{one} other{{n} many}}"}"#,
    );
    write(
        d,
        "lib/l10n/app_es.arb",
        r#"{"@@locale":"es","hello":"Hola","count":"{n, plural, =0{nada} one{uno} many{{n} muchos} other{{n} cosas}}"}"#,
    );
    write(
        d,
        "lib/main.dart",
        "Text(AppLocalizations.of(context)!.hello); Text(AppLocalizations.of(context)!.count(1)); l10n.nope;",
    );
    let found = diagnostics(d, &[], 1);
    assert!(
        has(
            &found,
            "placeholder-mismatch",
            "lib/l10n/app_es.arb",
            "missing `{name}`"
        ),
        "{found:#?}"
    );
    assert!(
        !found
            .iter()
            .any(|(r, p, _, _)| r == "plural-forms" && p.ends_with("app_es.arb")),
        "{found:#?}"
    );
    assert!(
        has(&found, "undefined-key", "lib/main.dart", "`nope`"),
        "{found:#?}"
    );

    let android = project();
    let a = android.path();
    write(
        a,
        "app/src/main/res/values/strings.xml",
        "<resources>\n    <string name=\"app_name\">Notes</string>\n    <string name=\"greet\">Hi %1$s, you have %2$d notes</string>\n    <plurals name=\"notes\"><item quantity=\"one\">%d note</item><item quantity=\"other\">%d notes</item></plurals>\n</resources>\n",
    );
    write(
        a,
        "app/src/main/res/values-pl/strings.xml",
        "<resources>\n    <string name=\"app_name\">Notatki</string>\n    <string name=\"greet\">Cześć %1$s, masz notatki</string>\n    <plurals name=\"notes\"><item quantity=\"one\">%d notatka</item><item quantity=\"other\">%d notatek</item></plurals>\n</resources>\n",
    );
    write(
        a,
        "app/src/main/res/values/colors.xml",
        "<resources><color name=\"x\">#fff</color></resources>",
    );
    let found = diagnostics(a, &["--no-usage"], 1);
    let pl = "app/src/main/res/values-pl/strings.xml";
    assert!(
        has(&found, "placeholder-mismatch", pl, "missing `%2$d`"),
        "{found:#?}"
    );
    assert!(
        has(&found, "plural-forms", pl, "`few`, `many` required by pl"),
        "{found:#?}"
    );
    assert!(
        !found.iter().any(|(_, p, _, _)| p.contains("colors")),
        "{found:#?}"
    );

    let rails = project();
    let r = rails.path();
    write(r, "Gemfile", "gem \"rails\"\n");
    write(
        r,
        "config/locales/en.yml",
        "en:\n  users:\n    index:\n      title: \"Users\"\n  hello: \"Hello %{name}\"\n",
    );
    write(
        r,
        "config/locales/de.yml",
        "de:\n  users:\n    index:\n      title: \"Benutzer\"\n  hello: \"Hallo\"\n",
    );
    write(
        r,
        "app/views/users/index.html.erb",
        "<h1><%= t('.title') %></h1><%= t('hello', name: 'x') %>",
    );
    let found = diagnostics(r, &[], 1);
    assert!(
        has(
            &found,
            "placeholder-mismatch",
            "config/locales/de.yml",
            "missing `{name}`"
        ),
        "{found:#?}"
    );
    assert!(
        !found
            .iter()
            .any(|(r, _, _, _)| r == "unused-key" || r == "undefined-key"),
        "{found:#?}"
    );
    let line = found
        .iter()
        .find(|(r, _, _, _)| r == "placeholder-mismatch")
        .unwrap()
        .2;
    assert_eq!(line, 5, "yaml line");
}

#[test]
fn apple_and_xliff_formats() {
    let dir = project();
    let d = dir.path();
    write(
        d,
        "App/en.lproj/Localizable.strings",
        "\"welcome\" = \"Welcome, %@!\";\n\"bye\" = \"Bye\";\n",
    );
    write(
        d,
        "App/fr.lproj/Localizable.strings",
        "/* greeting */\n\"welcome\" = \"Bienvenue !\";\n",
    );
    write(
        d,
        "App/Strings.xcstrings",
        r#"{"sourceLanguage":"en","strings":{"Hello %@":{"localizations":{"de":{"stringUnit":{"state":"translated","value":"Hallo"}}}},"Done":{"localizations":{"de":{"stringUnit":{"state":"needs_review","value":"Fertig"}}}},"skip":{"shouldTranslate":false}},"version":"1.0"}"#,
    );
    write(
        d,
        "locale/messages.xlf",
        "<xliff version=\"1.2\"><file source-language=\"en\"><body><trans-unit id=\"a\"><source>Save <b>now</b></source></trans-unit><trans-unit id=\"b\"><source>Cancel</source></trans-unit></body></file></xliff>",
    );
    write(
        d,
        "locale/messages.de.xlf",
        "<xliff version=\"1.2\"><file source-language=\"en\" target-language=\"de\"><body><trans-unit id=\"a\"><source>Save <b>now</b></source><target>Jetzt speichern</target></trans-unit><trans-unit id=\"b\"><source>Cancel</source><target state=\"new\">Abbrechen</target></trans-unit></body></file></xliff>",
    );
    let found = diagnostics(d, &["--no-usage"], 1);
    let fr = "App/fr.lproj/Localizable.strings";
    assert!(
        has(&found, "placeholder-mismatch", fr, "missing `%1$@`"),
        "{found:#?}"
    );
    assert!(has(&found, "missing-key", fr, "`bye`"), "{found:#?}");
    assert!(
        has(
            &found,
            "placeholder-mismatch",
            "App/Strings.xcstrings",
            "`Hello %@`"
        ),
        "{found:#?}"
    );
    assert!(
        has(&found, "fuzzy", "App/Strings.xcstrings", "`Done`"),
        "{found:#?}"
    );
    assert!(
        has(&found, "markup-mismatch", "locale/messages.de.xlf", "`<b>`"),
        "{found:#?}"
    );
    assert!(
        has(&found, "fuzzy", "locale/messages.de.xlf", "`b`"),
        "{found:#?}"
    );
}

#[test]
fn clean_project_passes_and_parse_errors_fail() {
    let dir = project();
    let d = dir.path();
    write(d, "locales/en.json", "{\"a\": \"Hello\"}");
    write(d, "locales/de.json", "{\"a\": \"Hallo\"}");
    let out = code(d, &["i18n", "check"], 0);
    assert!(out.contains("no problems"), "{out}");
    assert!(out.contains("100.0%"), "{out}");
    write(d, "locales/de.json", "{\"a\": \"Hallo\",}");
    let found = diagnostics(d, &[], 1);
    assert!(
        has(&found, "parse-error", "locales/de.json", ""),
        "{found:#?}"
    );
    let empty = project();
    let out = code(empty.path(), &["i18n", "check"], 0);
    assert!(out.contains("no locale files found"), "{out}");
}

#[test]
fn extract_rewrites_components_and_adds_keys() {
    let dir = project();
    let d = dir.path();
    write(
        d,
        "messages/en.json",
        "{\n  \"common\": {\n    \"save\": \"Save\"\n  }\n}\n",
    );
    write(
        d,
        "messages/de.json",
        "{\n  \"common\": {\n    \"save\": \"Speichern\"\n  }\n}\n",
    );
    write(
        d,
        "src/components/LoginForm.tsx",
        "export function LoginForm({ user }) {\n  return (\n    <form>\n      <h1>Welcome back, {user.name}!</h1>\n      <input placeholder=\"Email address\" />\n      <button>Save</button>\n      <code>npm i</code>\n    </form>\n  );\n}\n",
    );
    write(
        d,
        "src/components/Card.vue",
        "<template>\n  <div>\n    <p>Hello there</p>\n    <img alt=\"Company logo\" src=\"x.png\">\n  </div>\n</template>\n",
    );
    let out = code(d, &["i18n", "extract", "--check"], 1);
    assert!(
        out.contains("\"Welcome back, {name}!\"  -> loginForm.welcomeBack"),
        "{out}"
    );
    assert!(out.contains("-> common.save (existing key)"), "{out}");
    let report: Value = serde_json::from_str(&code(d, &["i18n", "extract", "--json"], 0)).unwrap();
    assert_eq!(report["findings"].as_array().unwrap().len(), 5, "{report}");
    drop(code(d, &["i18n", "extract", "--write"], 0));
    let tsx = read(d, "src/components/LoginForm.tsx");
    assert!(
        tsx.contains("<h1>{t(\"loginForm.welcomeBack\", { name: user.name })}</h1>"),
        "{tsx}"
    );
    assert!(
        tsx.contains("placeholder={t(\"loginForm.emailAddress\")}"),
        "{tsx}"
    );
    assert!(
        tsx.contains("<button>{t(\"common.save\")}</button>"),
        "{tsx}"
    );
    assert!(tsx.contains("<code>npm i</code>"), "{tsx}");
    let vue = read(d, "src/components/Card.vue");
    assert!(vue.contains("<p>{{ $t('card.helloThere') }}</p>"), "{vue}");
    assert!(vue.contains(":alt=\"$t('card.companyLogo')\""), "{vue}");
    let en: Value = serde_json::from_str(&read(d, "messages/en.json")).unwrap();
    assert_eq!(
        en["loginForm"]["welcomeBack"], "Welcome back, {name}!",
        "{en}"
    );
    assert_eq!(en["card"]["helloThere"], "Hello there", "{en}");
    let out = code(d, &["i18n", "extract", "--check"], 0);
    assert!(out.contains("no hardcoded strings"), "{out}");
    let found = diagnostics(d, &[], 1);
    assert!(
        has(
            &found,
            "missing-key",
            "messages/de.json",
            "loginForm.welcomeBack"
        ),
        "{found:#?}"
    );
}

#[test]
fn extract_writes_keys_relative_to_the_bound_namespace() {
    let dir = project();
    let d = dir.path();
    write(
        d,
        "messages/en.json",
        "{\n  \"common\": {\n    \"save\": \"Save\"\n  }\n}\n",
    );
    write(d, "messages/de.json", "{}\n");
    write(
        d,
        "src/components/Checkout.tsx",
        "export function CartButton() {\n  const t = useTranslations(\"cart\");\n  return <button title=\"Pay now\">Save</button>;\n}\n\nexport async function Summary() {\n  const t = await getTranslations({ namespace: \"checkout.summary\" });\n  return <p>Order total</p>;\n}\n\nexport function Footer() {\n  return <span>Save</span>;\n}\n\nexport function Plans({ id }) {\n  const t = useTranslations(`plans.${id}`);\n  return <h2>Choose a plan</h2>;\n}\n",
    );
    write(
        d,
        "src/components/Profile.jsx",
        "export function Profile() {\n  const { t } = useTranslation(\"profile\");\n  return <h1>Edit profile</h1>;\n}\n\nexport function CartTotal() {\n  const t = useTranslations(\"cart\");\n  return <button>Save</button>;\n}\n",
    );
    let out = code(d, &["i18n", "extract", "--write"], 0);
    assert!(
        out.contains("Checkout.tsx:17: t is bound to a namespace built at runtime"),
        "{out}"
    );
    let tsx = read(d, "src/components/Checkout.tsx");
    for expected in [
        "<button title={t(\"payNow\")}>{t(\"save\")}</button>",
        "<p>{t(\"orderTotal\")}</p>",
        "<span>{t(\"common.save\")}</span>",
        "<h2>Choose a plan</h2>",
    ] {
        assert!(tsx.contains(expected), "{expected}\n{tsx}");
    }
    let jsx = read(d, "src/components/Profile.jsx");
    assert!(jsx.contains("<h1>{t(\"editProfile\")}</h1>"), "{jsx}");
    assert!(jsx.contains("<button>{t(\"save\")}</button>"), "{jsx}");
    let en: Value = serde_json::from_str(&read(d, "messages/en.json")).unwrap();
    assert_eq!(en["cart"]["payNow"], "Pay now", "{en}");
    assert_eq!(en["cart"]["save"], "Save", "{en}");
    assert_eq!(
        en["checkout"]["summary"]["orderTotal"], "Order total",
        "{en}"
    );
    assert_eq!(en["profile"]["editProfile"], "Edit profile", "{en}");
    assert_eq!(en["common"]["save"], "Save", "{en}");
    let found = diagnostics(d, &["--locale", "en"], 0);
    assert!(
        found.iter().all(|(rule, ..)| rule != "undefined-key"),
        "{found:#?}"
    );
}

#[test]
fn split_all_locales_only_touches_the_same_namespace() {
    let dir = project();
    let d = dir.path();
    write(
        d,
        "locales/en/app.json",
        "{\"nav\":{\"home\":\"Home\"},\"footer\":{\"about\":\"About\"}}",
    );
    write(
        d,
        "locales/en/auth.json",
        "{\"login\":{\"title\":\"Log in\"}}",
    );
    write(
        d,
        "locales/fr/app.json",
        "{\"nav\":{\"home\":\"Accueil\"},\"footer\":{\"about\":\"A propos\"}}",
    );
    write(
        d,
        "locales/fr/auth.json",
        "{\"login\":{\"title\":\"Connexion\"}}",
    );
    let out = code(
        d,
        &["i18n", "split", "locales/en/app.json", "--all-locales"],
        0,
    );
    assert!(out.contains("locales/fr/app/nav.json"), "{out}");
    assert!(!out.contains("auth/"), "{out}");
    assert!(
        !d.join("locales/en/auth").exists() && !d.join("locales/fr/auth").exists(),
        "{out}"
    );
    let nav: Value = serde_json::from_str(&read(d, "locales/fr/app/nav.json")).unwrap();
    assert_eq!(nav, serde_json::json!({ "home": "Accueil" }), "{nav}");
}

#[test]
fn split_by_prefix_and_route_then_merge_back() {
    let dir = project();
    let d = dir.path();
    let original = "{\n  \"home\": {\n    \"title\": \"Home\",\n    \"hero\": { \"cta\": \"Start\" }\n  },\n  \"auth\": { \"login\": \"Log in\" },\n  \"ok\": \"OK\"\n}\n";
    write(d, "messages/en.json", original);
    write(
        d,
        "messages/de.json",
        "{\"home\":{\"title\":\"Start\",\"hero\":{\"cta\":\"Los\"}},\"auth\":{\"login\":\"Anmelden\"},\"ok\":\"OK\"}",
    );
    let out = code(
        d,
        &["i18n", "split", "messages/en.json", "--all-locales"],
        0,
    );
    assert!(out.contains("messages/en/home.json"), "{out}");
    let home: Value = serde_json::from_str(&read(d, "messages/en/home.json")).unwrap();
    assert_eq!(
        home,
        serde_json::json!({ "title": "Home", "hero": { "cta": "Start" } }),
        "{home}"
    );
    let auth: Value = serde_json::from_str(&read(d, "messages/de/auth.json")).unwrap();
    assert_eq!(auth, serde_json::json!({ "login": "Anmelden" }), "{auth}");
    drop(code(
        d,
        &["i18n", "merge", "messages/en", "--out", "merged.json"],
        0,
    ));
    let merged: Value = serde_json::from_str(&read(d, "merged.json")).unwrap();
    let before: Value = serde_json::from_str(original).unwrap();
    assert_eq!(merged, before, "round trip");

    write(
        d,
        "src/app/(shop)/cart/page.tsx",
        "const t = useTranslations(); t('home.title'); t('auth.login');",
    );
    write(d, "src/app/login/page.tsx", "t('auth.login')");
    write(d, "src/app/page.tsx", "t('home.hero.cta')");
    drop(code(
        d,
        &[
            "i18n",
            "split",
            "messages/en.json",
            "--by",
            "route",
            "--out",
            "routes",
        ],
        0,
    ));
    let cart: Value = serde_json::from_str(&read(d, "routes/cart.json")).unwrap();
    assert_eq!(
        cart,
        serde_json::json!({ "home": { "title": "Home" } }),
        "{cart}"
    );
    let index: Value = serde_json::from_str(&read(d, "routes/index.json")).unwrap();
    assert_eq!(
        index,
        serde_json::json!({ "home": { "hero": { "cta": "Start" } } }),
        "{index}"
    );
    let common: Value = serde_json::from_str(&read(d, "routes/common.json")).unwrap();
    assert_eq!(
        common,
        serde_json::json!({ "auth": { "login": "Log in" }, "ok": "OK" }),
        "{common}"
    );
    drop(code(
        d,
        &[
            "i18n",
            "merge",
            "routes",
            "--keep-prefix",
            "--out",
            "back.json",
        ],
        0,
    ));
    let back: Value = serde_json::from_str(&read(d, "back.json")).unwrap();
    assert_eq!(back, before, "route round trip");
}

fn translate_project(d: &Path) {
    write(
        d,
        "messages/en.json",
        "{\n  \"greet\": \"Hello {name}\",\n  \"items\": \"{n, plural, one {# item} other {# items}}\",\n  \"save\": \"Save <b>now</b>\"\n}\n",
    );
    write(
        d,
        "messages/fr.json",
        "{\n  \"greet\": \"Bonjour {name}\"\n}\n",
    );
    write(
        d,
        "rasp.toml",
        "[i18n.translate]\nglossary = { \"Save\" = \"Enregistrer\" }\ninstructions = \"Use informal tone.\"\n",
    );
}

#[test]
fn translate_prompt_and_validated_apply() {
    let dir = project();
    let d = dir.path();
    translate_project(d);
    let prompt = code(d, &["i18n", "translate", "--print-prompt"], 0);
    assert!(prompt.contains("\"items\""), "{prompt}");
    assert!(prompt.contains("- fr: one, many, other"), "{prompt}");
    assert!(prompt.contains("- Save: Enregistrer"), "{prompt}");
    assert!(prompt.contains("Use informal tone."), "{prompt}");
    assert!(!prompt.contains("\"greet\""), "{prompt}");
    let out = code(d, &["i18n", "translate", "--yes"], 2);
    assert!(out.is_empty(), "{out}");
    write(
        d,
        "reply.txt",
        "Sure!\n```json\n{\"fr\": {\"items\": \"{n, plural, one {# article} other {# articles}}\", \"save\": \"Enregistrer <b>vite</b>\"}}\n```\n",
    );
    let out = code(d, &["i18n", "translate", "--apply", "reply.txt"], 1);
    assert!(out.contains("rejected fr items"), "{out}");
    assert!(out.contains("✗ wrote 1 translation in 1 file"), "{out}");
    let fr: Value = serde_json::from_str(&read(d, "messages/fr.json")).unwrap();
    assert_eq!(fr["save"], "Enregistrer <b>vite</b>", "{fr}");
    assert!(fr.get("items").is_none(), "{fr}");
    write(
        d,
        "reply.json",
        "{\"fr\": {\"items\": \"{n, plural, one {# article} many {# d'articles} other {# articles}}\"}}",
    );
    let out = code(
        d,
        &["i18n", "translate", "--apply", "reply.json", "--json"],
        0,
    );
    let applied: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(applied["written"], 1, "{applied}");
    drop(code(d, &["i18n", "check"], 0));
    let out = code(d, &["i18n", "translate", "--yes"], 0);
    assert!(out.contains("nothing to translate"), "{out}");
    let broken = read(d, "messages/fr.json").replace("Enregistrer <b>vite</b>", "Enregistrer vite");
    write(d, "messages/fr.json", &broken);
    let prompt = code(d, &["i18n", "translate", "--print-prompt"], 0);
    assert!(prompt.contains("\"reason\": \"invalid\""), "{prompt}");
    assert!(
        prompt.contains("\"current\": \"Enregistrer vite\""),
        "{prompt}"
    );
    assert!(prompt.contains("missing `</b>`, `<b>`"), "{prompt}");
    write(
        d,
        "fix.json",
        "{\"fr\": {\"save\": \"Enregistrer <b>vite</b>\"}}",
    );
    drop(code(d, &["i18n", "translate", "--apply", "fix.json"], 0));
    drop(code(d, &["i18n", "check"], 0));
}

#[cfg(unix)]
#[test]
fn translate_runs_a_configured_agent() {
    let dir = project();
    let d = dir.path();
    translate_project(d);
    write(
        d,
        "agent.sh",
        "cat > prompt.txt\nprintf '%s\\n' 'Here you go:' '```json' '{\"fr\": {\"items\": \"{n, plural, one {# article} many {# articles} other {# articles}}\", \"save\": \"Enregistrer <b>vite</b>\"}}' '```'\n",
    );
    let config = read(d, "rasp.toml");
    write(
        d,
        "rasp.toml",
        &format!(
            "{config}agent = \"fake\"\n[i18n.translate.agents.fake]\ncommand = [\"sh\", \"agent.sh\"]\nstdin = true\n"
        ),
    );
    let out = code(d, &["i18n", "translate", "--yes"], 0);
    assert!(out.contains("asking fake for 2 keys"), "{out}");
    assert!(out.contains("wrote 2 translations in 1 file"), "{out}");
    assert!(
        read(d, "prompt.txt").contains("\"save\""),
        "prompt went to stdin"
    );
    drop(code(d, &["i18n", "check"], 0));
}

#[test]
fn mcp_exposes_i18n_tools() {
    let dir = project();
    let d = dir.path();
    translate_project(d);
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("mcp")
        .current_dir(d)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"i18n_check","arguments":{"usage":false}}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"i18n_missing","arguments":{}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"i18n_apply","arguments":{"translations":{"fr":{"save":"Enregistrer <b>vite</b>","items":"{n, plural, one {#} many {#} other {#}}"}}}}}"#,
    ];
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let replies = requests.map(|request| -> Value {
        writeln!(stdin, "{request}").unwrap();
        serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap()
    });
    drop(stdin);
    assert!(child.wait().unwrap().success(), "clean exit");
    let check = &replies[0]["result"]["structuredContent"];
    assert_eq!(check["errors"], 2, "{check}");
    let missing = &replies[1]["result"]["structuredContent"];
    assert_eq!(missing["total"], 2, "{missing}");
    assert_eq!(
        missing["plural_categories"]["fr"],
        serde_json::json!(["one", "many", "other"]),
        "{missing}"
    );
    let applied = &replies[2]["result"]["structuredContent"];
    assert_eq!(applied["written"], 2, "{applied}");
    drop(code(d, &["i18n", "check"], 0));
}

fn positions(dir: &Path, rule: &str) -> Vec<(String, usize, usize, String)> {
    let out = code(dir, &["i18n", "check", "--format", "json"], 1);
    let value: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["rule"].as_str() == Some(&format!("i18n/{rule}")))
        .map(|d| {
            (
                d["path"].as_str().unwrap().to_owned(),
                usize::try_from(d["line"].as_u64().unwrap()).unwrap(),
                usize::try_from(d["column"].as_u64().unwrap()).unwrap(),
                d["message"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn usage_scan_follows_the_syntax_tree() {
    let dir = project();
    let d = dir.path();
    write(
        d,
        "messages/en.json",
        r#"{
  "Home": { "title": "T", "sub": "S", "menu": { "a": "A", "b": "B" } },
  "Shop": { "cart": "C" },
  "auth": { "login": "L", "logout": "O" },
  "cart": { "empty": "E" },
  "app": { "hello": "H", "bye": "B" },
  "nav": { "vue": "V", "svelte": "S", "template": "T" },
  "rows": { "one": "R" },
  "stale": { "never": "N" },
  "plans": { "free": "F", "pro": "P" }
}
"#,
    );
    write(
        d,
        "src/app/page.tsx",
        "import { useTranslations } from 'next-intl';\nimport { getTranslations } from 'next-intl/server';\n// t('stale.never')\nexport default async function Page({ id }: { id: string }) {\n  const t = useTranslations('Home');\n  const s = await getTranslations({ locale: 'en', namespace: 'Shop' });\n  const labels = (t: Translator) => t('rows.one');\n  return <div>{t('title')}{t.rich('sub')}{t(`menu.${id}`)}{s('cart')}{s('gone')}{i18n.t('auth.login')}\n  <Trans i18nKey=\"cart.empty\" /><FormattedMessage id=\"app.hello\" /></div>;\n}\nconst messages = defineMessages({ bye: { id: 'app.bye', defaultMessage: 'Bye' } });\nconst ghost = 'nope';\nfunction Plans({ plan }) { const p = useTranslations('plans'); return p(plan); }\n",
    );
    write(
        d,
        "src/components/Nav.vue",
        "<template>\n  <p>{{ $t('nav.template') }}</p>\n</template>\n<script setup lang=\"ts\">\nconst { t } = useI18n();\nconst label = t('nav.vue');\nconst bad = t('nav.missing');\n</script>\n",
    );
    write(
        d,
        "src/components/Nav.svelte",
        "<script>\n  import { _ } from 'svelte-i18n';\n  const x = $t('nav.svelte');\n</script>\n<p>{x}</p>\n",
    );
    let unused = positions(d, "unused-key");
    let unused_keys: Vec<&str> = unused.iter().map(|u| u.3.as_str()).collect();
    assert_eq!(
        unused_keys,
        [
            "`auth.logout` is not used in code",
            "`stale.never` is not used in code"
        ],
        "{unused:#?}"
    );
    let logout = unused.iter().find(|u| u.3.contains("logout")).unwrap();
    assert_eq!((logout.1, logout.2), (4, 28), "{logout:?}");
    let undefined = positions(d, "undefined-key");
    let found: Vec<(&str, usize, usize, &str)> = undefined
        .iter()
        .map(|(p, l, c, m)| (p.as_str(), *l, *c, m.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (
                "src/app/page.tsx",
                8,
                74,
                "`Shop.gone` is used here but not defined in any source locale"
            ),
            (
                "src/components/Nav.vue",
                7,
                16,
                "`nav.missing` is used here but not defined in any source locale"
            ),
        ],
        "{undefined:#?}"
    );
}

#[test]
fn icu_source_plurals_are_valid_and_targets_follow_cldr() {
    let dir = project();
    let d = dir.path();
    write(
        d,
        "package.json",
        r#"{"dependencies":{"next-intl":"4.0.0"}}"#,
    );
    write(
        d,
        "messages/en.json",
        "{\n  \"items\": \"{n, plural, =0 {No items} other {# items}}\"\n}\n",
    );
    write(
        d,
        "messages/fr.json",
        "{\n  \"items\": \"{n, plural, =0 {Aucun} other {# articles}}\"\n}\n",
    );
    write(
        d,
        "messages/ja.json",
        "{\n  \"items\": \"{n, plural, other {# 個}}\"\n}\n",
    );
    let found = diagnostics(d, &["--no-usage"], 1);
    assert_eq!(
        found.iter().filter(|f| f.0 == "plural-forms").count(),
        1,
        "{found:#?}"
    );
    assert!(
        has(
            &found,
            "plural-forms",
            "messages/fr.json",
            "`one`, `many` required by fr"
        ),
        "{found:#?}"
    );
}

#[test]
fn merge_restores_the_original_key_order() {
    let dir = project();
    let d = dir.path();
    let original = "{\n  \"zeta\": {\n    \"b\": \"B\",\n    \"a\": \"A\"\n  },\n  \"ok\": \"OK\",\n  \"alpha\": {\n    \"y\": \"Y\",\n    \"x\": \"X\"\n  },\n  \"mid\": \"M\",\n  \"zeta2\": {\n    \"q\": \"Q\"\n  }\n}\n";
    write(d, "messages/en.json", original);
    drop(code(d, &["i18n", "split", "messages/en.json"], 0));
    drop(code(
        d,
        &["i18n", "merge", "messages/en", "--out", "merged.json"],
        0,
    ));
    assert_eq!(read(d, "merged.json"), original);
}

fn warning_only(dir: &Path) {
    write(
        dir,
        "package.json",
        r#"{"dependencies":{"next-intl":"4.0.0"}}"#,
    );
    write(dir, "messages/en.json", "{\"Home\":{\"title\":\"Hi\"}}\n");
    write(
        dir,
        "messages/fr.json",
        "{\"Home\":{\"title\":\"Salut\",\"stale\":\"Old\"}}\n",
    );
    write(
        dir,
        "src/p.tsx",
        "import { useTranslations } from 'next-intl';\nexport function P() { const t = useTranslations('Home'); return t('title'); }\n",
    );
}

#[test]
fn check_deny_warnings_turns_a_warning_into_exit_one() {
    let dir = project();
    warning_only(dir.path());
    let out = code(dir.path(), &["i18n", "check", "--format", "compact"], 0);
    assert!(
        out.contains("messages/fr.json:1:27: warning [i18n/extra-key] `Home.stale` is not in the source locale en"),
        "{out}"
    );
    assert!(out.contains("0 errors, 1 warning"), "{out}");
    let out = code(
        dir.path(),
        &["i18n", "check", "--format", "compact", "--deny-warnings"],
        1,
    );
    assert!(out.contains("0 errors, 1 warning"), "{out}");
}

#[test]
fn split_depth_names_namespaces_by_two_segments_and_merges_back() {
    let dir = project();
    let original = "{\"shop\":{\"cart\":{\"empty\":\"Empty\",\"total\":\"Total\"},\"home\":{\"title\":\"Home\"}},\"nav\":{\"home\":\"Home\"}}\n";
    write(dir.path(), "messages/de.json", original);
    let json = |path: &str| -> Value { serde_json::from_str(&read(dir.path(), path)).unwrap() };
    let out = code(
        dir.path(),
        &[
            "i18n",
            "split",
            "messages/de.json",
            "--depth",
            "2",
            "--remove",
        ],
        0,
    );
    assert!(out.contains("messages/de/shop/cart.json  2 keys"), "{out}");
    assert!(!dir.path().join("messages/de.json").exists(), "{out}");
    assert_eq!(
        json("messages/de/shop/cart.json"),
        serde_json::json!({"empty": "Empty", "total": "Total"})
    );
    assert_eq!(
        json("messages/de/shop/home.json"),
        serde_json::json!({"title": "Home"})
    );
    assert_eq!(
        json("messages/de/_root.json"),
        serde_json::json!({"nav": {"home": "Home"}})
    );
    let out = code(dir.path(), &["i18n", "merge", "messages/de"], 0);
    assert!(out.contains("merged into messages/de.json"), "{out}");
    assert_eq!(
        json("messages/de.json"),
        serde_json::from_str::<Value>(original).unwrap()
    );
}

#[test]
fn translate_key_limits_the_prompt_to_matching_keys() {
    let dir = project();
    write(
        dir.path(),
        "package.json",
        r#"{"dependencies":{"next-intl":"4.0.0"}}"#,
    );
    write(
        dir.path(),
        "messages/en.json",
        "{\"Home\":{\"title\":\"Welcome\",\"body\":\"Hello\"},\"Nav\":{\"home\":\"Home\"}}\n",
    );
    write(dir.path(), "messages/fr.json", "{}\n");
    let all = code(dir.path(), &["i18n", "translate", "--print-prompt"], 0);
    assert!(all.contains("\"Nav.home\""), "{all}");
    let some = code(
        dir.path(),
        &["i18n", "translate", "--print-prompt", "--key", "Home.*"],
        0,
    );
    assert!(some.contains("\"Home.title\""), "{some}");
    assert!(some.contains("\"Home.body\""), "{some}");
    assert!(!some.contains("Nav.home"), "{some}");
}

type ApplyCase = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
    &'static str,
    &'static [&'static str],
);

const APPLY_CASES: [ApplyCase; 5] = [
    (
        "po",
        &[
            (
                "po/en.po",
                "msgid \"\"\nmsgstr \"\"\n\"Language: en\\n\"\n\nmsgid \"Open\"\nmsgstr \"Open\"\n\nmsgid \"Say \\\"hi\\\"\"\nmsgstr \"Say \\\"hi\\\"\"\n",
            ),
            (
                "po/fr.po",
                "msgid \"\"\nmsgstr \"\"\n\"Language: fr\\n\"\n\"Plural-Forms: nplurals=2; plural=(n > 1);\\n\"\n\nmsgid \"Open\"\nmsgstr \"Ouvrir\"\n",
            ),
        ],
        r#"{"fr":{"Say \"hi\"":"Dis \"salut\""}}"#,
        "po/fr.po",
        &["msgid \"Say \\\"hi\\\"\"\nmsgstr \"Dis \\\"salut\\\"\"\n"],
    ),
    (
        "android",
        &[
            (
                "app/src/main/res/values/strings.xml",
                "<resources>\n    <string name=\"open\">Open</string>\n    <string name=\"quote\">It's here</string>\n</resources>\n",
            ),
            (
                "app/src/main/res/values-fr/strings.xml",
                "<resources>\n    <string name=\"open\">Ouvrir</string>\n</resources>\n",
            ),
        ],
        r#"{"fr":{"strings:quote":"C'est ici & là"}}"#,
        "app/src/main/res/values-fr/strings.xml",
        &["<string name=\"quote\">C\\'est ici &amp; là</string>\n</resources>"],
    ),
    (
        "strings",
        &[
            (
                "App/en.lproj/Localizable.strings",
                "\"open\" = \"Open\";\n\"quote\" = \"Say \\\"hi\\\"\";\n",
            ),
            (
                "App/fr.lproj/Localizable.strings",
                "\"open\" = \"Ouvrir\";\n",
            ),
        ],
        r#"{"fr":{"Localizable:quote":"Dis \"salut\""}}"#,
        "App/fr.lproj/Localizable.strings",
        &["\"open\" = \"Ouvrir\";\n\"quote\" = \"Dis \\\"salut\\\"\";\n"],
    ),
    (
        "yaml",
        &[
            ("Gemfile", "gem \"rails\"\n"),
            (
                "config/locales/en.yml",
                "en:\n  open: \"Open\"\n  users:\n    title: \"Users\"\n",
            ),
            ("config/locales/fr.yml", "fr:\n  open: \"Ouvrir\"\n"),
        ],
        r#"{"fr":{"users.title":"Utilisateurs"}}"#,
        "config/locales/fr.yml",
        &["users:\n    title: Utilisateurs\n"],
    ),
    (
        "xliff",
        &[(
            "locale/messages.fr.xlf",
            "<xliff version=\"1.2\"><file source-language=\"en\" target-language=\"fr\"><body><trans-unit id=\"a\"><source>Open</source><target>Ouvrir</target></trans-unit><trans-unit id=\"b\"><source>Save &amp; close</source></trans-unit></body></file></xliff>",
        )],
        r#"{"fr":{"messages:b":"Enregistrer & fermer"}}"#,
        "locale/messages.fr.xlf",
        &[
            "<source>Save &amp; close</source><target state=\"translated\">Enregistrer &amp; fermer</target></trans-unit>",
        ],
    ),
];

#[test]
fn translate_apply_writes_every_catalog_format() {
    for (name, files, reply, target, expected) in APPLY_CASES {
        let dir = project();
        let d = dir.path();
        for (path, content) in files {
            write(d, path, content);
        }
        drop(code(d, &["i18n", "check", "--no-usage"], 1));
        write(d, "reply.json", reply);
        let out = code(d, &["i18n", "translate", "--apply", "reply.json"], 0);
        assert!(
            out.contains("wrote 1 translation in 1 file"),
            "{name}: {out}"
        );
        let written = read(d, target);
        for part in expected {
            assert!(written.contains(part), "{name}: {part}\n{written}");
        }
        drop(code(d, &["i18n", "check", "--no-usage"], 0));
    }
}

#[test]
fn an_empty_android_catalog_is_checked_and_filled() {
    let dir = project();
    let d = dir.path();
    write(
        d,
        "app/src/main/res/values/strings.xml",
        "<resources>\n    <string name=\"open\">Open</string>\n</resources>\n",
    );
    write(
        d,
        "app/src/main/res/values-fr/strings.xml",
        "<resources>\n</resources>\n",
    );
    write(
        d,
        "app/src/main/res/values-fr/colors.xml",
        "<resources><color name=\"x\">#fff</color></resources>",
    );
    let found = diagnostics(d, &["--no-usage"], 1);
    assert!(
        has(
            &found,
            "missing-key",
            "app/src/main/res/values-fr/strings.xml",
            "`open`"
        ),
        "{found:#?}"
    );
    assert!(
        !found.iter().any(|(_, p, _, _)| p.contains("colors")),
        "{found:#?}"
    );
    write(d, "reply.json", r#"{"fr":{"open":"Ouvrir"}}"#);
    let out = code(d, &["i18n", "translate", "--apply", "reply.json"], 0);
    assert!(
        out.contains("skipped  fr strings:open  no translation in the reply"),
        "{out}"
    );
    assert!(out.contains("wrote 0 translations in 0 files"), "{out}");
    write(d, "reply.json", r#"{"fr":{"strings:open":"Ouvrir"}}"#);
    let out = code(d, &["i18n", "translate", "--apply", "reply.json"], 0);
    assert!(out.contains("wrote 1 translation in 1 file"), "{out}");
    assert!(
        read(d, "app/src/main/res/values-fr/strings.xml")
            .contains("<string name=\"open\">Ouvrir</string>"),
        "{}",
        read(d, "app/src/main/res/values-fr/strings.xml")
    );
    drop(code(d, &["i18n", "check", "--no-usage"], 0));
}

fn angular(version: &str) -> tempfile::TempDir {
    let dir = project();
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/i18n/angular")
        .join(version)
        .join("src/locale");
    for entry in std::fs::read_dir(&from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        write(
            dir.path(),
            &format!("src/locale/{name}"),
            &std::fs::read_to_string(entry.path()).unwrap(),
        );
    }
    dir
}

#[test]
fn angular_source_xliff_reports_units_missing_from_each_locale() {
    for (version, de_line, greeting) in [
        (
            "xliff1",
            9,
            r#"Hello, <x id="INTERPOLATION" equiv-text="{{ name }}"/>!"#,
        ),
        (
            "xliff2",
            10,
            r#"Hello, <ph id="0" equiv="INTERPOLATION" disp="{{ name }}"/>!"#,
        ),
    ] {
        let dir = angular(version);
        let d = dir.path();
        let found = diagnostics(d, &["--no-usage"], 1);
        let fr = "src/locale/messages.fr.xlf";
        let de = "src/locale/messages.de.xlf";
        let missing: Vec<_> = found
            .iter()
            .map(|(rule, path, line, message)| {
                (rule.as_str(), path.as_str(), *line, message.as_str())
            })
            .collect();
        assert_eq!(
            missing,
            [
                (
                    "missing-key",
                    de,
                    de_line,
                    "de is missing `inboxEmpty` (en-US: \"No messages\")"
                ),
                (
                    "missing-key",
                    fr,
                    1,
                    "fr is missing `inboxEmpty` (en-US: \"No messages\")"
                ),
                (
                    "missing-key",
                    fr,
                    1,
                    &format!("fr is missing `inboxGreeting` (en-US: \"{greeting}\")")
                ),
            ],
            "{version}: {found:#?}"
        );
        let summary = code(d, &["i18n", "check", "--no-usage"], 1);
        assert!(
            summary.contains("src/locale/messages.{locale}.xlf  source en-US"),
            "{version}: {summary}"
        );
        assert!(
            !summary.contains("src/locale/messages.xlf  source"),
            "{version}: {summary}"
        );
    }
}

#[test]
fn angular_translate_adds_missing_units_from_the_source_xliff() {
    for (version, placeholder) in [
        (
            "xliff1",
            r#"<x id=\"INTERPOLATION\" equiv-text=\"{{ name }}\"/>"#,
        ),
        (
            "xliff2",
            r#"<ph id=\"0\" equiv=\"INTERPOLATION\" disp=\"{{ name }}\"/>"#,
        ),
    ] {
        let dir = angular(version);
        let d = dir.path();
        let prompt = code(d, &["i18n", "translate", "--print-prompt"], 0);
        for key in ["messages:inboxEmpty", "messages:inboxGreeting"] {
            assert!(prompt.contains(key), "{version}: {prompt}");
        }
        write(
            d,
            "reply.json",
            &format!(
                r#"{{"fr":{{"messages:inboxEmpty":"Aucun message","messages:inboxGreeting":"Bonjour, {placeholder} !"}},"de":{{"messages:inboxEmpty":"Keine Nachrichten"}}}}"#
            ),
        );
        let out = code(d, &["i18n", "translate", "--apply", "reply.json"], 0);
        assert!(
            out.contains("wrote 3 translations in 2 files"),
            "{version}: {out}"
        );
        drop(code(d, &["i18n", "check", "--no-usage"], 0));
        let fr = read(d, "src/locale/messages.fr.xlf");
        let raw = placeholder.replace("\\\"", "\"");
        assert!(
            fr.contains(&format!("Bonjour, {raw} !</target>")),
            "{version}: {fr}"
        );
        assert!(fr.contains("inbox.component.html"), "{version}: {fr}");
        assert_eq!(
            fr.matches("id=\"inboxEmpty\"").count(),
            1,
            "{version}: {fr}"
        );
        let de = read(d, "src/locale/messages.de.xlf");
        assert!(de.contains("Keine Nachrichten</target>"), "{version}: {de}");
        assert!(!de.contains("inbox.component.html"), "{version}: {de}");
        if version == "xliff2" {
            assert!(!fr.contains("<target state="), "{version}: {fr}");
            assert_eq!(
                fr.matches("<segment state=\"translated\">").count(),
                3,
                "{version}: {fr}"
            );
        }
    }
}
