use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const MOST_PLACES: usize = 30;
const LEAST_POINTS: f64 = 0.05;
const SCORED_METRICS: [(&str, &str); 5] = [
    ("FCP", "first-contentful-paint"),
    ("LCP", "largest-contentful-paint"),
    ("TBT", "total-blocking-time"),
    ("CLS", "cumulative-layout-shift"),
    ("SI", "speed-index"),
];

#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Source {
    pub(crate) file: String,
    pub(crate) line: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Place {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) element: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) selector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) resource: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) built: Option<Source>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Problem {
    pub(crate) audit: String,
    pub(crate) points: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) places: Vec<Place>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Audit {
    pub(crate) title: String,
    pub(crate) fix: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) help: Option<String>,
}

pub(crate) type Audits = BTreeMap<String, Audit>;

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn erf(x: f64) -> f64 {
    let t = 1.0 / 0.327_591_1_f64.mul_add(x.abs(), 1.0);
    let series = [-1.453_152_027, 1.421_413_741, -0.284_496_736, 0.254_829_592]
        .into_iter()
        .fold(1.061_405_429, |sum: f64, term| sum.mul_add(t, term))
        * t;
    x.signum() * (-series).mul_add((-x * x).exp(), 1.0)
}

pub(crate) fn curve(p10: f64, median: f64, value: f64) -> f64 {
    if value <= 0.0 || p10 <= 0.0 || p10 >= median {
        return 1.0;
    }
    let spread = -(p10 / median).ln();
    let at = (value / median).ln() * 0.906_193_802_436_823_2 / spread;
    let share = (1.0 - erf(at)) / 2.0;
    if value <= p10 {
        share.clamp(0.9, 1.0)
    } else if value <= median {
        share.clamp(0.5, 0.9)
    } else {
        share.clamp(0.0, 0.5)
    }
}

pub(crate) fn unlinked(markdown: &str) -> (String, Option<String>) {
    let mut plain = String::new();
    let mut link = None;
    let mut rest = markdown;
    while let Some((before, after)) = rest.split_once('[') {
        plain.push_str(before);
        let parts = after.split_once("](").and_then(|(label, tail)| {
            let (url, tail) = tail.split_once(')')?;
            url.starts_with("http").then_some((label, url, tail))
        });
        if let Some((label, url, tail)) = parts {
            if label.starts_with("Learn") {
                plain.truncate(plain.trim_end().len());
                rest = tail.strip_prefix('.').unwrap_or(tail);
            } else {
                plain.push_str(label);
                rest = tail;
            }
            _ = link.get_or_insert_with(|| url.to_owned());
        } else {
            plain.push('[');
            rest = after;
        }
    }
    plain.push_str(rest);
    (plain.trim().to_owned(), link)
}

fn relative_url(url: &str, origin: &str) -> String {
    match url.strip_prefix(origin) {
        Some("") => "/".to_owned(),
        Some(path) if path.starts_with('/') => path.to_owned(),
        _ => url.to_owned(),
    }
}

fn node_place(node: &Value) -> Option<Place> {
    let element = text(node, "snippet").map(str::to_owned);
    let selector = text(node, "selector").map(str::to_owned);
    (element.is_some() || selector.is_some()).then(|| Place {
        element,
        selector,
        message: text(node, "explanation").map(|message| {
            message
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        }),
        ..Place::default()
    })
}

fn item_place(item: &Value, origin: &str) -> Option<Place> {
    let is_node = |value: &Value| text(value, "type") == Some("node");
    let mut place = if is_node(item) {
        node_place(item)
    } else {
        item.as_object()
            .and_then(|fields| fields.values().find(|value| is_node(value)))
            .and_then(node_place)
    }
    .unwrap_or_default();
    let url = ["url", "href", "source"]
        .iter()
        .find_map(|key| text(item, key).filter(|url| url.contains(':') || url.starts_with('/')))
        .or_else(|| item.pointer("/sourceLocation/url").and_then(Value::as_str));
    place.resource = url.map(|url| relative_url(url, origin));
    if place.message.is_none() {
        place.message = ["description", "text", "statistic", "groupLabel", "label"]
            .iter()
            .find_map(|key| text(item, key))
            .map(str::to_owned);
    }
    (place != Place::default()).then_some(place)
}

fn places(details: &Value, origin: &str, found: &mut Vec<Place>) {
    let items = || {
        details
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    match text(details, "type") {
        Some("table" | "opportunity") => {
            found.extend(items().filter_map(|item| item_place(item, origin)));
        }
        Some("list") => items().for_each(|item| places(item, origin, found)),
        Some("list-section") => {
            if let Some(value) = details.get("value") {
                places(value, origin, found);
            }
        }
        Some("node") => found.extend(node_place(details)),
        _ => {}
    }
}

struct Metric {
    name: &'static str,
    audit: &'static str,
    weight: f64,
    value: f64,
    p10: f64,
    median: f64,
}

impl Metric {
    fn lost(&self, saving: f64) -> f64 {
        let better = curve(self.p10, self.median, self.value - saving);
        (better - curve(self.p10, self.median, self.value)) * self.weight * 100.0
    }
}

fn metrics(report: &Value, weights: &BTreeMap<&str, f64>) -> Vec<Metric> {
    SCORED_METRICS
        .into_iter()
        .filter_map(|(name, id)| {
            let audit = report.get("audits")?.get(id)?;
            Some(Metric {
                name,
                audit: id,
                weight: *weights.get(id)?,
                value: number(audit, "numericValue")?,
                p10: audit.pointer("/scoringOptions/p10")?.as_f64()?,
                median: audit.pointer("/scoringOptions/median")?.as_f64()?,
            })
        })
        .collect()
}

fn shares(category: &Value) -> BTreeMap<&str, f64> {
    let weighted: Vec<(&str, f64)> = category
        .get("auditRefs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| Some((text(item, "id")?, number(item, "weight")?)))
        .collect();
    let total: f64 = weighted.iter().map(|(_, weight)| weight).sum();
    weighted
        .into_iter()
        .map(|(id, weight)| (id, if total > 0.0 { weight / total } else { 0.0 }))
        .collect()
}

fn speed_points(
    report: &Value,
    category: &Value,
    failing: &dyn Fn(&str) -> bool,
) -> BTreeMap<String, f64> {
    let weights = shares(category);
    let measured = metrics(report, &weights);
    let mut points: BTreeMap<String, f64> = BTreeMap::new();
    let mut explained: Vec<&str> = Vec::new();
    for (id, weight) in &weights {
        if *weight > 0.0 || !failing(id) {
            continue;
        }
        let Some(savings) = report
            .pointer(&format!("/audits/{id}/metricSavings"))
            .and_then(Value::as_object)
        else {
            continue;
        };
        let mut lost = 0.0;
        for metric in &measured {
            let saving = savings
                .get(metric.name)
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            if saving > 0.0 {
                lost += metric.lost(saving);
                explained.push(metric.audit);
            }
        }
        if lost >= LEAST_POINTS {
            _ = points.insert((*id).to_owned(), lost);
        }
    }
    for metric in &measured {
        let lost = (1.0 - curve(metric.p10, metric.median, metric.value)) * metric.weight * 100.0;
        if lost >= 1.0 && !explained.contains(&metric.audit) {
            _ = points.insert(metric.audit.to_owned(), lost);
        }
    }
    points
}

pub(crate) fn problems(report: &Value, origin: &str) -> (Vec<Problem>, Audits) {
    let audit = |id: &str| report.get("audits").and_then(|audits| audits.get(id));
    let failing =
        |id: &str| audit(id).is_some_and(|a| number(a, "score").is_some_and(|score| score < 1.0));
    let mut points: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    for (name, category) in report
        .get("categories")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if name == "performance" {
            for (id, lost) in speed_points(report, category, &failing) {
                _ = points.entry(id).or_default().insert(name.clone(), lost);
            }
            continue;
        }
        for (id, weight) in shares(category) {
            let score = audit(id).and_then(|a| number(a, "score")).unwrap_or(1.0);
            let lost = (1.0 - score) * weight * 100.0;
            if failing(id) && lost > 0.0 {
                _ = points
                    .entry(id.to_owned())
                    .or_default()
                    .insert(name.clone(), lost);
            }
        }
    }
    let mut audits = Audits::new();
    let mut found: Vec<Problem> = points
        .into_iter()
        .filter_map(|(id, points)| {
            let details = audit(&id)?;
            let (fix, help) = unlinked(text(details, "description").unwrap_or_default());
            let about = Audit {
                title: text(details, "title").unwrap_or(&id).to_owned(),
                fix,
                help,
            };
            drop(audits.insert(id.clone(), about));
            let mut all = Vec::new();
            if let Some(details) = details.get("details") {
                places(details, origin, &mut all);
            }
            all.dedup();
            all.truncate(MOST_PLACES);
            Some(Problem {
                audit: id,
                points,
                places: all,
            })
        })
        .collect();
    found.sort_by(|a, b| b.total().total_cmp(&a.total()));
    (found, audits)
}

impl Problem {
    pub(crate) fn total(&self) -> f64 {
        self.points.values().sum()
    }
}

fn shape(selector: &str) -> String {
    let mut out = String::with_capacity(selector.len());
    let mut chars = selector.chars().peekable();
    let is_name = |c: &char| c.is_alphanumeric() || matches!(c, '-' | '_' | '\\') || !c.is_ascii();
    while let Some(c) = chars.next() {
        match c {
            '#' => while chars.next_if(is_name).is_some() {},
            ':' => {
                while chars.next_if(is_name).is_some() {}
                if chars.next_if_eq(&'(').is_some() {
                    while chars.next().is_some_and(|c| c != ')') {}
                }
            }
            _ => out.push(c),
        }
    }
    let parts: Vec<&str> = out
        .split(" > ")
        .map(|part| match part.split('.').next() {
            Some(root @ ("html" | "body")) => root,
            _ => part,
        })
        .collect();
    parts.join(" > ")
}

impl Place {
    pub(crate) fn signature(&self) -> String {
        self.selector.as_deref().map_or_else(
            || {
                self.resource.as_deref().map_or_else(
                    || self.message.clone().unwrap_or_default(),
                    |url| url.split(['?', '#']).next().unwrap_or(url).to_owned(),
                )
            },
            shape,
        )
    }

    pub(crate) fn shown(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        parts.extend(self.element.as_deref().or(self.selector.as_deref()));
        parts.extend(self.resource.as_deref());
        if parts.is_empty() {
            parts.extend(self.message.as_deref());
        }
        parts.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Place, curve, problems, shape, unlinked};

    #[test]
    fn the_scoring_curve_matches_lighthouse() {
        for (p10, median, value, expected) in [
            (2500.0, 4000.0, 2500.0, 0.9),
            (2500.0, 4000.0, 4000.0, 0.5),
            (200.0, 600.0, 95.0, 0.984),
            (0.1, 0.25, 0.2, 0.623),
            (1800.0, 3000.0, 10_122.0, 0.001),
            (1800.0, 3000.0, 0.0, 1.0),
        ] {
            let score = curve(p10, median, value);
            assert!((score - expected).abs() < 0.002, "{value}: {score}");
        }
    }

    #[test]
    fn descriptions_lose_their_links_and_keep_the_words() {
        assert_eq!(
            unlinked("Add `alt`. [Learn more about `alt`](https://a.test/x)."),
            ("Add `alt`.".to_owned(), Some("https://a.test/x".to_owned()))
        );
        assert_eq!(
            unlinked("Slow. [Deferring](https://a.test/y) helps [0]."),
            (
                "Slow. Deferring helps [0].".to_owned(),
                Some("https://a.test/y".to_owned())
            )
        );
        assert_eq!(unlinked("plain"), ("plain".to_owned(), None));
    }

    #[test]
    fn selectors_of_one_template_have_one_shape() {
        assert_eq!(
            shape("main > h4#why-rasp.title:nth-child(3) > a"),
            "main > h4.title > a"
        );
        assert_eq!(
            shape("body.homepage > div.navbar > button"),
            shape("body > div.navbar > button"),
            "the class of the page is not a part of the template"
        );
        let resource = Place {
            resource: Some("/app.js?v=1".to_owned()),
            ..Place::default()
        };
        assert_eq!(resource.signature(), "/app.js");
    }

    #[test]
    fn points_follow_weights_and_metric_savings() {
        let report = json!({
            "categories": {
                "performance": { "auditRefs": [
                    { "id": "largest-contentful-paint", "weight": 25 },
                    { "id": "cumulative-layout-shift", "weight": 25 },
                    { "id": "total-blocking-time", "weight": 50 },
                    { "id": "render-blocking-insight", "weight": 0 },
                    { "id": "cache-insight", "weight": 0 }
                ] },
                "accessibility": { "auditRefs": [
                    { "id": "image-alt", "weight": 10 },
                    { "id": "button-name", "weight": 30 },
                    { "id": "accesskeys", "weight": 0 }
                ] },
                "seo": { "auditRefs": [ { "id": "image-alt", "weight": 1 }, { "id": "canonical", "weight": 3 } ] }
            },
            "audits": {
                "largest-contentful-paint": { "score": 0.5, "numericValue": 4000, "scoringOptions": { "p10": 2500, "median": 4000 } },
                "cumulative-layout-shift": { "title": "Shift", "score": 0.5, "numericValue": 0.25, "scoringOptions": { "p10": 0.1, "median": 0.25 } },
                "total-blocking-time": { "score": 1, "numericValue": 0, "scoringOptions": { "p10": 200, "median": 600 } },
                "render-blocking-insight": { "title": "Render-blocking requests", "description": "Slow.", "score": 0, "metricSavings": { "LCP": 1500 },
                    "details": { "type": "table", "items": [ { "url": "http://127.0.0.1:1/style.css" }, { "url": "https://cdn.test/x.css" } ] } },
                "cache-insight": { "title": "Cache", "score": 0, "metricSavings": { "LCP": 0 } },
                "image-alt": { "title": "No alt", "description": "Add it.", "score": 0,
                    "details": { "type": "table", "items": [ { "node": { "type": "node", "selector": "body > img", "snippet": "<img src=\"a.png\">", "explanation": "Fix any:\n  no alt" } } ] } },
                "button-name": { "score": 1 },
                "canonical": { "score": 1 }
            }
        });
        let (found, audits) = problems(&report, "http://127.0.0.1:1");
        let ids: Vec<&str> = found.iter().map(|p| p.audit.as_str()).collect();
        assert_eq!(
            ids,
            [
                "image-alt",
                "cumulative-layout-shift",
                "render-blocking-insight"
            ],
            "{found:#?}"
        );
        let alt = &found[0];
        assert!((alt.points["accessibility"] - 25.0).abs() < 1e-9, "{alt:?}");
        assert!((alt.points["seo"] - 25.0).abs() < 1e-9, "{alt:?}");
        assert_eq!(
            alt.places[0].message.as_deref(),
            Some("Fix any: no alt"),
            "{alt:?}"
        );
        assert!((found[1].total() - 12.5).abs() < 0.01, "{:?}", found[1]);
        assert!((found[2].total() - 10.0).abs() < 0.01, "{:?}", found[2]);
        let urls: Vec<&str> = found[2]
            .places
            .iter()
            .filter_map(|p| p.resource.as_deref())
            .collect();
        assert_eq!(urls, ["/style.css", "https://cdn.test/x.css"]);
        assert_eq!(audits["image-alt"].fix, "Add it.");
        assert!(!audits.contains_key("cache-insight"), "costs no points");
    }
}
