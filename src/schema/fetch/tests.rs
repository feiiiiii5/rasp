use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[cfg(all(unix, not(target_vendor = "apple")))]
use super::pem;
use super::{Silent, Timeouts, download_agent, download_with};

const FAST: Timeouts = Timeouts {
    connect: Duration::from_millis(300),
    response: Duration::from_millis(300),
    stall: Duration::from_millis(300),
    total: Duration::from_secs(10),
    backoff: &[Duration::from_millis(10), Duration::from_millis(30)],
};

const QUICK: Duration = Duration::from_secs(5);

const SILENCE: &str = "";
const PARTIAL: &str =
    "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: 100\r\n\r\nonly ten b";
const UNAVAILABLE: &str =
    "HTTP/1.1 503 Service Unavailable\r\nconnection: close\r\ncontent-length: 0\r\n\r\n";
const TOO_MANY: &str =
    "HTTP/1.1 429 Too Many Requests\r\nconnection: close\r\ncontent-length: 0\r\n\r\n";
const BAD_GATEWAY: &str =
    "HTTP/1.1 502 Bad Gateway\r\nconnection: close\r\ncontent-length: 0\r\n\r\n";
const SERVER_ERROR: &str =
    "HTTP/1.1 500 Internal Server Error\r\nconnection: close\r\ncontent-length: 0\r\n\r\n";
const NOT_FOUND: &str = "HTTP/1.1 404 Not Found\r\nconnection: close\r\ncontent-length: 0\r\n\r\n";
const TOOL: &str = "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: 10\r\n\r\ntool bytes";

fn read_request(stream: &mut TcpStream) {
    let mut seen = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !seen.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(read) => seen.extend_from_slice(&chunk[..read]),
        }
    }
}

fn serve(replies: Vec<&'static str>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/tool.tar.gz", listener.local_addr().unwrap());
    let accepted = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&accepted);
    drop(std::thread::spawn(move || {
        for reply in replies {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            _ = counter.fetch_add(1, Ordering::SeqCst);
            read_request(&mut stream);
            stream.write_all(reply.as_bytes()).unwrap();
            drop(std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(10));
                drop(stream);
            }));
        }
    }));
    (url, accepted)
}

fn fetch(url: &str) -> anyhow::Result<Vec<u8>> {
    fetch_after(&Silent::default(), url)
}

fn fetch_after(silent: &Silent, url: &str) -> anyhow::Result<Vec<u8>> {
    let agent = download_agent(&FAST);
    download_with(&agent, &FAST, silent, "shfmt 3.12.0", url, 1024)
}

#[test]
fn a_server_that_never_answers_fails_fast_after_three_attempts() {
    let (url, accepted) = serve(vec![SILENCE, SILENCE, SILENCE]);
    let started = Instant::now();
    let error = fetch(&url).unwrap_err();
    assert!(started.elapsed() < QUICK, "{:?}", started.elapsed());
    assert_eq!(accepted.load(Ordering::SeqCst), 3);
    let message = format!("{error:#}");
    assert!(
        message.starts_with(&format!(
            "cannot download shfmt 3.12.0 from {url} after 3 attempts: timeout"
        )),
        "{message}"
    );
}

#[test]
fn a_host_that_did_not_answer_is_not_asked_again() {
    let silent = Silent::default();
    let (url, accepted) = serve(vec![SILENCE, SILENCE, SILENCE, TOOL]);
    drop(fetch_after(&silent, &url).unwrap_err());
    let error = fetch_after(&silent, &url).unwrap_err();
    assert_eq!(accepted.load(Ordering::SeqCst), 3);
    assert!(
        format!("{error:#}").ends_with("did not answer a moment ago"),
        "{error:#}"
    );
}

#[test]
fn a_second_silent_host_is_asked_only_once() {
    let silent = Silent::default();
    let (first, _) = serve(vec![SILENCE, SILENCE, SILENCE]);
    let (second, accepted) = serve(vec![SILENCE, TOOL]);
    drop(fetch_after(&silent, &first).unwrap_err());
    drop(fetch_after(&silent, &second).unwrap_err());
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
}

#[test]
fn a_host_that_answered_with_an_error_is_asked_again() {
    let silent = Silent::default();
    let (url, accepted) = serve(vec![UNAVAILABLE, UNAVAILABLE, UNAVAILABLE, TOOL]);
    drop(fetch_after(&silent, &url).unwrap_err());
    assert_eq!(fetch_after(&silent, &url).unwrap(), b"tool bytes");
    assert_eq!(accepted.load(Ordering::SeqCst), 4);
}

#[test]
fn a_body_that_stops_arriving_is_abandoned() {
    let (url, accepted) = serve(vec![PARTIAL, PARTIAL, PARTIAL]);
    let started = Instant::now();
    let error = fetch(&url).unwrap_err();
    assert!(started.elapsed() < QUICK, "{:?}", started.elapsed());
    assert_eq!(accepted.load(Ordering::SeqCst), 3);
    assert!(
        format!("{error:#}").contains("after 3 attempts"),
        "{error:#}"
    );
}

#[test]
fn a_refused_connection_is_retried_then_reported() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/tool.tar.gz", listener.local_addr().unwrap());
    drop(listener);
    let started = Instant::now();
    let error = fetch(&url).unwrap_err();
    assert!(started.elapsed() < QUICK, "{:?}", started.elapsed());
    let message = format!("{error:#}");
    assert!(
        message.starts_with(&format!(
            "cannot download shfmt 3.12.0 from {url} after 3 attempts"
        )),
        "{message}"
    );
}

#[test]
fn unavailable_and_rate_limited_answers_are_retried_until_one_succeeds() {
    let (url, accepted) = serve(vec![UNAVAILABLE, TOO_MANY, TOOL]);
    assert_eq!(fetch(&url).unwrap(), b"tool bytes");
    assert_eq!(accepted.load(Ordering::SeqCst), 3);
}

#[test]
fn a_missing_file_is_not_retried() {
    let (url, accepted) = serve(vec![NOT_FOUND, TOOL]);
    let error = fetch(&url).unwrap_err();
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
    assert_eq!(
        format!("{error:#}"),
        format!("cannot download shfmt 3.12.0 from {url}: http status: 404")
    );
}

#[test]
fn three_server_errors_give_up_with_the_last_status() {
    let (url, accepted) = serve(vec![BAD_GATEWAY, UNAVAILABLE, SERVER_ERROR]);
    let error = fetch(&url).unwrap_err();
    assert_eq!(accepted.load(Ordering::SeqCst), 3);
    assert_eq!(
        format!("{error:#}"),
        format!("cannot download shfmt 3.12.0 from {url} after 3 attempts: http status: 500")
    );
}

#[cfg(all(unix, not(target_vendor = "apple")))]
#[test]
fn the_root_file_reads_back_as_the_same_certificates() {
    use rustls::pki_types::CertificateDer;
    use rustls::pki_types::pem::PemObject as _;

    let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS;
    let text = pem(roots);
    let read: Vec<_> = CertificateDer::pem_slice_iter(text.as_bytes())
        .map(Result::unwrap)
        .collect();
    assert!(read.len() > 100, "{} certificates", read.len());
    assert_eq!(read, roots);
}
