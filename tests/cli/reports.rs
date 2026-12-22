use std::collections::BTreeMap;
use std::sync::LazyLock;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use regex::Regex;
use serde_json::Value;

use crate::sandbox::Run;

const SARIF: &str = include_str!("../fixtures/report-schemas/sarif-2.1.0.json");
const GITLAB: &str = include_str!("../fixtures/report-schemas/gitlab-codeclimate.json");
const JUNIT: &str = include_str!("../fixtures/report-schemas/junit-10.xsd");

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Finding {
    pub(crate) path: String,
    pub(crate) line: u64,
    pub(crate) error: bool,
    pub(crate) rule: String,
}

fn compile(schema: &str) -> jsonschema::Validator {
    let schema: Value = serde_json::from_str(schema).unwrap();
    jsonschema::options()
        .should_validate_formats(true)
        .build(&schema)
        .unwrap()
}

static SARIF_SCHEMA: LazyLock<jsonschema::Validator> = LazyLock::new(|| compile(SARIF));
static GITLAB_SCHEMA: LazyLock<jsonschema::Validator> = LazyLock::new(|| compile(GITLAB));
static JUNIT_SCHEMA: LazyLock<Xsd> = LazyLock::new(|| Xsd::parse(JUNIT));

#[track_caller]
fn valid(schema: &jsonschema::Validator, value: &Value, run: &Run) {
    let problems: Vec<String> = schema
        .iter_errors(value)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect();
    assert!(problems.is_empty(), "{problems:#?} in {run}");
}

fn decode(uri: &str) -> String {
    percent_encoding::percent_decode_str(uri)
        .decode_utf8()
        .unwrap()
        .into_owned()
}

#[track_caller]
pub(crate) fn json(run: &Run) -> Vec<Finding> {
    let value = run.json();
    let found: Vec<Finding> = value["diagnostics"]
        .as_array()
        .unwrap_or_else(|| panic!("no diagnostics in {run}"))
        .iter()
        .map(|d| Finding {
            path: d["path"].as_str().unwrap().to_owned(),
            line: d["line"].as_u64().unwrap(),
            error: d["severity"] == "error",
            rule: d["rule"].as_str().unwrap().to_owned(),
        })
        .collect();
    let errors = found.iter().filter(|finding| finding.error).count();
    assert_eq!(value["summary"]["errors"], errors, "{run}");
    assert_eq!(value["summary"]["warnings"], found.len() - errors, "{run}");
    assert_eq!(
        value["summary"]["complete"],
        value["failed"].as_array().unwrap().is_empty(),
        "{run}"
    );
    sorted(found)
}

#[track_caller]
pub(crate) fn sarif(run: &Run) -> Vec<Finding> {
    let value = run.json();
    valid(&SARIF_SCHEMA, &value, run);
    let log = &value["runs"][0];
    let known: Vec<&Value> = log["tool"]["driver"]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| &rule["id"])
        .collect();
    sorted(
        log["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|result| {
                assert!(known.contains(&&result["ruleId"]), "{result} in {run}");
                let place = &result["locations"][0]["physicalLocation"];
                Finding {
                    path: decode(place["artifactLocation"]["uri"].as_str().unwrap()),
                    line: place["region"]["startLine"].as_u64().unwrap(),
                    error: result["level"] == "error",
                    rule: result["ruleId"].as_str().unwrap().to_owned(),
                }
            })
            .collect(),
    )
}

#[track_caller]
pub(crate) fn gitlab(run: &Run) -> Vec<Finding> {
    let value = run.json();
    let issues = value.as_array().unwrap();
    let mut prints = std::collections::BTreeSet::new();
    sorted(
        issues
            .iter()
            .map(|issue| {
                valid(&GITLAB_SCHEMA, issue, run);
                assert!(
                    prints.insert(issue["fingerprint"].to_string()),
                    "two issues share the fingerprint of {issue} in {run}"
                );
                let severity = issue["severity"].as_str().unwrap();
                assert!(
                    ["info", "minor", "major", "critical", "blocker"].contains(&severity),
                    "{issue}"
                );
                Finding {
                    path: issue["location"]["path"].as_str().unwrap().to_owned(),
                    line: issue["location"]["lines"]["begin"].as_u64().unwrap(),
                    error: severity == "major",
                    rule: issue["check_name"].as_str().unwrap().to_owned(),
                }
            })
            .collect(),
    )
}

static LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(.+?):(\d+):(\d+): (error|warn|warning) \[([^\]]+)\] .+$").unwrap()
});

fn finding_line(line: &str) -> Option<Finding> {
    LINE.captures(line).map(|caps| Finding {
        path: caps[1].to_owned(),
        line: caps[2].parse().unwrap(),
        error: &caps[4] == "error",
        rule: caps[5].to_owned(),
    })
}

#[track_caller]
pub(crate) fn compact(run: &Run) -> Vec<Finding> {
    let mut lines: Vec<&str> = run.stdout.lines().collect();
    let summary = lines.pop().unwrap_or_default();
    assert!(summary.contains(" file"), "no summary in {run}");
    sorted(
        lines
            .into_iter()
            .map(|line| finding_line(line).unwrap_or_else(|| panic!("odd line `{line}` in {run}")))
            .collect(),
    )
}

#[track_caller]
pub(crate) fn junit(run: &Run) -> Vec<Finding> {
    let mut tree = Node::parse(&run.stdout);
    let suites = tree.nodes.iter_mut();
    for case in suites.flat_map(|suite| &mut suite.nodes) {
        let file = case.attributes.remove("file");
        if file.is_some() || !case.nodes.is_empty() {
            assert_eq!(file.as_ref(), case.attributes.get("name"), "{run}");
        }
    }
    let problems = JUNIT_SCHEMA.check(&tree);
    assert!(problems.is_empty(), "{problems:#?} in {run}");
    let suite = tree.children("testsuite").next().unwrap();
    let cases: Vec<&Node> = suite.children("testcase").collect();
    let having = |name: &str| {
        cases
            .iter()
            .filter(|case| case.children(name).next().is_some())
            .count()
            .to_string()
    };
    for node in [&tree, suite] {
        assert_eq!(node.attributes["tests"], cases.len().to_string(), "{run}");
        assert_eq!(node.attributes["failures"], having("failure"), "{run}");
        assert_eq!(node.attributes["errors"], having("error"), "{run}");
    }
    sorted(
        cases
            .iter()
            .flat_map(|case| case.children("failure").chain(case.children("system-out")))
            .flat_map(|node| node.text.lines())
            .filter_map(finding_line)
            .collect(),
    )
}

static COMMAND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^::([a-z-]+)(?: ([^:]*))?::(.*)$").unwrap());

fn unescape(text: &str) -> String {
    text.replace("%0D", "\r")
        .replace("%0A", "\n")
        .replace("%3A", ":")
        .replace("%2C", ",")
        .replace("%25", "%")
}

#[track_caller]
pub(crate) fn github(run: &Run) -> Vec<Finding> {
    sorted(
        run.stdout
            .lines()
            .filter(|line| line.starts_with("::"))
            .filter_map(|line| {
                let caps = COMMAND
                    .captures(line)
                    .unwrap_or_else(|| panic!("not a workflow command: `{line}` in {run}"));
                assert!(
                    ["error", "warning", "notice"].contains(&&caps[1]),
                    "`{line}` in {run}"
                );
                let properties: BTreeMap<&str, String> = caps
                    .get(2)
                    .map_or("", |found| found.as_str())
                    .split(',')
                    .filter(|part| !part.is_empty())
                    .map(|part| {
                        let (key, value) = part
                            .split_once('=')
                            .unwrap_or_else(|| panic!("`{part}` in {run}"));
                        assert!(
                            ["title", "file", "line", "endLine", "col", "endColumn"].contains(&key),
                            "`{key}` in {run}"
                        );
                        (key, unescape(value))
                    })
                    .collect();
                let rule = properties
                    .get("title")
                    .and_then(|title| title.strip_prefix("rasp "))?;
                Some(Finding {
                    path: properties.get("file")?.clone(),
                    line: properties["line"].parse().unwrap(),
                    error: &caps[1] == "error",
                    rule: rule.to_owned(),
                })
            })
            .collect(),
    )
}

fn sorted(mut found: Vec<Finding>) -> Vec<Finding> {
    found.sort();
    found
}

#[derive(Debug, Default)]
pub(crate) struct Node {
    name: String,
    attributes: BTreeMap<String, String>,
    nodes: Vec<Self>,
    text: String,
}

impl Node {
    fn open(start: &BytesStart<'_>) -> Self {
        Self {
            name: start.name().as_ref().to_owned(),
            attributes: start
                .attributes()
                .map(|attribute| {
                    let attribute = attribute.unwrap();
                    let raw: &str = &attribute.value;
                    (
                        attribute.key.as_ref().to_owned(),
                        quick_xml::escape::unescape(raw).unwrap().into_owned(),
                    )
                })
                .collect(),
            ..Self::default()
        }
    }

    pub(crate) fn parse(text: &str) -> Self {
        let mut reader = Reader::from_str(text);
        let mut stack = vec![Self::default()];
        loop {
            match reader.read_event().unwrap() {
                Event::Start(start) => stack.push(Self::open(&start)),
                Event::Empty(start) => stack.last_mut().unwrap().nodes.push(Self::open(&start)),
                Event::End(_) => {
                    let done = stack.pop().unwrap();
                    stack.last_mut().unwrap().nodes.push(done);
                }
                Event::Text(text) => stack.last_mut().unwrap().text.push_str(&text),
                Event::GeneralRef(name) => {
                    let entity = format!("&{};", &*name);
                    stack
                        .last_mut()
                        .unwrap()
                        .text
                        .push_str(&quick_xml::escape::unescape(&entity).unwrap());
                }
                Event::Eof => break,
                _ => {}
            }
        }
        assert_eq!(stack.len(), 1, "unclosed elements");
        stack.pop().unwrap().nodes.pop().unwrap()
    }

    fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Self> {
        self.nodes.iter().filter(move |node| node.name == name)
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }
}

struct Xsd {
    root: Node,
}

impl Xsd {
    fn parse(text: &str) -> Self {
        Self {
            root: Node::parse(text),
        }
    }

    fn named(&self, kind: &str, name: &str) -> Option<&Node> {
        self.root
            .nodes
            .iter()
            .find(|node| node.name == kind && node.attribute("name") == Some(name))
    }

    fn check(&self, tree: &Node) -> Vec<String> {
        let mut problems = Vec::new();
        match self.named("xs:element", &tree.name) {
            Some(element) => self.element(element, tree, &tree.name, &mut problems),
            None => problems.push(format!("no element <{}>", tree.name)),
        }
        problems
    }

    fn element(&self, schema: &Node, node: &Node, at: &str, problems: &mut Vec<String>) {
        let complex = schema.children("xs:complexType").next().or_else(|| {
            schema
                .attribute("type")
                .and_then(|name| self.named("xs:complexType", name))
        });
        let Some(complex) = complex else {
            if !node.nodes.is_empty() || !node.attributes.is_empty() {
                problems.push(format!("{at} holds only text"));
            }
            return;
        };
        let allowed: BTreeMap<&str, &Node> = complex
            .children("xs:attribute")
            .map(|attribute| (attribute.attribute("name").unwrap(), attribute))
            .collect();
        for (name, value) in &node.attributes {
            match allowed.get(name.as_str()) {
                None => problems.push(format!("{at} has no attribute `{name}`")),
                Some(attribute) => self.value(attribute, value, &format!("{at}@{name}"), problems),
            }
        }
        for (name, attribute) in &allowed {
            if attribute.attribute("use") == Some("required")
                && !node.attributes.contains_key(*name)
            {
                problems.push(format!("{at} needs `{name}`"));
            }
        }
        if complex.attribute("mixed") != Some("true") && !node.text.trim().is_empty() {
            problems.push(format!("{at} holds text"));
        }
        let content: String = complex
            .nodes
            .iter()
            .filter(|child| ["xs:sequence", "xs:choice"].contains(&child.name.as_str()))
            .map(particle)
            .collect();
        let held = node.nodes.iter().fold(String::new(), |mut text, child| {
            text.push_str(&child.name);
            text.push(';');
            text
        });
        if !Regex::new(&format!("^(?:{content})$"))
            .unwrap()
            .is_match(&held)
        {
            problems.push(format!("{at} holds {held}"));
        }
        for child in &node.nodes {
            let inner = format!("{at}/{}", child.name);
            match self.named("xs:element", &child.name) {
                Some(element) => self.element(element, child, &inner, problems),
                None if ["stackTrace"].contains(&child.name.as_str()) => {}
                None => problems.push(format!("no element <{}>", child.name)),
            }
        }
    }

    fn value(&self, attribute: &Node, value: &str, at: &str, problems: &mut Vec<String>) {
        let pattern = attribute
            .attribute("type")
            .and_then(|name| self.named("xs:simpleType", name))
            .and_then(|simple| simple.children("xs:restriction").next())
            .and_then(|restriction| restriction.children("xs:pattern").next())
            .and_then(|pattern| pattern.attribute("value"));
        if let Some(pattern) = pattern
            && !Regex::new(&format!("^(?:{pattern})$"))
                .unwrap()
                .is_match(value)
        {
            problems.push(format!("{at} is `{value}`, not {pattern}"));
        }
    }
}

fn particle(node: &Node) -> String {
    let inner = match node.name.as_str() {
        "xs:element" => format!(
            "{};",
            regex::escape(
                node.attribute("ref")
                    .or_else(|| node.attribute("name"))
                    .unwrap()
            )
        ),
        "xs:sequence" => node.nodes.iter().map(particle).collect(),
        "xs:choice" => node
            .nodes
            .iter()
            .map(particle)
            .collect::<Vec<_>>()
            .join("|"),
        other => panic!("unsupported {other}"),
    };
    let least = node.attribute("minOccurs").unwrap_or("1");
    let most = match node.attribute("maxOccurs").unwrap_or("1") {
        "unbounded" => "",
        bound => bound,
    };
    format!("(?:{inner}){{{least},{most}}}")
}

#[test]
fn the_schema_checker_rejects_what_the_junit_schema_forbids() {
    let schema = Xsd::parse(JUNIT);
    let check = |body: &str| schema.check(&Node::parse(body));
    let suite = |inner: &str| {
        format!(
            r#"<testsuites><testsuite name="a" tests="1" failures="0" errors="0">{inner}</testsuite></testsuites>"#
        )
    };
    assert_eq!(
        check(&suite(
            r#"<testcase name="b"><failure message="m">text</failure></testcase>"#
        )),
        Vec::<String>::new()
    );
    for (broken, reason) in [
        ("<testcase/>", "needs `name`"),
        (r#"<testcase name="b" file="c"/>"#, "no attribute `file`"),
        (r#"<testcase name="b">text</testcase>"#, "holds text"),
        (r#"<failure message="b"/>"#, "holds failure;"),
        (
            r#"<testcase name="b"><properties/></testcase>"#,
            "holds properties;",
        ),
    ] {
        let problems = check(&suite(broken));
        assert!(
            problems.iter().any(|problem| problem.contains(reason)),
            "{broken}: {problems:?}"
        );
    }
    assert!(
        check(r#"<testsuites time="1.2345"/>"#)
            .iter()
            .any(|problem| problem.contains("1.2345"))
    );
}
