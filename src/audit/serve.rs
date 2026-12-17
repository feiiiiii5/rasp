use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use anyhow::{Result, anyhow};
use tiny_http::{Header, Response, Server, StatusCode};

pub(crate) struct StaticServer {
    server: Arc<Server>,
    workers: Vec<JoinHandle<()>>,
    pub(crate) base: String,
}

const WORKERS: usize = 8;

impl StaticServer {
    pub(crate) fn start(dir: &Path) -> Result<Self> {
        let root = dir.canonicalize()?;
        let server = Arc::new(
            Server::http("127.0.0.1:0")
                .map_err(|e| anyhow!("cannot start the static server: {e}"))?,
        );
        let port = server
            .server_addr()
            .to_ip()
            .map(|addr| addr.port())
            .ok_or_else(|| anyhow!("static server has no TCP address"))?;
        let workers = (0..WORKERS)
            .map(|_| {
                let server = Arc::clone(&server);
                let root = root.clone();
                std::thread::spawn(move || {
                    for request in server.incoming_requests() {
                        drop(respond(&root, request));
                    }
                })
            })
            .collect();
        Ok(Self {
            server,
            workers,
            base: format!("http://127.0.0.1:{port}"),
        })
    }

    pub(crate) fn url(&self, page: &str) -> String {
        if page.starts_with('/') {
            format!("{}{page}", self.base)
        } else {
            format!("{}/{page}", self.base)
        }
    }
}

impl Drop for StaticServer {
    fn drop(&mut self) {
        self.server.unblock();
        for _ in 1..self.workers.len() {
            self.server.unblock();
        }
        for worker in self.workers.drain(..) {
            drop(worker.join());
        }
    }
}

pub(crate) fn content_type(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .map_or_default(|e| e.to_string_lossy().to_ascii_lowercase());
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "xml" => "application/xml",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

pub(crate) fn resolve(root: &Path, url_path: &str) -> Option<PathBuf> {
    let path = url_path.split(['?', '#']).next().unwrap_or("/");
    let decoded = percent_encoding::percent_decode_str(path)
        .decode_utf8_lossy()
        .into_owned();
    let mut target = root.to_path_buf();
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            other => target.push(other),
        }
    }
    let candidates = [
        target.clone(),
        target.join("index.html"),
        target.with_extension("html"),
    ];
    candidates
        .into_iter()
        .filter_map(|candidate| candidate.canonicalize().ok())
        .find(|candidate| candidate.is_file() && candidate.starts_with(root))
}

fn header(name: &str, value: &str) -> Option<Header> {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).ok()
}

fn respond(root: &Path, request: tiny_http::Request) -> Result<()> {
    let found = resolve(root, request.url());
    let (status, file) = match found {
        Some(file) => (200, file),
        None => match root.join("404.html") {
            fallback if fallback.is_file() => (404, fallback),
            _ => {
                request.respond(Response::from_string("not found").with_status_code(404))?;
                return Ok(());
            }
        },
    };
    let body = std::fs::read(&file)?;
    let mut response = Response::from_data(body).with_status_code(StatusCode(status));
    for value in [
        header("Content-Type", content_type(&file)),
        header("Cache-Control", "no-cache"),
    ]
    .into_iter()
    .flatten()
    {
        response.add_header(value);
    }
    request.respond(response)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};

    use super::StaticServer;

    fn get(base: &str, path: &str) -> String {
        let address = base.trim_start_matches("http://");
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut text = String::new();
        _ = stream.read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn serves_files_indexes_and_404s_without_escaping_the_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("site/docs")).unwrap();
        std::fs::write(dir.path().join("secret.txt"), "secret").unwrap();
        std::fs::write(dir.path().join("site/index.html"), "<h1>home</h1>").unwrap();
        std::fs::write(dir.path().join("site/docs/index.html"), "<h1>docs</h1>").unwrap();
        std::fs::write(dir.path().join("site/about.html"), "<h1>about</h1>").unwrap();
        std::fs::write(dir.path().join("site/404.html"), "<h1>missing</h1>").unwrap();
        std::fs::write(dir.path().join("site/app.js"), "1").unwrap();
        let server = StaticServer::start(&dir.path().join("site")).unwrap();
        let home = get(&server.base, "/");
        assert!(home.starts_with("HTTP/1.1 200"), "{home}");
        assert!(
            home.contains("text/html") && home.contains("home"),
            "{home}"
        );
        assert!(get(&server.base, "/docs/").contains("docs"), "dir index");
        assert!(get(&server.base, "/about").contains("about"), "html ext");
        assert!(
            get(&server.base, "/app.js?v=1").contains("text/javascript"),
            "js"
        );
        let missing = get(&server.base, "/../secret.txt");
        assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");
        assert!(!missing.contains("secret"), "escape");
        drop(server);
    }
}
