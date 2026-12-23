pub(crate) mod budget;
pub(crate) mod config;
mod discover;
mod environment;
mod hosts;
mod html;
mod judge;
pub(crate) mod lighthouse;
mod live;
mod locate;
mod markup;
mod merge;
pub(crate) mod pages;
mod post;
mod problem;
pub(crate) mod report;
mod run;
pub(crate) mod runtime;
mod secret;
pub(crate) mod serve;
mod sitemap;
pub(crate) mod static_audit;
mod store;
pub(crate) mod suggest;
mod summary;
mod worker;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use clap::{Args, Subcommand, ValueEnum};
use rayon::prelude::*;
use url::Url;

use self::budget::Baseline;
use self::config::{ChromeSource, FormFactor, SitemapSource, WebConfig};
use self::discover::{Folder, Found, Kindred, Request, Target, discover, relative};
use self::judge::PageLimits;
use self::lighthouse::Options;
use self::live::Headers;
use self::locate::Home;
use self::pages::{PathGlobs, Shard};
use self::run::{Job, Settings, progress};
use self::runtime::Runtime;
use self::serve::StaticServer;
use self::store::Store;
use self::summary::{Failure, Report};
use crate::diagnostic::Diagnostic;
use crate::style::{Style, plural};

const DEFAULT_JOBS: usize = 2;
const CORES_PER_JOB: usize = 2;

#[derive(Debug, Subcommand)]
pub(crate) enum AuditCommand {
    #[command(
        about = "Run Lighthouse against every page of a built folder or a site, check budgets and regressions, plus an offline static audit"
    )]
    Web(Box<WebArgs>),
    #[command(
        about = "Join the reports of rasp audit web --shard into one, and check the budgets of groups and the whole site"
    )]
    Merge(MergeArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ReportFormat {
    Pretty,
    Json,
    Markdown,
    Html,
    Github,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum PostTarget {
    Github,
}

#[derive(Debug, Args, Clone)]
pub(crate) struct OutputArgs {
    #[arg(
        long,
        help = "Baseline file to compare against (default .rasp/audit/baseline.json)"
    )]
    pub(crate) baseline: Option<PathBuf>,
    #[arg(long, help = "Write the medians of this run as the new baseline")]
    pub(crate) update_baseline: bool,
    #[arg(
        long,
        visible_alias = "output-format",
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
    #[arg(
        long,
        value_enum,
        help = "Also publish a check run, and a comment on the pull request, with the token in GITHUB_TOKEN"
    )]
    pub(crate) post: Option<PostTarget>,
    #[arg(long, help = "Path to a rasp.toml")]
    pub(crate) config: Option<PathBuf>,
}

#[derive(Debug, Args, Clone)]
pub(crate) struct MergeArgs {
    #[arg(
        required = true,
        value_name = "REPORT|DIR",
        help = "report.json files of all shards, or folders that hold them"
    )]
    pub(crate) reports: Vec<PathBuf>,
    #[command(flatten)]
    pub(crate) output: OutputArgs,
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
        help = "Audit only this page of the site, repeatable (default every page of a folder)"
    )]
    pub(crate) pages: Vec<String>,
    #[arg(
        long,
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "true",
        value_name = "PATH|URL|false",
        help = "Take the pages from the sitemap, found through robots.txt or given here; false takes every HTML file of a folder"
    )]
    pub(crate) sitemap: Option<String>,
    #[arg(
        long = "urls-from",
        value_name = "FILE",
        help = "File with more URLs or paths, one per line or as JSON, repeatable"
    )]
    pub(crate) urls_from: Vec<PathBuf>,
    #[arg(
        long,
        value_name = "GLOB",
        help = "Audit only pages whose path matches, repeatable"
    )]
    pub(crate) include: Vec<String>,
    #[arg(
        long,
        value_name = "GLOB",
        help = "Leave out pages whose path matches, repeatable"
    )]
    pub(crate) exclude: Vec<String>,
    #[arg(
        long,
        value_name = "N",
        help = "Audit N pages of each group of alike pages, such as /blog/*"
    )]
    pub(crate) sample: Option<NonZeroUsize>,
    #[arg(
        long,
        value_name = "INDEX/TOTAL",
        help = "Audit one part of the pages, such as 1/4; join the reports with rasp audit merge"
    )]
    pub(crate) shard: Option<Shard>,
    #[arg(
        long,
        short = 'j',
        value_name = "N",
        help = "Pages to audit at the same time (default 2, or 1 with fewer than 4 cores, because more lower the performance score)"
    )]
    pub(crate) jobs: Option<NonZeroUsize>,
    #[arg(
        long,
        value_name = "SECONDS",
        help = "Give up on one Lighthouse run after this time (default 120)"
    )]
    pub(crate) timeout: Option<std::num::NonZeroU64>,
    #[arg(
        long,
        help = "Audit pages again even when nothing they load has changed, and keep the new results"
    )]
    pub(crate) no_cache: bool,
    #[arg(
        long = "header-env",
        value_name = "NAME=VARIABLE",
        help = "Send the header NAME with the value of the environment variable VARIABLE to the origins of the URLs given here or in rasp.toml, and to no other server, repeatable"
    )]
    pub(crate) header_env: Vec<String>,
    #[arg(
        long,
        help = "Lighthouse runs per page and form factor; the median counts, and a page that fails on timing gets as many runs once more"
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
    #[command(flatten)]
    pub(crate) output: OutputArgs,
}

pub(crate) fn command(command: AuditCommand) -> Result<ExitCode> {
    match command {
        AuditCommand::Web(args) => web(&args),
        AuditCommand::Merge(args) => merged(&args),
    }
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
    if raw.is_empty() && (web.urls_from.is_empty() || !args.pages.is_empty()) {
        bail!(
            "nothing to audit; pass a URL or a built directory, or set urls or dir under [audit.web] in rasp.toml"
        );
    }
    raw.into_iter()
        .map(|(text, base)| {
            if text.starts_with("http://") || text.starts_with("https://") {
                let url = Url::parse(&text).with_context(|| format!("{text} is not a URL"))?;
                return Ok(Target::Url(url));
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

fn chrome_source(text: &str) -> ChromeSource {
    match text {
        "auto" => ChromeSource::Auto,
        "managed" => ChromeSource::Managed,
        "system" => ChromeSource::System,
        path => ChromeSource::Path(path.to_owned()),
    }
}

fn sitemap_source(text: &str, cwd: &Path) -> SitemapSource {
    match text {
        "true" => SitemapSource::Switch(true),
        "false" => SitemapSource::Switch(false),
        at if cwd.join(at).is_file() => {
            SitemapSource::At(cwd.join(at).to_string_lossy().into_owned())
        }
        at => SitemapSource::At(at.to_owned()),
    }
}

fn configured(args: &WebArgs, mut web: WebConfig, cwd: &Path) -> WebConfig {
    if let Some(text) = &args.sitemap {
        web.sitemap = Some(sitemap_source(text, cwd));
    }
    if !args.urls_from.is_empty() {
        web.urls_from = args
            .urls_from
            .iter()
            .map(|path| cwd.join(path).to_string_lossy().into_owned())
            .collect();
    }
    if !args.include.is_empty() {
        web.include.clone_from(&args.include);
    }
    if !args.exclude.is_empty() {
        web.exclude.clone_from(&args.exclude);
    }
    if !args.form_factors.is_empty() {
        web.form_factors.clone_from(&args.form_factors);
    }
    if let Some(chrome) = &args.chrome {
        web.chrome = chrome_source(chrome);
    }
    web.sample = args.sample.or(web.sample);
    web.jobs = args.jobs.or(web.jobs);
    web.timeout = args.timeout.unwrap_or(web.timeout);
    web.runs = args.runs.unwrap_or(web.runs).max(1);
    web
}

fn static_page(
    page: &pages::Page,
    web: &WebConfig,
    headers: &Headers,
    allowed: &PathGlobs,
) -> Result<Vec<Diagnostic>> {
    let url = Url::parse(&page.url)?;
    let (shown, bytes) = match live::page(&url, headers, 16 * 1024 * 1024, live::REQUEST_WITHIN) {
        Ok(read) => read,
        Err(error) => {
            let Some(live::AnotherSite { to, .. }) = error.downcast_ref() else {
                return Err(error);
            };
            return run::scored_another_page(&page.path, &page.url, to.as_str(), allowed)
                .map_or_else(|| Ok(Vec::new()), |reason| Err(anyhow!(reason)));
        }
    };
    if (live::another_page(&url, &shown) || live::another_query(&url, &shown))
        && let Some(reason) =
            run::scored_another_page(&page.path, &page.url, shown.as_str(), allowed)
    {
        bail!(reason);
    }
    let source = markup::decoded(&bytes);
    if let Some(next) = markup::redirect(&source, &shown)
        && live::another_page(&url, &next)
        && let Some(reason) =
            run::scored_another_page(&page.path, &page.url, next.as_str(), allowed)
    {
        bail!(reason);
    }
    let mut found = static_audit::audit_html(&page.url, &source, &web.static_audit, &|_| None);
    for diagnostic in &mut found {
        diagnostic.message = headers.redact(&diagnostic.message);
    }
    Ok(found)
}

fn static_pass(
    report: &mut Report,
    found: &Found,
    root: &Path,
    web: &WebConfig,
    headers: &Headers,
) -> Result<()> {
    let config = &web.static_audit;
    let allowed = PathGlobs::new(&web.allow_redirects, "allow-redirects")?;
    let mut all: Vec<Diagnostic> = found
        .mismatches
        .iter()
        .filter_map(|mismatch| {
            static_audit::finding(
                config,
                &mismatch.path,
                mismatch.rule,
                mismatch.line,
                mismatch.message.clone(),
            )
        })
        .collect();
    for (index, site) in found.sites.iter().enumerate() {
        if let Kindred::Folder(folder) = &site.place {
            let (pages, diagnostics) =
                static_audit::audit_dir(&folder.dir, &folder.mount, root, config)?;
            report.static_pages += pages;
            all.extend(diagnostics);
            continue;
        }
        let pages: Vec<&pages::Page> = found
            .pages
            .iter()
            .filter(|page| page.site == index)
            .collect();
        let read: Vec<Result<Vec<Diagnostic>>> = pages
            .par_iter()
            .map(|page| static_page(page, web, headers, &allowed))
            .collect();
        for (page, read) in pages.into_iter().zip(read) {
            match read {
                Ok(diagnostics) => {
                    report.static_pages += 1;
                    all.extend(diagnostics);
                }
                Err(error) => report.failed.push(Failure {
                    target: page.label.clone(),
                    url: page.url.clone(),
                    form_factor: None,
                    message: headers.redact(&format!("{error:#}")),
                }),
            }
        }
    }
    all.sort();
    report.static_findings = all;
    Ok(())
}

fn site_group(found: &Found, page: &pages::Page) -> String {
    found
        .sites
        .get(page.site)
        .filter(|_| found.sites.len() > 1)
        .map_or_else(
            || page.group.clone(),
            |site| format!("{}{}", site.shown, page.group),
        )
}

fn jobs(
    found: &Found,
    servers: &[Option<(StaticServer, Folder)>],
    web: &WebConfig,
    shard: Option<Shard>,
    limits: &PageLimits<'_>,
) -> Vec<Job> {
    let form_factors = |page: &pages::Page| {
        if page.form_factors.is_empty() {
            web.form_factors.clone()
        } else {
            page.form_factors.clone()
        }
    };
    let held = shard.map(|shard| (shard, pages::shards(&found.pages, shard.total)));
    found
        .pages
        .iter()
        .enumerate()
        .filter(|(position, _)| {
            held.as_ref()
                .is_none_or(|(shard, held)| held.get(*position) == Some(&shard.index))
        })
        .flat_map(|(_, page)| {
            let served = servers.get(page.site).and_then(Option::as_ref);
            let shown = found
                .sites
                .get(page.site)
                .map_or("", |site| site.shown.as_str());
            let folder = served.map(|(_, folder)| folder.clone());
            let mount = folder.as_ref().map_or("", |folder| folder.mount.as_str());
            let address = format!("{shown} {mount} {}", page.path);
            let group = site_group(found, page);
            let url = served.map_or_else(|| page.url.clone(), |(server, _)| server.url(&page.path));
            form_factors(page).into_iter().map(move |form_factor| Job {
                target: page.label.clone(),
                name: page.name.clone(),
                path: page.path.clone(),
                group: group.clone(),
                url: url.clone(),
                address: address.clone(),
                form_factor,
                folder: folder.clone(),
                limits: limits.of(page, form_factor),
            })
        })
        .collect()
}

fn plan_print(jobs: &[Job], runs: usize, runtime: &Runtime) -> String {
    let mut text = format!("{runs} {}\n", runtime.lighthouse_label);
    for job in jobs {
        text.push_str(&job.target);
        text.push(' ');
        text.push_str(job.form_factor.name());
        text.push('\n');
    }
    crate::output::hex(&<sha2::Sha256 as sha2::Digest>::digest(text.as_bytes()))
}

fn lighthouse_pass(
    report: &mut Report,
    found: &Found,
    args: &WebArgs,
    headers: &Headers,
    root: &Path,
    limits: &PageLimits<'_>,
) -> Result<()> {
    let web = limits.web;
    let runtime = Runtime::prepare(&web.chrome, root)?;
    let mut servers = Vec::new();
    for site in &found.sites {
        servers.push(match &site.place {
            Kindred::Folder(folder) => Some((
                StaticServer::start(&folder.dir, &folder.mount)?,
                folder.clone(),
            )),
            Kindred::Live { .. } => None,
        });
    }
    let store = Store::open(root, &runtime, web.runs);
    if args.shard.is_some() {
        report.plan = Some(plan_print(
            &jobs(found, &servers, web, None, limits),
            web.runs,
            &runtime,
        ));
    }
    let outcome = run::run(
        &jobs(found, &servers, web, args.shard, limits),
        &Settings {
            lighthouse: Options {
                runtime: &runtime,
                headers,
                timeout: Duration::from_secs(web.timeout.get()),
            },
            runs: web.runs,
            workers: web.jobs.map_or_else(default_jobs, NonZeroUsize::get),
            store: &store,
            fresh: args.no_cache,
            allow_redirects: &PathGlobs::new(&web.allow_redirects, "allow-redirects")?,
        },
    )?;
    if outcome.resumed > 0 {
        report.notes.push(format!(
            "{} from a run that was interrupted within the last 6 hours; --no-cache starts again",
            plural(outcome.resumed, "result")
        ));
    }
    report.problems = summary::shared(&outcome.results, &outcome.audits);
    let homes: BTreeMap<String, Home> = found
        .pages
        .iter()
        .filter_map(|page| {
            let (_, folder) = servers.get(page.site)?.as_ref()?;
            let home = Home {
                folder: folder.clone(),
                page: page.file.clone(),
            };
            Some((page.label.clone(), home))
        })
        .collect();
    locate::locate(&mut report.problems, &homes, root);
    report.results = outcome.results;
    report.failed.extend(outcome.failed);
    report.reused = outcome.reused;
    report.lighthouse = Some(runtime.lighthouse_label);
    report.chrome = Some(runtime.chrome_label);
    Ok(())
}

fn default_jobs() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |cores| cores.get().div_euclid(CORES_PER_JOB))
        .clamp(1, DEFAULT_JOBS)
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
    crate::write::replace(&dir.join("report.json"), json)?;
    crate::write::replace(&dir.join("report.md"), report::markdown(report))?;
    crate::write::replace(&dir.join("report.html"), report::html(report))?;
    Ok(())
}

struct Place {
    path: PathBuf,
    named: Option<String>,
}

fn baseline_place(output: &OutputArgs, web: &WebConfig, root: &Path) -> Result<Place> {
    let place = Place {
        path: output
            .baseline
            .clone()
            .or_else(|| web.baseline.as_ref().map(|b| root.join(b)))
            .unwrap_or_else(|| root.join(".rasp").join("audit").join("baseline.json")),
        named: output
            .baseline
            .as_ref()
            .map(|path| path.display().to_string())
            .or_else(|| web.baseline.clone()),
    };
    if let Some(named) = &place.named
        && !output.update_baseline
        && !place.path.exists()
    {
        bail!("baseline {named} does not exist; run with --update-baseline to create it");
    }
    Ok(place)
}

fn conclude(
    mut report: Report,
    output: &OutputArgs,
    web: &WebConfig,
    root: &Path,
    baseline: Option<&Path>,
) -> Result<ExitCode> {
    report.finish();
    let mut out = std::io::stdout().lock();
    match output.format.unwrap_or_else(default_format) {
        ReportFormat::Pretty => {
            report::pretty(&mut out, &report, Style::stdout())?;
            crate::footer::say(if report.lighthouse.is_some() {
                format!("Audited {}", plural(report.pages(), "page"))
            } else {
                format!(
                    "Ran the static audit on {}",
                    plural(report.static_pages, "page")
                )
            });
        }
        ReportFormat::Json => report::json(&mut out, &report)?,
        ReportFormat::Markdown => write!(out, "{}", report::markdown(&report))?,
        ReportFormat::Html => write!(out, "{}", report::html(&report))?,
        ReportFormat::Github => {
            report::github(&mut out, &report)?;
            let mut shown = Vec::new();
            report::pretty(&mut shown, &report, Style { color: false })?;
            write!(out, "{}", report::inert(&String::from_utf8_lossy(&shown)))?;
        }
    }
    drop(out);
    let report_dir = output
        .report_dir
        .clone()
        .or_else(|| web.output.as_ref().map(|o| root.join(o)));
    if let Some(dir) = report_dir {
        write_reports(&dir, &report)?;
    }
    crate::output::append_step_summary(&report::markdown(&report))?;
    if output.post.is_some() {
        post::github(&report, root);
    }
    if let Some(path) = baseline.filter(|_| output.update_baseline) {
        judge::save_baseline(&report, path)?;
        progress(&format!(
            "rasp audit: wrote the baseline to {}",
            relative(path, root)
        ));
    }
    Ok(if report.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn refuse_partial(args: &WebArgs) -> Result<()> {
    if args.shard.is_none() {
        return Ok(());
    }
    if args.output.update_baseline {
        bail!("one shard is not a baseline; pass --update-baseline to rasp audit merge");
    }
    if args.output.post.is_some() {
        bail!("one shard is not the whole report; pass --post to rasp audit merge");
    }
    Ok(())
}

fn web(args: &WebArgs) -> Result<ExitCode> {
    refuse_partial(args)?;
    let cwd = std::env::current_dir()?;
    let loaded = crate::config::load(&cwd, args.output.config.as_deref())?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let web = configured(args, loaded.config.audit.web, &cwd);
    web.validate()?;
    let headers = Headers::from_variables(&args.header_env, &|name| std::env::var(name).ok())?;
    let targets = targets(args, &web, &root, &cwd)?;
    let headers = headers.only_to(targets.iter().filter_map(|target| match target {
        Target::Url(url) => Some(url),
        Target::Dir(_) => None,
    }));
    let place = if args.static_only {
        None
    } else {
        Some(baseline_place(&args.output, &web, &root)?)
    };
    if args.static_only && !web.static_audit.enabled {
        bail!("--static-only has nothing to do, because [audit.web.static] is not enabled");
    }
    let mut found = discover(&Request {
        targets: &targets,
        only: &args.pages,
        web: &web,
        headers: &headers,
        root: &root,
    })
    .map_err(|error| anyhow!(headers.redact(&format!("{error:#}"))))?;
    for page in &mut found.pages {
        page.label = headers.redact(&page.label);
        page.group = headers.redact(&page.group);
    }
    let checks_folders = args.static_only
        && found
            .sites
            .iter()
            .any(|site| matches!(site.place, Kindred::Folder(_)));
    if found.pages.is_empty() && !checks_folders {
        bail!("no page is left to audit; check include and exclude, or whether the site is built");
    }
    let mut report = Report {
        runs: web.runs,
        sites: found.sites.iter().map(|site| site.shown.clone()).collect(),
        sitemaps: std::mem::take(&mut found.sitemaps),
        notes: std::mem::take(&mut found.notes),
        shard: args.shard,
        ..Report::default()
    };
    if !args.no_static
        && web.static_audit.enabled
        && args.shard.is_none_or(|shard| shard.index == 1)
    {
        static_pass(&mut report, &found, &root, &web, &headers)?;
    }
    report.left_out = std::mem::take(&mut found.left_out);
    if let Some(place) = &place {
        let baseline = Baseline::load(&place.path)?;
        let limits = PageLimits::new(&web, baseline.as_ref())?;
        lighthouse_pass(&mut report, &found, args, &headers, &root, &limits)?;
        judge::pages(&mut report, &found.pages, &limits);
        if args.shard.is_none() {
            judge::whole(&mut report, &web, baseline.as_ref())?;
        }
        report.baseline = baseline.map(|_| relative(&place.path, &root));
    }
    if !headers.is_empty() {
        report.redact(&|text| headers.redact(text));
    }
    conclude(
        report,
        &args.output,
        &web,
        &root,
        place.as_ref().map(|place| place.path.as_path()),
    )
}

fn merged(args: &MergeArgs) -> Result<ExitCode> {
    let cwd = std::env::current_dir()?;
    let loaded = crate::config::load(&cwd, args.output.config.as_deref())?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let web = loaded.config.audit.web;
    web.validate()?;
    let place = baseline_place(&args.output, &web, &root)?;
    let mut report = merge::merge(merge::read(&args.reports)?)?;
    let baseline = Baseline::load(&place.path)?;
    judge::whole(&mut report, &web, baseline.as_ref())?;
    report.baseline = baseline.map(|_| relative(&place.path, &root));
    conclude(report, &args.output, &web, &root, Some(&place.path))
}
