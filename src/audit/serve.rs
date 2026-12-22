use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context as _, Result};

const IDLE: Duration = Duration::from_mins(1);
const LARGEST_HEAD: u64 = 64 * 1024;

pub(crate) struct StaticServer {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
    pub(crate) base: String,
    pub(crate) mount: String,
}

impl StaticServer {
    pub(crate) fn start(dir: &Path, mount: &str) -> Result<Self> {
        let root: Arc<Path> = dir.canonicalize()?.into();
        let listener =
            TcpListener::bind("127.0.0.1:0").context("cannot start the static server")?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let below: Arc<str> = mount.into();
        let accepting = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(stream) = stream else {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                };
                let (root, below) = (Arc::clone(&root), Arc::clone(&below));
                drop(std::thread::Builder::new().spawn(move || converse(&root, &below, &stream)));
            }
        });
        Ok(Self {
            address,
            stop,
            accepting: Some(accepting),
            base: format!("http://{address}"),
            mount: mount.to_owned(),
        })
    }

    pub(crate) fn url(&self, page: &str) -> String {
        let page = page.trim_start_matches('/');
        format!("{}{}/{page}", self.base, self.mount)
    }
}

impl Drop for StaticServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if TcpStream::connect(self.address).is_ok()
            && let Some(accepting) = self.accepting.take()
        {
            drop(accepting.join());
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
    let mut with_extension = target.clone().into_os_string();
    with_extension.push(".html");
    let candidates = [
        target.clone(),
        target.join("index.html"),
        PathBuf::from(with_extension),
    ];
    candidates
        .into_iter()
        .filter_map(|candidate| candidate.canonicalize().ok())
        .find(|candidate| candidate.is_file() && candidate.starts_with(root))
}

pub(crate) fn below<'a>(mount: &str, url_path: &'a str) -> Option<&'a str> {
    let rest = url_path.strip_prefix(mount)?;
    (rest.is_empty() || rest.starts_with(['/', '?', '#'])).then_some(rest)
}

struct Request {
    method: String,
    path: String,
    last: bool,
}

fn read_request(reader: &mut BufReader<&TcpStream>) -> std::io::Result<Option<Request>> {
    let mut lines = reader.take(LARGEST_HEAD).lines();
    let Some(first) = lines.next().transpose()? else {
        return Ok(None);
    };
    let mut parts = first.split_whitespace();
    let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
        return Ok(None);
    };
    let mut last = parts.next() != Some("HTTP/1.1") || !matches!(method, "GET" | "HEAD");
    for line in lines {
        let line = line?;
        if line.is_empty() {
            return Ok(Some(Request {
                method: method.to_owned(),
                path: path.to_owned(),
                last,
            }));
        }
        last |= line.eq_ignore_ascii_case("connection: close");
    }
    Ok(None)
}

fn converse(root: &Path, mount: &str, stream: &TcpStream) {
    let ready = stream
        .set_nodelay(true)
        .and_then(|()| stream.set_read_timeout(Some(IDLE)));
    let mut reader = BufReader::new(stream);
    while ready.is_ok()
        && let Ok(Some(request)) = read_request(&mut reader)
    {
        let mut writer = stream;
        if writer.write_all(&answer(root, mount, &request)).is_err() || request.last {
            break;
        }
    }
}

fn answer(root: &Path, mount: &str, request: &Request) -> Vec<u8> {
    let read = |file: PathBuf| {
        std::fs::read(&file)
            .ok()
            .map(|body| (content_type(&file), body))
    };
    let found = below(mount, &request.path)
        .and_then(|path| resolve(root, path))
        .and_then(read);
    let (status, (kind, body)) = if !matches!(request.method.as_str(), "GET" | "HEAD") {
        ("405 Method Not Allowed", ("text/plain", Vec::new()))
    } else if let Some(found) = found {
        ("200 OK", found)
    } else {
        let page = read(root.join("404.html"));
        let missing = page.unwrap_or_else(|| ("text/plain", b"not found".to_vec()));
        ("404 Not Found", missing)
    };
    let mut reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: {}\r\n\r\n",
        body.len(),
        if request.last { "close" } else { "keep-alive" }
    )
    .into_bytes();
    if request.method != "HEAD" {
        reply.extend(body);
    }
    reply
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
        std::fs::write(dir.path().join("site/v1.html"), "<h1>one</h1>").unwrap();
        std::fs::write(dir.path().join("site/404.html"), "<h1>missing</h1>").unwrap();
        std::fs::write(dir.path().join("site/app.js"), "1").unwrap();
        let server = StaticServer::start(&dir.path().join("site"), "").unwrap();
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
        assert!(
            get(&server.base, "/v1.2").starts_with("HTTP/1.1 404"),
            "a dot in a page name is not an extension to replace"
        );
        let missing = get(&server.base, "/../secret.txt");
        assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");
        assert!(!missing.contains("secret"), "escape");
        let mut stream =
            std::net::TcpStream::connect(server.base.trim_start_matches("http://")).unwrap();
        stream
            .write_all(b"HEAD /about HTTP/1.1\r\nHost: x\r\n\r\nPOST / HTTP/1.1\r\nConnection: Close\r\n\r\n")
            .unwrap();
        let mut both = String::new();
        _ = stream.read_to_string(&mut both).unwrap();
        assert!(both.contains("Content-Length: 14\r\n"), "{both}");
        assert!(!both.contains("about"), "HEAD has no body: {both}");
        assert!(both.contains("HTTP/1.1 405"), "one connection: {both}");
        drop(server);
        let mounted = StaticServer::start(&dir.path().join("site"), "/project").unwrap();
        assert_eq!(
            mounted.url("/docs/"),
            format!("{}/project/docs/", mounted.base)
        );
        assert!(get(&mounted.base, "/project/docs/").contains("docs"));
        assert!(get(&mounted.base, "/docs/").starts_with("HTTP/1.1 404"));
        assert!(get(&mounted.base, "/projects/docs/").starts_with("HTTP/1.1 404"));
    }

    #[test]
    fn connections_that_arrive_together_and_stay_open_are_all_answered() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<h1>home</h1>").unwrap();
        for round in 0..40 {
            let server = StaticServer::start(dir.path(), "").unwrap();
            let address = server.base.trim_start_matches("http://");
            let mut open: Vec<_> = (0..12)
                .map(|_| std::net::TcpStream::connect(address).unwrap())
                .collect();
            for stream in &mut open {
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                write!(stream, "GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            }
            for (index, stream) in open.iter_mut().enumerate() {
                let mut start = [0_u8; 12];
                let read = stream.read_exact(&mut start);
                assert!(
                    read.is_ok(),
                    "round {round}: connection {index} got no answer: {read:?}"
                );
                assert_eq!(&start, b"HTTP/1.1 200");
            }
        }
    }
}
