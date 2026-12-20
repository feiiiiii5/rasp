pub(crate) mod budget;
pub(crate) mod config;
pub(crate) mod lighthouse;
pub(crate) mod report;
pub(crate) mod runtime;
pub(crate) mod serve;
pub(crate) mod static_audit;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};
use clap::{Args, Subcommand, ValueEnum};

use self::budget::{Baseline, TargetResult, check_budgets, check_regressions};
use self::config::{ChromeSource, FormFactor, WebConfig};
use self::report::Report;
use self::runtime::Runtime;
use self::serve::StaticServer;
use crate::diagnostic::{Diagnostic, Severity};
use crate::style::Style;

#[derive(Debug, Subcommand)]
pub(crate) enum AuditCommand {
    #[command(
        about = "Run Lighthouse against URLs or a built static directory, check budgets and regressions, plus an offline static audit"
    )]
    Web(WebArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ReportFormat {
    Pretty,
    Json,
    Markdown,
    Html,
    Github,
}

#[derive(Debug, Args, Clone)]
pub(crate) struct WebArgs {
    #[arg(
        help = "URLs or a built static directory to serve and audit, defaults to urls and dir under [audit.web]"
    )]
    pub(crate) targets: Vec<String>,
    #[arg(
        long = "page",
        value_name = "PATH",
        help = "Page of a served directory to audit, repeatable (default /)"
    )]
    pub(crate) pages: Vec<String>,
    #[arg(
        long,
        help = "Lighthouse runs per page and form factor; the median counts"
    )]
    pub(crate) runs: Option<usize>,
    #[arg(
        long = "form-factor",
        value_enum,
        help = "Form factor to emulate, repeatable (default mobile and desktop)"
    )]
    pub(crate) form_factors: Vec<FormFactor>,
    #[arg(
        long,
        value_name = "auto|managed|system|PATH",
        help = "Chrome to drive: the system install, the pinned managed Chrome for Testing, or a path"
    )]
    pub(crate) chrome: Option<String>,
    #[arg(
        long,
        conflicts_with = "no_static",
        help = "Only run the offline static audit, skip Lighthouse"
    )]
    pub(crate) static_only: bool,
    #[arg(long, help = "Skip the offline static audit")]
    pub(crate) no_static: bool,
    #[arg(
        long,
        help = "Baseline file to compare against (default .rasp/audit/baseline.json)"
    )]
    pub(crate) baseline: Option<PathBuf>,
    #[arg(long, help = "Write the medians of this run as the new baseline")]
    pub(crate) update_baseline: bool,
    #[arg(
        long,
        value_enum,
        help = "Output format, defaults to pretty, or github inside GitHub Actions"
    )]
    pub(crate) format: Option<ReportFormat>,
    #[arg(
        long,
        value_name = "DIR",
        help = "Write report.json, report.md and report.html into DIR"
    )]
    pub(crate) report_dir: Option<PathBuf>,
    #[arg(long, help = "Path to a rasp.toml")]
    pub(crate) config: Option<PathBuf>,
}

pub(crate) fn command(command: AuditCommand) -> Result<ExitCode> {
    match command {
        AuditCommand::Web(args) => web(&args),
    }
}

#[derive(Debug)]
enum Target {
    Url(String),
    Dir(PathBuf),
}

fn is_url(text: &str) -> bool {
    text.starts_with("http://") || text.starts_with("https://")
}

fn targets(args: &WebArgs, web: &WebConfig, root: &Path, cwd: &Path) -> Result<Vec<Target>> {
    let from_cli = !args.targets.is_empty();
    let raw: Vec<(String, &Path)> = if from_cli {
        args.targets.iter().map(|t| (t.clone(), cwd)).collect()
    } else {
        web.urls
            .iter()
            .cloned()
            .chain(web.dir.iter().cloned())
            .map(|t| (t, root))
            .collect()
    };
    if raw.is_empty() {
        bail!(
            "nothing to audit; pass a URL or a built directory, or set urls or dir under [audit.web] in rasp.toml"
        );
    }
    raw.into_iter()
        .map(|(text, base)| {
            if is_url(&text) {
                return Ok(Target::Url(text));
            }
            if text.contains("://") {
                bail!("{text} is not an http(s) URL; rasp audits http and https URLs or a built directory");
            }
            let dir = base.join(&text);
            if !dir.is_dir() {
                bail!(
                    "{} is not a directory or an http(s) URL; build the site first or pass its URL",
                    dir.display()
                );
            }
            Ok(Target::Dir(dir.canonicalize().unwrap_or(dir)))
        })
        .collect()
}

fn chrome_source(args: &WebArgs, web: &WebConfig) -> ChromeSource {
    match args.chrome.as_deref() {
        None => web.chrome.clone(),
        Some("auto") => ChromeSource::Auto,
        Some("managed") => ChromeSource::Managed,
        Some("system") => ChromeSource::System,
        Some(path) => ChromeSource::Path(path.to_owned()),
    }
}

fn progress(text: &str) {
    let mut err = std::io::stderr().lock();
    drop(writeln!(err, "{text}"));
}

fn static_pass(targets: &[Target], root: &Path, web: &WebConfig) -> Result<Vec<Diagnostic>> {
    let mut found = Vec::new();
    for target in targets {
        match target {
            Target::Dir(dir) => {
                found.extend(static_audit::audit_dir(dir, root, &web.static_audit)?);
            }
            Target::Url(url) => {
                match crate::schema::fetch::download("the page", url, 16 * 1024 * 1024) {
                    Ok(bytes) => {
                        let source = String::from_utf8_lossy(&bytes);
                        found.extend(static_audit::audit_html(
                            url,
                            &source,
                            &web.static_audit,
                            &|_| None,
                        ));
                    }
                    Err(error) => progress(&format!(
                        "rasp audit: skipped the static audit of {url}: {error:#}"
                    )),
                }
            }
        }
    }
    Ok(found)
}

fn pages(args: &WebArgs, web: &WebConfig) -> Vec<String> {
    if !args.pages.is_empty() {
        return args.pages.clone();
    }
    if !web.pages.is_empty() {
        return web.pages.clone();
    }
    vec!["/".to_owned()]
}

fn lighthouse_pass(
    targets: &[Target],
    args: &WebArgs,
    web: &WebConfig,
    runtime: &Runtime,
) -> Result<Vec<TargetResult>> {
    let runs = args.runs.unwrap_or(web.runs).max(1);
    let form_factors = if args.form_factors.is_empty() {
        web.form_factors.clone()
    } else {
        args.form_factors.clone()
    };
    let mut results = Vec::new();
    for target in targets {
        let (server, list): (Option<StaticServer>, Vec<(String, String)>) = match target {
            Target::Url(url) => (None, vec![(url.clone(), url.clone())]),
            Target::Dir(dir) => {
                let server = StaticServer::start(dir)?;
                let list = pages(args, web)
                    .into_iter()
                    .map(|page| (page.clone(), server.url(&page)))
                    .collect();
                (Some(server), list)
            }
        };
        for (label, url) in list {
            for &form_factor in &form_factors {
                results.push(measure(runtime, &label, &url, form_factor, runs)?);
            }
        }
        drop(server);
    }
    Ok(results)
}

fn measure(
    runtime: &Runtime,
    label: &str,
    url: &str,
    form_factor: FormFactor,
    runs: usize,
) -> Result<TargetResult> {
    let mut measurements = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for run in 1..=runs {
        progress(&format!(
            "rasp audit: {label} [{}] run {run}/{runs}",
            form_factor.name()
        ));
        let outcome = lighthouse::run_once(runtime, url, form_factor)?;
        measurements.push(outcome.measurement);
        for warning in outcome.warnings {
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
    }
    Ok(TargetResult {
        target: label.to_owned(),
        url: url.to_owned(),
        form_factor,
        runs,
        median: lighthouse::median(&measurements),
        warnings,
    })
}

fn default_format() -> ReportFormat {
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        ReportFormat::Github
    } else {
        ReportFormat::Pretty
    }
}

fn write_reports(dir: &Path, report: &Report) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let mut json = Vec::new();
    report::json(&mut json, report)?;
    std::fs::write(dir.join("report.json"), json)?;
    std::fs::write(dir.join("report.md"), report::markdown(report))?;
    std::fs::write(dir.join("report.html"), report::html(report))?;
    Ok(())
}

fn job_summary(report: &Report) -> Result<()> {
    let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") else {
        return Ok(());
    };
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("cannot open {}", PathBuf::from(&path).display()))?;
    writeln!(file, "{}", report::markdown(report))?;
    Ok(())
}

fn web(args: &WebArgs) -> Result<ExitCode> {
    let cwd = std::env::current_dir()?;
    let loaded = crate::config::load(&cwd, args.config.as_deref())?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let web = loaded.config.audit.web;
    web.budgets.validate()?;
    let targets = targets(args, &web, &root, &cwd)?;
    let mut static_findings = if args.no_static || !web.static_audit.enabled {
        Vec::new()
    } else {
        static_pass(&targets, &root, &web)?
    };
    static_findings.sort_by(|a, b| (&a.path, a.line, &a.rule).cmp(&(&b.path, b.line, &b.rule)));
    let baseline_path = args
        .baseline
        .clone()
        .or_else(|| web.baseline.as_ref().map(|b| root.join(b)))
        .unwrap_or_else(|| root.join(".rasp").join("audit").join("baseline.json"));
    let named_baseline = args
        .baseline
        .as_ref()
        .map(|path| path.display().to_string())
        .or_else(|| web.baseline.clone());
    let mut report = Report {
        passed: true,
        lighthouse: None,
        chrome: None,
        runs: args.runs.unwrap_or(web.runs).max(1),
        results: Vec::new(),
        findings: Vec::new(),
        static_findings,
        baseline: None,
    };
    if !args.static_only {
        if let Some(named) = &named_baseline
            && !args.update_baseline
            && !baseline_path.exists()
        {
            bail!("baseline {named} does not exist; run with --update-baseline to create it");
        }
        let runtime = Runtime::prepare(&chrome_source(args, &web), &root)?;
        report.results = lighthouse_pass(&targets, args, &web, &runtime)?;
        report.lighthouse = Some(runtime.lighthouse_label);
        report.chrome = Some(runtime.chrome_label);
        let baseline = Baseline::load(&baseline_path)?;
        for result in &report.results {
            report.findings.extend(check_budgets(result, &web.budgets));
            if let Some(before) = baseline.as_ref().and_then(|b| b.entries.get(&result.key())) {
                report
                    .findings
                    .extend(check_regressions(result, before, web.regression));
            }
        }
        if baseline.is_some() {
            report.baseline = Some(display(&baseline_path, &root));
        }
        if args.update_baseline {
            Baseline::from_results(&report.results).save(&baseline_path)?;
            progress(&format!(
                "rasp audit: wrote the baseline to {}",
                display(&baseline_path, &root)
            ));
        }
    }
    report.passed = report.failures() == 0
        && !report
            .static_findings
            .iter()
            .any(|d| d.severity == Severity::Error);
    let mut out = std::io::stdout().lock();
    let audited = format!(
        "Audited {}",
        crate::style::plural(report.results.len(), "page")
    );
    match args.format.unwrap_or_else(default_format) {
        ReportFormat::Pretty => {
            report::pretty(&mut out, &report, Style::stdout())?;
            crate::footer::say(audited);
        }
        ReportFormat::Json => report::json(&mut out, &report)?,
        ReportFormat::Markdown => write!(out, "{}", report::markdown(&report))?,
        ReportFormat::Html => write!(out, "{}", report::html(&report))?,
        ReportFormat::Github => {
            report::github(&mut out, &report)?;
            report::pretty(&mut out, &report, Style { color: false })?;
        }
    }
    let report_dir = args
        .report_dir
        .clone()
        .or_else(|| web.output.as_ref().map(|o| root.join(o)));
    if let Some(dir) = report_dir {
        write_reports(&dir, &report)?;
    }
    job_summary(&report)?;
    Ok(if report.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn display(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}
