use std::collections::BTreeMap;
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::config::{CATEGORIES, FormFactor};
use super::runtime::Runtime;

pub(crate) const METRIC_AUDITS: [(&str, &str); 6] = [
    ("lcp", "largest-contentful-paint"),
    ("cls", "cumulative-layout-shift"),
    ("inp", "interaction-to-next-paint"),
    ("tbt", "total-blocking-time"),
    ("fcp", "first-contentful-paint"),
    ("si", "speed-index"),
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Resource {
    pub(crate) size: f64,
    pub(crate) count: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Measurement {
    pub(crate) scores: BTreeMap<String, f64>,
    pub(crate) metrics: BTreeMap<String, f64>,
    pub(crate) resources: BTreeMap<String, Resource>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Run {
    pub(crate) measurement: Measurement,
    pub(crate) lighthouse_version: Option<String>,
    pub(crate) warnings: Vec<String>,
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64()
}

fn resource_kind(network_type: &str) -> &'static str {
    match network_type {
        "Document" => "document",
        "Script" => "script",
        "Stylesheet" => "stylesheet",
        "Image" => "image",
        "Media" => "media",
        "Font" => "font",
        _ => "other",
    }
}

fn host(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
}

fn resources_from_network(report: &Value) -> BTreeMap<String, Resource> {
    let mut resources: BTreeMap<String, Resource> = BTreeMap::new();
    let Some(items) = report
        .pointer("/audits/network-requests/details/items")
        .and_then(Value::as_array)
    else {
        return resources;
    };
    let main = report
        .get("finalDisplayedUrl")
        .or_else(|| report.get("finalUrl"))
        .and_then(Value::as_str)
        .and_then(host);
    for item in items {
        let size = item.get("transferSize").and_then(number).unwrap_or(0.0);
        let kind = item
            .get("resourceType")
            .and_then(Value::as_str)
            .map_or("other", resource_kind);
        let third_party = item
            .get("url")
            .and_then(Value::as_str)
            .and_then(host)
            .is_some_and(|h| main.as_deref().is_some_and(|m| m != h));
        let mut kinds = vec!["total", kind];
        if third_party {
            kinds.push("third-party");
        }
        for key in kinds {
            let entry = resources.entry(key.to_owned()).or_default();
            entry.size += size;
            entry.count += 1.0;
        }
    }
    resources
}

pub(crate) fn parse_report(report: &Value) -> Result<Run> {
    if let Some(error) = report
        .pointer("/runtimeError/message")
        .and_then(Value::as_str)
    {
        bail!("Lighthouse could not load the page: {error}");
    }
    let mut measurement = Measurement::default();
    for category in CATEGORIES {
        if let Some(score) = report
            .pointer(&format!("/categories/{category}/score"))
            .and_then(number)
        {
            _ = measurement.scores.insert(category.to_owned(), score);
        }
    }
    if measurement.scores.is_empty() {
        bail!("the Lighthouse report has no category scores");
    }
    for (key, audit) in METRIC_AUDITS {
        if let Some(value) = report
            .pointer(&format!("/audits/{audit}/numericValue"))
            .and_then(number)
        {
            _ = measurement.metrics.insert(key.to_owned(), value);
        }
    }
    match report
        .pointer("/audits/resource-summary/details/items")
        .and_then(Value::as_array)
    {
        Some(items) if !items.is_empty() => {
            for item in items {
                let Some(kind) = item.get("resourceType").and_then(Value::as_str) else {
                    continue;
                };
                _ = measurement.resources.insert(
                    kind.to_owned(),
                    Resource {
                        size: item.get("transferSize").and_then(number).unwrap_or(0.0),
                        count: item.get("requestCount").and_then(number).unwrap_or(0.0),
                    },
                );
            }
        }
        _ => measurement.resources = resources_from_network(report),
    }
    Ok(Run {
        measurement,
        lighthouse_version: report
            .get("lighthouseVersion")
            .and_then(Value::as_str)
            .map(str::to_owned),
        warnings: report
            .get("runWarnings")
            .and_then(Value::as_array)
            .map_or_default(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            }),
    })
}

pub(crate) fn run_once(runtime: &Runtime, url: &str, form_factor: FormFactor) -> Result<Run> {
    let (program, prefix) = runtime
        .lighthouse
        .split_first()
        .ok_or_else(|| anyhow!("no Lighthouse command"))?;
    let mut command = Command::new(program);
    _ = command
        .args(prefix)
        .arg(url)
        .args([
            "--output=json",
            "--output-path=stdout",
            "--quiet",
            "--only-categories=performance,accessibility,best-practices,seo",
            "--chrome-flags=--headless=new --no-sandbox --disable-dev-shm-usage --disable-gpu",
        ])
        .env("CHROME_PATH", &runtime.chrome)
        .stdin(Stdio::null());
    match form_factor {
        FormFactor::Desktop => _ = command.arg("--preset=desktop"),
        FormFactor::Mobile => _ = command.arg("--form-factor=mobile"),
    }
    let output = command
        .output()
        .with_context(|| format!("cannot start Lighthouse ({})", runtime.lighthouse_label))?;
    if !output.status.success() {
        bail!(
            "Lighthouse failed on {url} ({}):\n{}",
            form_factor.name(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let report: Value = serde_json::from_slice(&output.stdout).with_context(|| {
        format!(
            "Lighthouse printed no JSON report for {url}:\n{}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
    })?;
    parse_report(&report)
}

pub(crate) fn median_of(values: &mut [f64]) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let middle = values.len().div_euclid(2);
    let upper = *values.get(middle)?;
    if values.len().is_multiple_of(2) {
        values
            .get(middle.wrapping_sub(1))
            .map(|lower| f64::midpoint(*lower, upper))
    } else {
        Some(upper)
    }
}

fn median_map<T>(
    runs: &[Measurement],
    pick: impl Fn(&Measurement) -> &BTreeMap<String, T>,
    value: impl Fn(&T) -> f64,
) -> BTreeMap<String, f64> {
    let mut keys: Vec<&String> = runs.iter().flat_map(|r| pick(r).keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter_map(|key| {
            let mut values: Vec<f64> = runs
                .iter()
                .filter_map(|run| pick(run).get(key).map(&value))
                .collect();
            median_of(&mut values).map(|median| (key.clone(), median))
        })
        .collect()
}

pub(crate) fn median(runs: &[Measurement]) -> Measurement {
    let sizes = median_map(runs, |r| &r.resources, |r| r.size);
    let counts = median_map(runs, |r| &r.resources, |r| r.count);
    Measurement {
        scores: median_map(runs, |r| &r.scores, |v| *v),
        metrics: median_map(runs, |r| &r.metrics, |v| *v),
        resources: sizes
            .into_iter()
            .map(|(key, size)| {
                let count = counts.get(&key).copied().unwrap_or(0.0);
                (key, Resource { size, count })
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Measurement, Resource, median, median_of, parse_report};

    #[test]
    fn parses_scores_metrics_and_resource_summary() {
        let report = json!({
            "lighthouseVersion": "13.9.0",
            "categories": { "performance": { "score": 0.91 }, "seo": { "score": 1 }, "accessibility": { "score": null } },
            "audits": {
                "largest-contentful-paint": { "numericValue": 1800.5 },
                "cumulative-layout-shift": { "numericValue": 0.02 },
                "resource-summary": { "details": { "items": [
                    { "resourceType": "script", "requestCount": 3, "transferSize": 12000 },
                    { "resourceType": "total", "requestCount": 9, "transferSize": 50000 }
                ] } }
            }
        });
        let run = parse_report(&report).unwrap();
        assert_eq!(run.lighthouse_version.as_deref(), Some("13.9.0"), "version");
        assert_eq!(run.measurement.scores["performance"], 0.91, "score");
        assert!(
            !run.measurement.scores.contains_key("accessibility"),
            "null"
        );
        assert_eq!(run.measurement.metrics["lcp"], 1800.5, "lcp");
        assert!(!run.measurement.metrics.contains_key("inp"), "inp");
        assert_eq!(
            run.measurement.resources["script"],
            Resource {
                size: 12000.0,
                count: 3.0
            },
            "script"
        );
    }

    #[test]
    fn falls_back_to_network_requests() {
        let report = json!({
            "finalDisplayedUrl": "https://site.test/",
            "categories": { "performance": { "score": 0.5 } },
            "audits": { "network-requests": { "details": { "items": [
                { "url": "https://site.test/", "resourceType": "Document", "transferSize": 1000 },
                { "url": "https://site.test/a.js", "resourceType": "Script", "transferSize": 300 },
                { "url": "https://cdn.other/b.js", "resourceType": "Script", "transferSize": 700 }
            ] } } }
        });
        let resources = parse_report(&report).unwrap().measurement.resources;
        assert_eq!(
            resources["total"],
            Resource {
                size: 2000.0,
                count: 3.0
            },
            "total"
        );
        assert_eq!(
            resources["script"],
            Resource {
                size: 1000.0,
                count: 2.0
            },
            "script"
        );
        assert_eq!(
            resources["third-party"],
            Resource {
                size: 700.0,
                count: 1.0
            },
            "3p"
        );
    }

    #[test]
    fn runtime_errors_fail() {
        let report =
            json!({ "runtimeError": { "code": "NO_FCP", "message": "The page did not paint" } });
        assert!(
            parse_report(&report)
                .unwrap_err()
                .to_string()
                .contains("did not paint"),
            "error"
        );
    }

    #[test]
    fn medians_per_key() {
        assert_eq!(median_of(&mut [3.0, 1.0, 2.0]), Some(2.0), "odd");
        assert_eq!(median_of(&mut [4.0, 1.0, 2.0, 3.0]), Some(2.5), "even");
        let runs: Vec<Measurement> = [0.7, 0.9, 0.8]
            .into_iter()
            .map(|score| {
                let mut m = Measurement::default();
                _ = m.scores.insert("performance".to_owned(), score);
                _ = m.metrics.insert("lcp".to_owned(), score * 1000.0);
                m
            })
            .collect();
        let middle = median(&runs);
        assert_eq!(middle.scores["performance"], 0.8, "score");
        assert_eq!(middle.metrics["lcp"], 800.0, "metric");
    }
}
