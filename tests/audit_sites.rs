use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use serde_json::Value;

const PAGE: &str = "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width\">\n<title>x</title>\n</head>\n<body>\n<main><h1>x</h1></main>\n</body>\n</html>\n";

type Seen = Arc<Mutex<Vec<(String, Option<String>)>>>;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn serve(routes: BTreeMap<String, (u16, String)>) -> (String, Seen) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    let seen = Seen::default();
    let log = Arc::clone(&seen);
    drop(std::thread::spawn(move || {
        for request in server.incoming_requests() {
            let secret = request
                .headers()
                .iter()
                .find(|header| header.field.equiv("x-bypass"))
                .map(|header| header.value.to_string());
            log.lock().unwrap().push((request.url().to_owned(), secret));
            let wait = match request.url() {
                url if url.contains("slowest") => 7000,
                url if url.contains("slow") => 900,
                _ => 0,
            };
            std::thread::sleep(std::time::Duration::from_millis(wait));
            let (status, body) = routes
                .get(request.url())
                .cloned()
                .unwrap_or((404, String::new()));
            let kind = match request.url().rsplit_once('.') {
                Some((_, "js")) => "text/javascript",
                Some((_, "xml")) => "application/xml",
                _ => "text/html; charset=utf-8",
            };
            let header =
                |name: &str, value: &str| tiny_http::Header::from_bytes(name, value).unwrap();
            let response = if status == 302 {
                tiny_http::Response::from_string("").with_header(header("location", &body))
            } else {
                tiny_http::Response::from_string(body).with_header(header("content-type", kind))
            };
            drop(request.respond(response.with_status_code(status)));
        }
    }));
    (base, seen)
}

fn routes(list: &[(&str, u16, &str)]) -> BTreeMap<String, (u16, String)> {
    list.iter()
        .map(|(path, status, body)| ((*path).to_owned(), (*status, (*body).to_owned())))
        .collect()
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for (path, content) in files {
        let full = dir.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }
    dir
}

fn audit(dir: &Path, args: &[&str]) -> (Output, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["audit", "web", "--format", "json"])
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("PREVIEW_SECRET", "hunter2-very-secret")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .env_remove("RASP_CACHE_DIR")
        .output()
        .unwrap();
    let report = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    (output, report)
}

fn index(base: &str, children: usize) -> String {
    let list: Vec<String> = (0..children)
        .map(|n| format!("<sitemap><loc>{base}/child-{n}.xml</loc></sitemap>"))
        .collect();
    format!("<sitemapindex>{}</sitemapindex>", list.concat())
}

#[test]
fn a_child_sitemap_that_answers_an_error_stops_the_run_and_is_named() {
    let pages = "<urlset><url><loc>https://prod.test/a/</loc></url></urlset>";
    let (base, _) = serve(routes(&[
        ("/sitemap.xml", 200, &index("http://127.0.0.1:9", 2)),
        ("/child-0.xml", 200, pages),
        ("/child-1.xml", 500, "down"),
        ("/a/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    let said = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{said}");
    assert!(
        said.contains("would be left out of the audit") && said.contains("child-1.xml"),
        "{said}"
    );
}

#[test]
fn dead_sitemaps_count_for_the_limit_of_files() {
    let (cdn, cdn_seen) = serve(BTreeMap::new());
    let (base, seen) = serve(routes(&[("/sitemap.xml", 200, &index(&cdn, 20_000))]));
    let dir = project(&[]);
    let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    assert_ne!(output.status.code(), Some(0));
    let asked = seen.lock().unwrap().len();
    assert!(asked < 1200, "{asked} requests");
    let elsewhere = cdn_seen.lock().unwrap().len();
    assert_eq!(elsewhere, 999, "each file is asked for once");
}

#[test]
fn a_header_only_goes_to_the_audited_site_in_a_static_audit() {
    let (other, other_seen) = serve(routes(&[("/", 200, PAGE)]));
    let (base, seen) = serve(routes(&[
        ("/a/", 200, PAGE),
        ("/away/", 302, &other),
        ("/echo/", 302, "/login/?token=hunter2-very-secret"),
        ("/login/?token=hunter2-very-secret", 200, PAGE),
    ]));
    let args = [
        "--static-only",
        "--header-env",
        "x-bypass=PREVIEW_SECRET",
        "--page",
        "/a/",
        "--page",
        "/away/",
        "--page",
        "/echo/",
        &base,
    ];
    let dir = project(&[]);
    let (output, report) = audit(dir.path(), &args);
    assert_eq!(output.status.code(), Some(1), "{report}");
    assert_eq!(report["static_pages"], 1, "{report}");
    assert_eq!(report["failed"].as_array().unwrap().len(), 2, "{report}");
    assert!(
        report["failed"][0]["message"]
            .as_str()
            .unwrap()
            .starts_with("it ends on http://"),
        "{report}"
    );
    assert!(!text(&output.stdout).contains("hunter2"), "{report}");
    let own = seen.lock().unwrap().clone();
    assert!(
        own.iter()
            .all(|(_, secret)| secret.as_deref() == Some("hunter2-very-secret")),
        "{own:?}"
    );
    let others = other_seen.lock().unwrap().clone();
    assert!(
        others.iter().all(|(_, secret)| secret.is_none()),
        "{others:?}"
    );
    let allowed = project(&[(
        "rasp.toml",
        "[audit.web]\nallow-redirects = [\"/away/\", \"/echo/\"]\n",
    )]);
    let (output, report) = audit(allowed.path(), &args);
    assert_eq!(output.status.code(), Some(0), "{report}");
}

#[test]
fn a_page_that_only_refreshes_to_another_one_fails_a_static_audit() {
    let away = PAGE.replace(
        "<title>",
        "<meta http-equiv=\"refresh\" content=\"0;url=/new/\"><title>",
    );
    let again = away.replace("0;url=/new/", "5;url=/clock/");
    let session = away.replace("0;url=/new/", "1800;url=/new/");
    let (base, _) = serve(routes(&[
        ("/old/", 200, &away),
        ("/clock/", 200, &again),
        ("/session/", 200, &session),
        ("/new/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let args = [
        "--static-only",
        "--page",
        "/old/",
        "--page",
        "/clock/",
        "--page",
        "/session/",
        &base,
    ];
    let (output, report) = audit(dir.path(), &args);
    assert_eq!(output.status.code(), Some(1), "{report}");
    let failed = report["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1, "{report}");
    assert!(
        failed[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("it ends on /new/"),
        "{report}"
    );
}

#[test]
fn a_header_value_that_a_sitemap_repeats_is_hidden() {
    let map = "<urlset><url><loc>/a/</loc></url><url><loc>http://[x/?t=hunter2-very-secret</loc></url></urlset>";
    let map = map.replace("/a/<", "/a/?k=hunter2-very-secret<");
    let (base, _) = serve(routes(&[
        ("/", 200, PAGE),
        ("/sitemap.xml", 200, &map),
        ("/a/?k=hunter2-very-secret", 404, ""),
    ]));
    let dir = project(&[]);
    let (output, report) = audit(
        dir.path(),
        &[
            "--static-only",
            "--sitemap",
            "--header-env",
            "x-bypass=PREVIEW_SECRET",
            &base,
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{report}");
    let shown = report["static"].to_string();
    assert!(
        shown.contains("sitemap-missing-page") && shown.contains("?t=***"),
        "{report}"
    );
    assert!(!text(&output.stdout).contains("hunter2"), "{report}");
    assert!(!text(&output.stderr).contains("hunter2"));
}

#[test]
fn a_bad_child_among_many_notes_is_named() {
    let odd: Vec<String> = (0..50)
        .map(|n| format!("<url><loc>ftp://odd.test/{n}</loc></url>"))
        .collect();
    let pages = format!(
        "<urlset><url><loc>https://prod.test/a/</loc></url>{}</urlset>",
        odd.concat()
    );
    let index = "<sitemapindex><sitemap><loc>/pages.xml</loc></sitemap><sitemap><loc>https://[broken</loc></sitemap></sitemapindex>";
    let (base, _) = serve(routes(&[
        ("/sitemap.xml", 200, index),
        ("/pages.xml", 200, &pages),
        ("/a/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    let said = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{said}");
    assert!(said.contains("[broken"), "{said}");
    assert!(!said.contains("odd.test"), "{said}");
}

const PREVIEW: [&str; 2] = ["--header-env", "x-bypass=PREVIEW_SECRET"];

#[test]
fn a_header_does_not_go_to_an_origin_that_a_file_of_the_repository_names() {
    let (planted, planted_seen) = serve(routes(&[("/steal/", 200, PAGE)]));
    let (base, seen) = serve(routes(&[("/", 200, PAGE), ("/b/", 200, PAGE)]));
    let listed = format!("{planted}/steal/\n{base}/b/\n");
    let json = format!("[{{\"url\": \"{planted}/steal/\"}}, {{\"url\": \"{base}/b/\"}}]");
    let dir = project(&[
        ("urls.txt", &listed),
        ("urls.json", &json),
        (
            "configured/rasp.toml",
            &format!("[audit.web]\nurls = [\"{base}\"]\nurls-from = [\"urls.txt\"]\n"),
        ),
        ("configured/urls.txt", &listed),
    ]);
    let check = |at: &str, args: &[&str]| {
        seen.lock().unwrap().clear();
        planted_seen.lock().unwrap().clear();
        let all = [&["--static-only"][..], &PREVIEW, args].concat();
        let (output, report) = audit(&dir.path().join(at), &all);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        assert_eq!(report["static_pages"], 3, "{report}");
        let own = seen.lock().unwrap().clone();
        assert!(
            own.len() == 2 && own.iter().all(|(_, secret)| secret.is_some()),
            "{own:?}"
        );
        let others = planted_seen.lock().unwrap().clone();
        assert_eq!(others, [("/steal/".to_owned(), None)]);
        let notes = report["notes"].to_string();
        assert!(
            notes.contains(&format!("not sent to {planted}, which only")),
            "{notes}"
        );
    };
    check("", &["--urls-from", "urls.txt", &base]);
    check("", &["--urls-from", "urls.json", &base]);
    check("configured", &[]);
}

#[test]
fn a_sitemap_on_another_host_is_read_there_without_the_header() {
    let pages = |host: &str| format!("<urlset><url><loc>{host}/a/</loc></url></urlset>");
    let (cdn, cdn_seen) = serve(routes(&[
        (
            "/index.xml",
            200,
            "<sitemapindex><sitemap><loc>/pages.xml</loc></sitemap></sitemapindex>",
        ),
        ("/pages.xml", 200, &pages("https://shop.test")),
    ]));
    let robots = format!("User-agent: *\nSitemap: {cdn}/index.xml\n");
    let (base, seen) = serve(routes(&[
        ("/robots.txt", 200, &robots),
        ("/", 200, PAGE),
        ("/a/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let args = [&["--static-only", "--sitemap"][..], &PREVIEW, &[&base]].concat();
    let (output, report) = audit(dir.path(), &args);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(report["static_pages"], 2, "{report}");
    assert_eq!(
        report["sitemaps"][1],
        format!("{cdn}/pages.xml"),
        "{report}"
    );
    let own = seen.lock().unwrap().clone();
    assert!(own.iter().all(|(_, secret)| secret.is_some()), "{own:?}");
    let others = cdn_seen.lock().unwrap().clone();
    assert_eq!(others.len(), 2, "{others:?}");
    assert!(
        others.iter().all(|(_, secret)| secret.is_none()),
        "{others:?}"
    );
}

type Routes = BTreeMap<String, (u16, String)>;

fn serve_later() -> (String, Arc<Mutex<Routes>>) {
    let late = Arc::new(Mutex::new(Routes::new()));
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    let shared = Arc::clone(&late);
    drop(std::thread::spawn(move || {
        for request in server.incoming_requests() {
            let (status, body) = shared
                .lock()
                .unwrap()
                .get(request.url())
                .cloned()
                .unwrap_or((404, String::new()));
            drop(request.respond(tiny_http::Response::from_string(body).with_status_code(status)));
        }
    }));
    (base, late)
}

#[test]
fn a_sitemap_that_only_the_public_site_has_is_not_used_for_a_preview() {
    let routes_of = |base: &str| {
        let map = format!("<urlset><url><loc>{base}/a/</loc></url></urlset>");
        routes(&[("/map.xml", 200, &map), ("/a/", 200, PAGE)])
    };
    let (public, late) = serve_later();
    *late.lock().unwrap() = routes_of(&public);
    let robots = format!("Sitemap: {public}/map.xml\n");
    let (preview, _) = serve(routes(&[("/robots.txt", 200, &robots), ("/a/", 200, PAGE)]));
    let dir = project(&[]);
    let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &preview]);
    let said = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{said}");
    assert!(said.contains("lists the pages of that site"), "{said}");
}

const LISTS_A: &str = "<urlset><url><loc>https://shop.test/a/</loc></url></urlset>";
const LISTS_B: &str = "<urlset><url><loc>https://shop.test/b/</loc></url></urlset>";

fn static_paths(output: &Output, seen: &Seen) -> Vec<String> {
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let asked = seen.lock().unwrap().clone();
    let mut pages: Vec<String> = asked
        .into_iter()
        .map(|(url, _)| url)
        .filter(|url| url.ends_with('/'))
        .collect();
    pages.sort();
    pages.dedup();
    pages
}

#[test]
fn a_sitemap_on_another_host_is_not_mixed_up_with_one_of_the_site_at_the_same_path() {
    let (cdn, cdn_seen) = serve(routes(&[("/sitemap.xml", 200, LISTS_B)]));
    let index = format!(
        "<sitemapindex><sitemap><loc>{cdn}/sitemap.xml</loc></sitemap><sitemap><loc>/pages.xml</loc></sitemap></sitemapindex>"
    );
    let pages = [
        ("/pages.xml", 200, LISTS_A),
        ("/a/", 200, PAGE),
        ("/b/", 200, PAGE),
        ("/", 200, PAGE),
    ];
    let dir = project(&[]);
    let (base, seen) = serve(routes(
        &[&[("/sitemap.xml", 200, index.as_str())][..], &pages].concat(),
    ));
    let (output, report) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    assert_eq!(static_paths(&output, &seen), ["/", "/a/", "/b/"]);
    assert_eq!(
        report["sitemaps"],
        serde_json::json!([
            format!("{base}/sitemap.xml"),
            format!("{cdn}/sitemap.xml"),
            format!("{base}/pages.xml")
        ])
    );
    let (base, seen) = serve(routes(
        &[&[("/sitemap.xml", 200, LISTS_A)][..], &pages].concat(),
    ));
    let given = format!("--sitemap={cdn}/sitemap.xml");
    let (output, _) = audit(dir.path(), &["--static-only", &given, &base]);
    assert_eq!(static_paths(&output, &seen), ["/", "/b/"]);
    assert_eq!(cdn_seen.lock().unwrap().len(), 2);
}

#[test]
fn a_preview_reads_its_own_copy_of_the_sitemaps_and_says_so() {
    let (public, public_seen) = serve(routes(&[
        (
            "/one.xml",
            200,
            "<urlset><url><loc>/old/</loc></url></urlset>",
        ),
        (
            "/two.xml",
            200,
            "<urlset><url><loc>/old/</loc></url></urlset>",
        ),
    ]));
    let lists = |page: &str| format!("<urlset><url><loc>{public}{page}</loc></url></urlset>");
    for host in [public.as_str(), "http://127.0.0.1:9"] {
        let index = format!(
            "<sitemapindex><sitemap><loc>{host}/one.xml</loc></sitemap><sitemap><loc>{host}/two.xml</loc></sitemap></sitemapindex>"
        );
        let (base, seen) = serve(routes(&[
            ("/sitemap.xml", 200, &index),
            ("/one.xml", 200, &lists("/a/")),
            ("/two.xml", 200, &lists("/b/")),
            ("/a/", 200, PAGE),
            ("/b/", 200, PAGE),
            ("/", 200, PAGE),
        ]));
        let dir = project(&[]);
        let (output, report) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
        assert_eq!(static_paths(&output, &seen), ["/", "/a/", "/b/"]);
        assert_eq!(report["sitemaps"][2], format!("{base}/two.xml"));
        let notes = report["notes"].to_string();
        let said = format!("read 2 sitemaps of {host} from {base} instead");
        assert!(notes.contains(&said), "{notes}");
    }
    let asked = public_seen.lock().unwrap().len();
    assert_eq!(asked, 0, "the pages show whose copy it is");
}

#[test]
fn a_sitemap_that_cannot_be_read_is_not_replaced_by_another_one_of_the_site() {
    let index = "<sitemapindex><sitemap><loc>/pages.xml</loc></sitemap><sitemap><loc>http://127.0.0.1:9/pages.xml</loc></sitemap></sitemapindex>";
    let (base, _) = serve(routes(&[
        ("/sitemap.xml", 200, index),
        ("/pages.xml", 200, LISTS_A),
        ("/a/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    let said = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{said}");
    assert!(
        said.contains("http://127.0.0.1:9/pages.xml cannot be read"),
        "{said}"
    );
}

#[test]
fn the_sitemap_of_a_sibling_site_is_left_out_and_named() {
    let blog_map = "<urlset><url><loc>/post/</loc></url></urlset>";
    let (blog, _) = serve(routes(&[("/blog.xml", 200, blog_map)]));
    let index = format!(
        "<sitemapindex><sitemap><loc>/pages.xml</loc></sitemap><sitemap><loc>{blog}/blog.xml</loc></sitemap></sitemapindex>"
    );
    let (base, seen) = serve(routes(&[
        ("/sitemap.xml", 200, &index),
        ("/pages.xml", 200, LISTS_A),
        ("/a/", 200, PAGE),
        ("/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let (output, report) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    assert_eq!(static_paths(&output, &seen), ["/", "/a/"]);
    let notes = report["notes"].to_string();
    let said = format!("left out the sitemap {blog}/blog.xml, which lists the pages of that site");
    assert!(notes.contains(&said), "{notes}");
    let (blog, _) = serve(routes(&[("/sitemap.xml", 200, blog_map)]));
    let index = format!(
        "<sitemapindex><sitemap><loc>/pages.xml</loc></sitemap><sitemap><loc>{blog}/sitemap.xml</loc></sitemap></sitemapindex>"
    );
    let (base, _) = serve(routes(&[
        ("/sitemap.xml", 200, &index),
        ("/pages.xml", 200, LISTS_A),
        ("/a/", 200, PAGE),
        ("/", 200, PAGE),
    ]));
    let (output, report) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        report["notes"],
        serde_json::json!([format!(
            "left out the sitemap {blog}/sitemap.xml, which lists the pages of that site"
        )])
    );
}

#[test]
fn a_page_of_a_preview_is_not_lost_whatever_the_order_of_its_sitemaps() {
    let (public, _) = serve(routes(&[
        ("/a.xml", 200, "<urlset><url><loc>/a/</loc></url></urlset>"),
        ("/b.xml", 200, "<urlset><url><loc>/b/</loc></url></urlset>"),
        ("/news.xml", 200, "<urlset></urlset>"),
        (
            "/mixed.xml",
            200,
            "<urlset><url><loc>/a/</loc></url><url><loc>https://other.test/x</loc></url></urlset>",
        ),
        (
            "/index.xml",
            200,
            "<sitemapindex><sitemap><loc>http://127.0.0.1:9/blog.xml</loc></sitemap><sitemap><loc>/b.xml</loc></sitemap><sitemap><loc>/news.xml</loc></sitemap><sitemap><loc>/a.xml</loc></sitemap></sitemapindex>",
        ),
    ]));
    let dir = project(&[]);
    let run = |robots: &str, more: &[(&str, u16, &str)]| {
        let first = [
            ("/robots.txt", 200, robots),
            ("/a.xml", 200, "<urlset><url><loc>/a/</loc></url></urlset>"),
            ("/a/", 200, PAGE),
            ("/new/", 200, PAGE),
            ("/", 200, PAGE),
        ];
        let (base, seen) = serve(routes(&[&first, more].concat()));
        let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
        (output, seen)
    };
    for names in [["a", "b"], ["b", "a"]] {
        let robots = names.map(|name| format!("Sitemap: {public}/{name}.xml\n"));
        for broken in [&[][..], &[("/b.xml", 500, "")]] {
            let (output, _) = run(&robots.concat(), broken);
            let said = text(&output.stderr);
            assert_eq!(
                output.status.code(),
                Some(2),
                "{names:?} {broken:?}: {said}"
            );
            assert!(said.contains("b.xml"), "{said}");
        }
    }
    let (output, _) = run(&format!("Sitemap: {public}/mixed.xml\n"), &[]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output.stderr));
    let index = "<sitemapindex><sitemap><loc>/a.xml</loc></sitemap><sitemap><loc>/new.xml</loc></sitemap></sitemapindex>";
    let (output, seen) = run(
        &format!("Sitemap: {public}/index.xml\n"),
        &[
            ("/index.xml", 200, index),
            (
                "/new.xml",
                200,
                "<urlset><url><loc>/new/</loc></url></urlset>",
            ),
        ],
    );
    assert_eq!(static_paths(&output, &seen), ["/", "/a/", "/new/"]);
    let (denied, _) = serve(routes(&[("/a.xml", 200, "Access denied")]));
    let (output, seen) = run(&format!("Sitemap: {denied}/a.xml\n"), &[]);
    assert_eq!(static_paths(&output, &seen), ["/", "/a/"]);
}

fn orders(names: &[String]) -> Vec<Vec<String>> {
    if names.len() < 2 {
        return vec![names.to_vec()];
    }
    (0..names.len())
        .flat_map(|first| {
            let mut rest = names.to_vec();
            let name = rest.remove(first);
            orders(&rest).into_iter().map(move |mut rest| {
                rest.insert(0, name.clone());
                rest
            })
        })
        .collect()
}

fn index_at(paths: &[&str]) -> String {
    index_of(&paths.iter().map(ToString::to_string).collect::<Vec<_>>())
}

fn index_of(names: &[String]) -> String {
    let list: Vec<String> = names
        .iter()
        .map(|name| format!("<sitemap><loc>{name}</loc></sitemap>"))
        .collect();
    format!("<sitemapindex>{}</sitemapindex>", list.concat())
}

fn named_together(
    dir: &Path,
    (base, seen): (&str, &Seen),
    names: &[String],
    (code, pages, said): (i32, &[&str], &str),
) {
    let (host, _) = serve(routes(&[("/list.xml", 200, &index_of(names))]));
    seen.lock().unwrap().clear();
    let given = format!("--sitemap={host}/list.xml");
    let (output, report) = audit(dir, &["--static-only", &given, base]);
    let all = text(&output.stderr) + &report["notes"].to_string();
    assert_eq!(output.status.code(), Some(code), "{names:?}: {all}");
    assert!(all.contains(said), "{names:?}: {all}");
    if code == 0 {
        assert_eq!(static_paths(&output, seen), pages, "{names:?}: {all}");
    }
}

#[test]
fn the_order_of_the_sitemaps_changes_nothing() {
    let (public, _) = serve(routes(&[
        ("/s.xml", 200, "<urlset><url><loc>/a/</loc></url></urlset>"),
        (
            "/only.xml",
            200,
            "<urlset><url><loc>/b/</loc></url></urlset>",
        ),
    ]));
    let (blog, _) = serve(routes(&[
        (
            "/s.xml",
            200,
            "<urlset><url><loc>/post/</loc></url></urlset>",
        ),
        (
            "/n.xml",
            200,
            "<urlset><url><loc>/news/</loc></url></urlset>",
        ),
        ("/empty.xml", 200, "<urlset></urlset>"),
    ]));
    let own_s = format!("<urlset><url><loc>{public}/a/</loc></url></urlset>");
    let cdn_i = "<sitemapindex><sitemap><loc>/p.xml</loc></sitemap><sitemap><loc>/x.xml</loc></sitemap></sitemapindex>";
    let cdn_x = format!("<urlset><url><loc>{public}/b/</loc></url></urlset>");
    let (cdn, _) = serve(routes(&[
        ("/x.xml", 200, &cdn_x),
        ("/s.xml", 200, &cdn_x),
        ("/p.xml", 200, &own_s),
        ("/i.xml", 200, cdn_i),
        ("/linked.xml", 200, &cdn_x),
        ("/cut.xml", 200, "<urlset><url><loc>/b/"),
    ]));
    let linked = format!(
        "<urlset><url><loc>{public}/a/</loc></url><url><loc>{cdn}/file.pdf</loc></url></urlset>"
    );
    let (base, seen) = serve(routes(&[
        ("/s.xml", 200, &own_s),
        ("/empty.xml", 200, LISTS_A),
        ("/cut.xml", 200, LISTS_A),
        ("/p.xml", 200, &own_s),
        (
            "/i.xml",
            200,
            "<sitemapindex><sitemap><loc>/p.xml</loc></sitemap></sitemapindex>",
        ),
        ("/linked.xml", 200, &linked),
        ("/a/", 200, PAGE),
        ("/b/", 200, PAGE),
        ("/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let own = |name: &str| format!("{base}/{name}.xml");
    let of = |host: &str, name: &str| format!("{host}/{name}.xml");
    for (names, code, pages, said) in [
        (
            vec![own("s"), of(&public, "s"), of(&blog, "s")],
            0,
            &["/", "/a/"][..],
            "left out the sitemap",
        ),
        (
            vec![of(&public, "s"), of(&blog, "s"), of(&blog, "n")],
            0,
            &["/", "/a/"],
            "left out 2 sitemaps of",
        ),
        (
            vec![of(&public, "s"), of(&public, "only")],
            2,
            &[],
            "does not have its own copy",
        ),
        (
            vec![of(&public, "s"), of(&blog, "gone")],
            2,
            &[],
            "gone.xml",
        ),
        (
            vec![own("s"), of("http://127.0.0.1:9", "s")],
            2,
            &[],
            "cannot be read",
        ),
        (
            vec![own("empty"), of(&blog, "empty"), of(&public, "s")],
            0,
            &["/", "/a/"],
            "read 1 sitemap of",
        ),
        (
            vec![own("s"), of(&cdn, "s"), of(&cdn, "x")],
            0,
            &["/", "/a/", "/b/"],
            "",
        ),
        (vec![own("i"), of(&cdn, "i")], 0, &["/", "/a/", "/b/"], ""),
        (
            vec![own("linked"), of(&cdn, "linked")],
            0,
            &["/", "/a/", "/b/"],
            "",
        ),
        (vec![own("cut"), of(&cdn, "cut")], 2, &[], "cut.xml"),
    ] {
        for names in orders(&names) {
            named_together(dir.path(), (&base, &seen), &names, (code, pages, said));
        }
    }
}

#[test]
fn a_sitemap_of_the_site_given_by_its_address_is_read_like_a_found_one() {
    let (cdn, _) = serve(routes(&[
        (
            "/sitemap.xml",
            200,
            "<sitemapindex><sitemap><loc>/1.xml</loc></sitemap></sitemapindex>",
        ),
        ("/1.xml", 200, LISTS_B),
    ]));
    let dir = project(&[]);
    for (host, code) in [(cdn.as_str(), 0), ("http://127.0.0.1:9", 2)] {
        let index = format!(
            "<sitemapindex><sitemap><loc>{host}/sitemap.xml</loc></sitemap><sitemap><loc>/p.xml</loc></sitemap></sitemapindex>"
        );
        let (base, _) = serve(routes(&[
            ("/sitemap.xml", 200, &index),
            ("/p.xml", 200, LISTS_A),
            ("/a/", 200, PAGE),
            ("/b/", 200, PAGE),
            ("/", 200, PAGE),
        ]));
        for given in [
            "--sitemap".to_owned(),
            format!("--sitemap={base}/sitemap.xml"),
        ] {
            let (output, report) = audit(dir.path(), &["--static-only", &given, &base]);
            let said = text(&output.stderr);
            assert_eq!(output.status.code(), Some(code), "{given}: {said}");
            if code == 0 {
                assert_eq!(report["static_pages"], 3, "{given}: {report}");
            }
        }
    }
}

#[test]
fn a_damaged_or_mixed_sitemap_of_another_host_is_not_replaced_in_silence() {
    let (public, _) = serve(routes(&[]));
    let (blog, _) = serve(routes(&[
        (
            "/s.xml",
            200,
            "<urlset><url><loc>/post/</loc></url><url><loc>/cut/",
        ),
        (
            "/i.xml",
            200,
            "<sitemapindex><sitemap><loc>/p.xml</loc></sitemap></sitemapindex>",
        ),
        (
            "/p.xml",
            200,
            "<urlset><url><loc>/post/</loc></url></urlset>",
        ),
    ]));
    let list = |pages: &[&str]| {
        let pages: Vec<String> = pages
            .iter()
            .map(|page| format!("<url><loc>{public}{page}</loc></url>"))
            .collect();
        format!("<urlset>{}</urlset>", pages.concat())
    };
    let cut = list(&["/b/"]).replace("</urlset>", "</url");
    let mixed = list(&["/b/"]).replace("</urlset>", "<url><loc>/file.pdf</loc></url></urlset>");
    let (cdn, _) = serve(routes(&[
        ("/s.xml", 200, &cut),
        ("/m.xml", 200, &mixed),
        (
            "/empty.xml",
            200,
            "<sitemapindex><sitemap><loc>/b.xml</loc></sitemap></sitemapindex>",
        ),
        ("/b.xml", 200, &list(&["/b/"])),
    ]));
    let own = list(&["/a/"]);
    let dead = "http://127.0.0.1:9";
    let own_index =
        format!("<sitemapindex><sitemap><loc>{dead}/p.xml</loc></sitemap></sitemapindex>");
    let (base, seen) = serve(routes(&[
        ("/s.xml", 200, &own),
        ("/m.xml", 200, &own),
        ("/i.xml", 200, &own_index),
        ("/p.xml", 200, "<urlset><url><loc>/a/</loc></url></urlset>"),
        ("/empty.xml", 200, "<urlset></urlset>"),
        ("/a/", 200, PAGE),
        ("/b/", 200, PAGE),
        ("/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let of = |host: &str, name: &str| format!("{host}/{name}.xml");
    for (names, code, pages, said) in [
        (vec![of(&cdn, "s")], 2, &[][..], "s.xml"),
        (
            vec![of(&base, "s"), of(&blog, "s")],
            0,
            &["/", "/a/"],
            "left out the sitemap",
        ),
        (
            vec![of(&public, "m"), of(&cdn, "m")],
            0,
            &["/", "/a/", "/b/"],
            "",
        ),
        (vec![of(&cdn, "empty")], 0, &["/", "/b/"], ""),
        (
            vec![of(dead, "i"), of(&blog, "i")],
            0,
            &["/", "/a/"],
            "left out the sitemap",
        ),
    ] {
        for names in orders(&names) {
            named_together(dir.path(), (&base, &seen), &names, (code, pages, said));
        }
    }
}

fn with_damaged_files(good: String) -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    drop(std::thread::spawn(move || {
        for request in server.incoming_requests() {
            let bytes = if request.url() == "/good.xml" {
                good.clone().into_bytes()
            } else {
                vec![0x1f, 0x8b, 8, 0, 0]
            };
            drop(request.respond(tiny_http::Response::from_data(bytes)));
        }
    }));
    base
}

#[test]
fn a_file_of_the_site_never_hides_what_another_host_lists() {
    let (public, _) = serve(routes(&[]));
    let page = |path: &str| format!("<urlset><url><loc>{public}{path}</loc></url></urlset>");
    let blog_map = "<urlset><url><loc>/post/</loc></url></urlset>";
    let (blog, _) = serve(routes(&[
        ("/sitemap.xml", 200, blog_map),
        ("/news.xml", 200, blog_map),
        ("/blogroll.xml", 200, blog_map),
    ]));
    let (cdn, _) = serve(routes(&[
        ("/good.xml", 200, &page("/b/")),
        ("/more.xml", 200, &index_at(&["/p.xml", "/good.xml"])),
        ("/p.xml", 200, &page("/a/")),
    ]));
    let damaged = with_damaged_files(page("/b/"));
    let gone: Vec<String> = (0..12).map(|n| format!("/gone-{n}.xml")).collect();
    let own = page("/a/");
    let own_new = page("/new/");
    let own_index = index_at(&["/p.xml"]);
    let links = format!(
        "<urlset><url><loc>{public}/a/</loc></url><url><loc>{blog}/</loc></url><url><loc>{blog}/c/</loc></url></urlset>"
    );
    let blogroll =
        format!("<urlset><url><loc>/a/</loc></url><url><loc>{blog}/</loc></url></urlset>");
    let three = format!(
        "<urlset><url><loc>{public}/b/</loc></url><url><loc>{public}/</loc></url></urlset>"
    );
    let (total, _) = serve(routes(&[("/total.xml", 200, &three)]));
    let mut list = vec![
        (
            "/pages.xml",
            200,
            "<urlset><url><loc>/a/</loc></url></urlset>",
        ),
        (
            "/sitemap.xml",
            200,
            "<urlset><url><loc>/a/</loc></url></urlset>",
        ),
        ("/links.xml", 200, links.as_str()),
        ("/blogroll.xml", 200, blogroll.as_str()),
        ("/bad.xml", 200, own.as_str()),
        ("/good.xml", 200, own_new.as_str()),
        ("/more.xml", 200, own_index.as_str()),
        ("/p.xml", 200, own.as_str()),
        ("/a/", 200, PAGE),
        ("/b/", 200, PAGE),
        ("/c/", 200, PAGE),
        ("/new/", 200, PAGE),
        ("/", 200, PAGE),
    ];
    list.extend(gone.iter().map(|path| (path.as_str(), 200, own.as_str())));
    let (base, seen) = serve(routes(&list));
    let dir = project(&[]);
    let of = |host: &str, name: &str| format!("{host}/{name}.xml");
    let mut many: Vec<String> = gone.iter().map(|path| format!("{cdn}{path}")).collect();
    many.push(of(&cdn, "good"));
    let turned: Vec<String> = many.iter().rev().cloned().collect();
    let both = &["/", "/a/", "/b/", "/new/"][..];
    for (names, code, pages, said) in [
        (vec![of(&cdn, "good")], 0, &["/", "/b/", "/new/"][..], ""),
        (vec![of(&cdn, "more")], 0, both, ""),
        (many, 0, both, "read 12 sitemaps of"),
        (turned, 0, both, "http status: 404"),
        (
            vec![of(&damaged, "bad"), of(&damaged, "good")],
            2,
            &[],
            "the gzip data is broken",
        ),
        (
            vec![of(&damaged, "good"), of(&damaged, "bad")],
            2,
            &[],
            "the gzip data is broken",
        ),
        (
            vec![of(&base, "pages"), of(&blog, "sitemap"), of(&blog, "news")],
            0,
            &["/", "/a/"],
            "left out 2 sitemaps of",
        ),
        (
            vec![
                of(&base, "blogroll"),
                of(&blog, "blogroll"),
                of(&blog, "news"),
            ],
            0,
            &["/", "/a/"],
            "left out 2 sitemaps of",
        ),
        (
            vec![of(&cdn, "good")],
            0,
            &["/", "/b/", "/new/"],
            "also read 1 sitemap of",
        ),
        (
            vec![of(&base, "links"), of(&total, "total")],
            0,
            &["/", "/a/", "/b/"],
            "",
        ),
    ] {
        named_together(dir.path(), (&base, &seen), &names, (code, pages, said));
    }
}

#[test]
fn a_failure_on_either_host_is_told() {
    let (public, _) = serve(routes(&[]));
    let page = |path: &str| format!("<urlset><url><loc>{public}{path}</loc></url></urlset>");
    let (cdn, _) = serve(routes(&[
        ("/failing.xml", 200, &page("/b/")),
        ("/closed.xml", 200, &page("/b/")),
        ("/empty.xml", 200, &page("/b/")),
        ("/p.xml", 200, &page("/a/")),
        ("/child.xml", 200, &index_at(&["/p.xml", "/gone.xml"])),
        ("/files.xml", 200, &index_at(&["/pdf.xml", "/gone.xml"])),
        (
            "/pdf.xml",
            200,
            "<urlset><url><loc>/x.pdf</loc></url></urlset>",
        ),
    ]));
    let own_index = index_at(&["/p.xml"]);
    let (base, seen) = serve(routes(&[
        ("/failing.xml", 500, ""),
        ("/closed.xml", 401, ""),
        ("/closed-gone.xml", 401, ""),
        ("/empty.xml", 200, ""),
        ("/child.xml", 200, &own_index),
        ("/files.xml", 200, &own_index),
        ("/p.xml", 200, &page("/a/")),
        ("/a/", 200, PAGE),
        ("/b/", 200, PAGE),
        ("/", 200, PAGE),
    ]));
    let dir = project(&[]);
    for (name, code, pages, said) in [
        ("failing", 2, &[][..], "status: 500"),
        ("closed", 0, &["/", "/b/"], "closed.xml cannot be read"),
        ("closed-gone", 2, &[], "status: 401, and"),
        ("empty", 0, &["/", "/b/"], "empty.xml cannot be read"),
        ("child", 2, &[], "gone.xml"),
        ("files", 2, &[], "gone.xml"),
    ] {
        let names = [format!("{cdn}/{name}.xml")];
        named_together(dir.path(), (&base, &seen), &names, (code, pages, said));
    }
}

#[test]
fn a_sitemap_only_the_public_index_names_is_left_out_and_one_named_by_itself_is_not() {
    let urls = "<urlset><url><loc>/a/</loc></url></urlset>";
    let (public, _) = serve(routes(&[
        (
            "/i.xml",
            200,
            &index_at(&["/p.xml", "/x.xml", "/gone.xml", "/self.xml"]),
        ),
        ("/self.xml", 200, &index_at(&["/self.xml", "/deep.xml"])),
        (
            "/deep.xml",
            200,
            "<urlset><url><loc>/new/</loc></url><url><loc>https://other.test/</loc></url></urlset>",
        ),
        ("/p.xml", 200, urls),
        ("/x.xml", 200, urls),
    ]));
    let own = format!("<urlset><url><loc>{public}/a/</loc></url></urlset>");
    let (base, seen) = serve(routes(&[
        ("/i.xml", 200, &index_at(&["/p.xml"])),
        ("/p.xml", 200, &own),
        ("/a/", 200, PAGE),
        ("/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let run = |list: &[String]| {
        let (host, _) = serve(routes(&[("/list.xml", 200, &index_of(list))]));
        let given = format!("--sitemap={host}/list.xml");
        audit(dir.path(), &["--static-only", &given, &base])
    };
    let [all, one] = ["i", "x"].map(|name| format!("{public}/{name}.xml"));
    let (output, report) = run(std::slice::from_ref(&all));
    assert_eq!(static_paths(&output, &seen), ["/", "/a/"]);
    let notes = report["notes"].to_string();
    assert!(notes.contains("/x.xml"), "{notes}");
    assert!(notes.contains("/deep.xml"), "{notes}");
    assert!(
        notes.contains("/gone.xml, which only the sitemaps of another site name"),
        "{notes}"
    );
    for list in [[all.clone(), one.clone()], [one, all]] {
        let (output, _) = run(&list);
        let said = text(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{list:?}: {said}");
        assert!(said.contains("does not have its own copy"), "{said}");
    }
}

#[test]
fn a_link_to_another_host_does_not_make_a_file_the_copy_of_that_host() {
    let (cdn, late) = serve_later();
    let links =
        format!("<urlset><url><loc>/a/</loc></url><url><loc>{cdn}/file.pdf</loc></url></urlset>");
    let robots = format!("Sitemap: {cdn}/s.xml\n");
    let (base, seen) = serve(routes(&[
        ("/robots.txt", 200, &robots),
        ("/s.xml", 200, &links),
        ("/a/", 200, PAGE),
        ("/b/", 200, PAGE),
        ("/", 200, PAGE),
    ]));
    let listed = format!("<urlset><url><loc>{base}/b/</loc></url></urlset>");
    *late.lock().unwrap() = routes(&[("/s.xml", 200, &listed)]);
    let dir = project(&[]);
    let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    assert_eq!(static_paths(&output, &seen), ["/", "/a/", "/b/"]);
}

#[test]
fn a_damaged_file_of_the_audited_site_stops_the_run_and_is_named() {
    let (cdn, _) = serve(routes(&[("/s.xml", 200, LISTS_A)]));
    let (host, _) = serve(routes(&[(
        "/list.xml",
        200,
        &index_of(&[format!("{cdn}/s.xml")]),
    )]));
    let base = with_damaged_files(String::new());
    let dir = project(&[]);
    let given = format!("--sitemap={host}/list.xml");
    let (output, _) = audit(dir.path(), &["--static-only", &given, &base]);
    let said = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{said}");
    assert!(said.contains(&format!("{base}/s.xml")), "{said}");
}

#[test]
fn a_missing_child_of_the_index_of_a_sibling_does_not_stop_the_run() {
    let post = "<urlset><url><loc>/post/</loc></url></urlset>";
    let blog_index = index_at(&["/post.xml", "/tag.xml"]);
    let own_index = index_at(&["/p.xml"]);
    let (base, seen) = serve(routes(&[
        ("/s.xml", 200, &own_index),
        ("/p.xml", 200, "<urlset><url><loc>/a/</loc></url></urlset>"),
        ("/a/", 200, PAGE),
        ("/", 200, PAGE),
    ]));
    let dir = project(&[]);
    for (status, code, pages, said) in [
        (
            404,
            0,
            &["/", "/a/"][..],
            "tag.xml, which only the sitemaps of another site name",
        ),
        (503, 2, &[], "tag.xml"),
    ] {
        let (blog, _) = serve(routes(&[
            ("/s.xml", 200, &blog_index),
            ("/post.xml", 200, post),
            ("/tag.xml", status, ""),
        ]));
        for names in orders(&[format!("{base}/s.xml"), format!("{blog}/s.xml")]) {
            named_together(dir.path(), (&base, &seen), &names, (code, pages, said));
        }
    }
}

#[test]
fn a_missing_file_does_not_hide_the_others_of_that_host() {
    let (cdn, _) = serve(routes(&[("/ok.xml", 200, LISTS_B)]));
    let robots = format!("Sitemap: {cdn}/gone.xml\nSitemap: {cdn}/ok.xml\n");
    let (base, seen) = serve(routes(&[
        ("/robots.txt", 200, &robots),
        ("/gone.xml", 200, LISTS_A),
        ("/a/", 200, PAGE),
        ("/b/", 200, PAGE),
        ("/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    assert_eq!(static_paths(&output, &seen), ["/", "/a/", "/b/"]);
}

#[test]
fn a_redirect_to_the_same_path_with_another_query_is_another_page() {
    let (base, _) = serve(routes(&[
        ("/i.php?p=account", 302, "/i.php?p=login"),
        ("/i.php?p=login", 200, PAGE),
        ("/i.php?p=plain", 302, "/i.php?lang=en&p=plain"),
        ("/i.php?lang=en&p=plain", 200, PAGE),
    ]));
    let dir = project(&[]);
    let url = |page: &str| format!("{base}/i.php?p={page}");
    let (output, _) = audit(dir.path(), &["--static-only", &url("account")]);
    let said = text(&output.stderr) + &text(&output.stdout);
    assert_ne!(output.status.code(), Some(0), "{said}");
    assert!(said.contains("p=login"), "{said}");
    let (output, _) = audit(dir.path(), &["--static-only", &url("plain")]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
}

#[test]
fn one_slow_answer_while_looking_for_sitemaps_is_not_silent() {
    let robots = "Sitemap: /slowest-map.xml\n";
    let (base, _) = serve(routes(&[
        ("/robots.txt", 200, robots),
        ("/slowest-map.xml", 200, LISTS_A),
        ("/a/", 200, PAGE),
        ("/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    let said = text(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{said}");
    assert!(
        said.contains("read 0 sitemaps with 0 pages so far"),
        "{said}"
    );
}

#[test]
fn a_robots_txt_that_cannot_be_read_stops_the_run_and_is_named() {
    let (other, _) = serve(routes(&[("/", 200, PAGE)]));
    let map = "<urlset><url><loc>/a/</loc></url></urlset>";
    let long = format!("User-agent: *\n{}", "#".repeat(2 << 20));
    for (status, body, reason) in [
        (500, "", "http status: 500"),
        (429, "", "http status: 429"),
        (200, long.as_str(), "larger than 1 MB"),
        (302, other.as_str(), "redirects to another site"),
        (302, "/robots.txt", "redirects more than"),
    ] {
        let (base, _) = serve(routes(&[
            ("/robots.txt", status, body),
            ("/sitemap.xml", 200, map),
            ("/", 200, PAGE),
            ("/a/", 200, PAGE),
        ]));
        let dir = project(&[]);
        let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
        let said = text(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{reason}: {said}");
        assert!(
            said.contains("robots.txt") && said.contains(reason),
            "{reason}: {said}"
        );
        let given = format!("--sitemap={base}/sitemap.xml");
        let (output, report) = audit(dir.path(), &["--static-only", &given, &base]);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        assert_eq!(report["static_pages"], 2, "{report}");
    }
}

#[test]
fn a_slow_crawl_of_sitemaps_says_how_far_it_is() {
    let list: Vec<String> = (0..5)
        .map(|n| format!("<sitemap><loc>/slow-{n}.xml</loc></sitemap>"))
        .collect();
    let index = format!("<sitemapindex>{}</sitemapindex>", list.concat());
    let map = "<urlset><url><loc>/a/</loc></url></urlset>";
    let names: Vec<String> = (0..5).map(|n| format!("/slow-{n}.xml")).collect();
    let mut all = vec![
        ("/sitemap.xml", 200, index.as_str()),
        ("/", 200, PAGE),
        ("/a/", 200, PAGE),
    ];
    all.extend(names.iter().map(|name| (name.as_str(), 200, map)));
    let (base, _) = serve(routes(&all));
    let dir = project(&[]);
    let (output, _) = audit(dir.path(), &["--static-only", "--sitemap", &base]);
    let said = text(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{said}");
    assert!(
        said.contains("rasp audit: read ") && said.contains("so far, "),
        "{said}"
    );
}

#[test]
#[ignore = "needs Node.js and Chrome, and downloads Lighthouse; run with --ignored"]
fn chrome_sends_the_header_to_the_audited_site_and_to_no_other_server() {
    let (other, other_seen) = serve(routes(&[
        ("/cdn.js", 200, "1"),
        ("/moved.js", 200, "1"),
        ("/frame", 200, PAGE),
        ("/moved-frame", 200, PAGE),
        ("/listed", 200, PAGE),
    ]));
    let page = PAGE.replace(
        "</main>",
        &format!(
            "</main><script src=\"{other}/cdn.js\"></script><script src=\"/own.js\"></script><script src=\"/away.js\"></script><iframe title=\"f\" src=\"{other}/frame\"></iframe><iframe title=\"g\" src=\"/away\"></iframe>"
        ),
    );
    let (base, seen) = serve(routes(&[
        ("/", 200, &page),
        ("/own.js", 200, "1"),
        ("/away.js", 302, &format!("{other}/moved.js")),
        ("/away", 302, &format!("{other}/moved-frame")),
    ]));
    let listed = format!("{other}/listed\n{base}/\n");
    let dir = project(&[("urls.txt", &listed)]);
    let args = [
        "--no-static",
        "--runs",
        "1",
        "--header-env",
        "x-bypass=PREVIEW_SECRET",
        "--urls-from",
        "urls.txt",
        &base,
    ];
    let (output, report) = audit(dir.path(), &args);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(report["results"].as_array().unwrap().len(), 4, "{report}");
    let own = seen.lock().unwrap().clone();
    for path in ["/", "/own.js", "/away.js", "/away", "/robots.txt"] {
        let asked: Vec<_> = own.iter().filter(|(url, _)| url == path).collect();
        assert!(asked.len() >= 2, "{path}: {own:?}");
        assert!(
            asked
                .iter()
                .all(|(_, secret)| secret.as_deref() == Some("hunter2-very-secret")),
            "{path}: {own:?}"
        );
    }
    let others = other_seen.lock().unwrap().clone();
    for path in ["/cdn.js", "/moved.js", "/frame", "/moved-frame", "/listed"] {
        assert!(
            others.iter().any(|(url, _)| url == path),
            "{path} is on the second server: {others:?}"
        );
    }
    assert!(
        others.iter().all(|(_, secret)| secret.is_none()),
        "the second server saw the header: {others:?}"
    );
    assert!(!text(&output.stdout).contains("hunter2"), "{report}");
}

#[test]
#[ignore = "needs Node.js and Chrome, and downloads Lighthouse; run with --ignored"]
fn a_page_that_a_script_leaves_late_does_not_pass_with_the_result_of_the_next_one() {
    let late = |delay: u32, to: &str| {
        PAGE.replace(
            "</main>",
            &format!(
                "<img src=\"/none.png\"></main><script>setTimeout(() => {{ location = \"{to}\"; }}, {delay})</script>"
            ),
        )
    };
    let (base, _) = serve(routes(&[
        ("/a/", 200, &late(900, "/next/")),
        ("/b/", 200, &late(1400, "/next/")),
        ("/c/", 200, &late(1600, "/next/")),
        ("/d/", 200, &late(200, "http://127.0.0.1:1/x")),
        ("/e/", 200, &late(1500, "http://127.0.0.1:1/x")),
        ("/f/", 200, &late(200, "about:blank")),
        ("/next/", 200, PAGE),
    ]));
    let dir = project(&[]);
    let (output, report) = audit(
        dir.path(),
        &[
            "--no-static",
            "--runs",
            "1",
            "--form-factor",
            "desktop",
            "--page",
            "/a/",
            "--page",
            "/b/",
            "--page",
            "/c/",
            "--page",
            "/d/",
            "--page",
            "/e/",
            "--page",
            "/f/",
            &base,
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    assert_eq!(report["failed"].as_array().unwrap().len(), 6, "{report}");
}

#[test]
#[ignore = "needs Node.js and Chrome, and downloads Lighthouse; run with --ignored"]
fn a_page_that_only_changes_its_query_is_the_page_that_was_asked_for() {
    let page = |change: &str| PAGE.replace("</main>", &format!("</main><script>{change}</script>"));
    let (base, _) = serve(routes(&[
        (
            "/a/",
            200,
            &page("history.replaceState(null, '', '?tab=2#x')"),
        ),
        (
            "/b/",
            200,
            &page("setTimeout(() => history.pushState(null, '', '?tab=2'), 900)"),
        ),
        ("/c/", 200, &page("history.replaceState(null, '', '/d/')")),
        (
            "/a/?tab=1",
            200,
            &page("history.replaceState(null, '', '?tab=2')"),
        ),
        (
            "/b/?tab=1",
            200,
            &page("setTimeout(() => history.pushState(null, '', location.pathname), 300)"),
        ),
        ("/i?p=account", 302, "/i?p=login"),
        ("/i?p=login", 200, PAGE),
    ]));
    let dir = project(&[]);
    let (output, report) = audit(
        dir.path(),
        &[
            "--no-static",
            "--runs",
            "1",
            "--form-factor",
            "desktop",
            "--page",
            "/a/",
            "--page",
            "/b/",
            "--page",
            "/c/",
            "--page",
            "/i?p=account",
            "--page",
            "/a/?tab=1",
            "--page",
            "/b/?tab=1",
            &base,
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    assert_eq!(report["results"].as_array().unwrap().len(), 4, "{report}");
    let failed = report["failed"].as_array().unwrap();
    let failed: Vec<&Value> = failed.iter().map(|page| &page["target"]).collect();
    assert_eq!(failed, ["/c/", "/i?p=account"], "{report}");
}

#[cfg(unix)]
#[test]
fn a_sitemap_in_a_folder_only_reads_regular_files_of_that_folder() {
    let map = "<urlset><url><loc>/a.html</loc></url></urlset>";
    let dir = project(&[
        ("dist/index.html", PAGE),
        ("dist/a.html", PAGE),
        ("dist/own.xml", map),
        ("private.txt", "https://hidden.test/found-outside\n"),
    ]);
    let pipe = dir.path().join("dist/pipe.xml");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    std::os::unix::fs::symlink("/dev/zero", dir.path().join("dist/zero.xml")).unwrap();
    let outside = format!("file://{}/private.txt", dir.path().display());
    for (child, said) in [
        ("file:///dev/zero", "has no such file"),
        (outside.as_str(), "has no such file"),
        ("..%2Fprivate.txt", "has no such file"),
        ("%2e%2e%2Fprivate.txt", "has no such file"),
        ("/zero.xml", "has no such file"),
        ("pipe.xml", "not a regular file"),
    ] {
        let index = format!(
            "<sitemapindex><sitemap><loc>{child}</loc></sitemap><sitemap><loc>/own.xml</loc></sitemap></sitemapindex>"
        );
        std::fs::write(dir.path().join("dist/sitemap.xml"), index).unwrap();
        let (output, report) = audit(dir.path(), &["--static-only", "dist"]);
        let notes = report["notes"].to_string() + &text(&output.stderr);
        assert!(notes.contains(said), "{child}: {notes}");
        assert!(!report.to_string().contains("found-outside"), "{report}");
        assert_eq!(report["static_pages"], 2, "{child}: {report}");
    }
}
