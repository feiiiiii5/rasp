use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use sha2::{Digest as _, Sha256};
use url::Url;

use super::secret::{Secret, forms};
use crate::schema::fetch::tls;

const MOST_REDIRECTS: usize = 5;
const PRINT_WITHIN: Duration = Duration::from_secs(10);
const PRINT_LIMIT: u64 = 64 * 1024 * 1024;
const CONNECT_WITHIN: Duration = Duration::from_secs(10);
pub(crate) const REQUEST_WITHIN: Duration = Duration::from_mins(1);

#[derive(Clone, Default)]
pub(crate) struct Headers {
    fields: Vec<(String, String)>,
    hidden: Vec<Secret>,
    origins: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Status(pub(crate) u16);

impl std::fmt::Display for Status {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "http status: {}", self.0)
    }
}

impl std::error::Error for Status {}

#[derive(Debug)]
pub(crate) struct AnotherSite {
    from: Url,
    pub(crate) to: Url,
}

impl std::fmt::Display for AnotherSite {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} redirects to another site, which rasp does not follow",
            self.from
        )
    }
}

impl std::error::Error for AnotherSite {}

impl std::fmt::Debug for Headers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_list()
            .entries(self.fields.iter().map(|(name, _)| name))
            .finish()
    }
}

impl Headers {
    pub(crate) fn from_variables(
        given: &[String],
        read: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self> {
        let fields = given
            .iter()
            .map(|item| {
                let Some((name, variable)) = item.split_once('=') else {
                    bail!(
                        "--header-env takes NAME=VARIABLE, where VARIABLE is the environment variable that holds the value"
                    );
                };
                let (name, variable) = (name.trim(), variable.trim());
                if ureq::http::HeaderName::from_bytes(name.as_bytes()).is_err() {
                    bail!("the name given to --header-env is not a header name");
                }
                if variable.is_empty()
                    || !variable
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    bail!(
                        "--header-env {name}=... needs the name of an environment variable, not the value itself"
                    );
                }
                let value = read(variable).filter(|value| !value.is_empty()).ok_or_else(|| {
                    anyhow!("--header-env {name}: the environment variable it names is not set")
                })?;
                if ureq::http::HeaderValue::from_str(&value).is_err() {
                    bail!("--header-env {name}: the value cannot be sent as a header");
                }
                Ok((name.to_owned(), value))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut hidden: Vec<Secret> = fields
            .iter()
            .flat_map(|(name, value)| forms(name, value))
            .collect();
        hidden.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        Ok(Self {
            hidden,
            fields,
            origins: Vec::new(),
        })
    }

    pub(crate) fn only_to<'a>(self, urls: impl Iterator<Item = &'a Url>) -> Self {
        Self {
            origins: urls.flat_map(sent_to).collect(),
            ..self
        }
    }

    pub(crate) fn go_to(&self, url: &Url) -> bool {
        !self.is_empty() && self.origins.contains(&origin(url))
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    pub(crate) fn json(&self) -> serde_json::Value {
        self.fields
            .iter()
            .map(|(name, value)| (name.clone(), serde_json::Value::from(value.as_str())))
            .collect()
    }

    pub(crate) fn redact(&self, text: &str) -> String {
        self.hidden
            .iter()
            .fold(text.to_owned(), |text, value| value.hide(&text))
    }
}

pub(crate) fn origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

fn same_host_but_for_www(one: &str, other: &str) -> bool {
    one == other
        || one.strip_prefix("www.") == Some(other)
        || other.strip_prefix("www.") == Some(one)
}

fn usual_or_same_port(one: &Url, other: &Url) -> bool {
    (one.port(), other.port()) == (None, None)
        || one.port_or_known_default() == other.port_or_known_default()
}

pub(crate) fn same_site(one: &Url, other: &Url) -> bool {
    one.host_str()
        .zip(other.host_str())
        .is_some_and(|(one, other)| same_host_but_for_www(one, other))
        && usual_or_same_port(one, other)
}

pub(crate) fn sent_to(url: &Url) -> Vec<String> {
    let mut secure = url.clone();
    let upgraded = url.scheme() == "http" && url.port().is_none();
    let secure = (upgraded && secure.set_scheme("https").is_ok()).then(|| origin(&secure));
    std::iter::once(origin(url)).chain(secure).collect()
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .tls_config(tls())
            .timeout_global(Some(REQUEST_WITHIN))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent(concat!("rasp/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    })
}

pub(crate) fn print(url: &str) -> Option<String> {
    let mut response = agent()
        .get(url)
        .config()
        .http_status_as_error(false)
        .timeout_global(Some(PRINT_WITHIN))
        .build()
        .call()
        .ok()?;
    let mut hasher = Sha256::new();
    hasher.update(response.status().as_str());
    if let Some(location) = response.headers().get("location") {
        hasher.update(location.as_bytes());
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(PRINT_LIMIT)
        .read_to_vec()
        .ok()?;
    hasher.update(body);
    Some(crate::output::hex(&hasher.finalize()))
}

pub(crate) fn another_page(asked: &Url, shown: &Url) -> bool {
    let page = |url: &Url| {
        let key = super::pages::key(url.path());
        key.strip_suffix(".html").unwrap_or(&key).to_owned()
    };
    !same_site(asked, shown) || page(asked) != page(shown)
}

pub(crate) fn another_query(asked: &Url, answered: &Url) -> bool {
    let answered: Vec<_> = answered.query_pairs().collect();
    asked.query_pairs().any(|pair| !answered.contains(&pair))
}

pub(crate) fn get(url: &Url, headers: &Headers, limit: u64, within: Duration) -> Result<Vec<u8>> {
    page(url, headers, limit, within).map(|(_, bytes)| bytes)
}

#[derive(Debug)]
pub(crate) struct NoAnswer {
    pub(crate) reason: String,
    pub(crate) silent: bool,
}

impl std::fmt::Display for NoAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for NoAnswer {}

fn reason(error: ureq::Error, headers: &Headers) -> anyhow::Error {
    match error {
        ureq::Error::StatusCode(status) => Status(status).into(),
        ureq::Error::BodyExceedsLimit(limit) => {
            anyhow!("it is larger than {} MB", limit.div_euclid(1 << 20))
        }
        other => NoAnswer {
            silent: match &other {
                ureq::Error::Io(error) => error.kind() == std::io::ErrorKind::ConnectionRefused,
                ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve)
                | ureq::Error::HostNotFound
                | ureq::Error::ConnectionFailed => true,
                _ => false,
            },
            reason: headers.redact(&other.to_string()),
        }
        .into(),
    }
}

pub(crate) fn page(
    url: &Url,
    headers: &Headers,
    limit: u64,
    within: Duration,
) -> Result<(Url, Vec<u8>)> {
    let started = Instant::now();
    let mut current = url.clone();
    for _ in 0..=MOST_REDIRECTS {
        let given = headers.go_to(&current);
        let mut request = agent()
            .get(current.as_str())
            .config()
            .timeout_global(Some(within.saturating_sub(started.elapsed())))
            .timeout_connect(Some(CONNECT_WITHIN))
            .build();
        if given {
            for (name, value) in &headers.fields {
                request = request.header(name, value);
            }
        }
        let mut response = request
            .call()
            .map_err(|error| reason(error, headers))
            .with_context(|| format!("cannot fetch {current}"))?;
        if !response.status().is_redirection() {
            let bytes = response
                .body_mut()
                .with_config()
                .limit(limit)
                .read_to_vec()
                .map_err(|error| reason(error, headers))
                .with_context(|| format!("cannot read {current}"))?;
            return Ok((current, bytes));
        }
        let next = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .and_then(|location| current.join(location).ok())
            .ok_or_else(|| anyhow!("{current} redirects to nowhere"))?;
        if !same_site(&current, &next) {
            return Err(AnotherSite {
                from: current,
                to: next,
            }
            .into());
        }
        if given && current.scheme() == "https" && next.scheme() != "https" {
            bail!(
                "{current} redirects to plain http, where rasp does not send the --header-env values"
            );
        }
        if given && !headers.go_to(&next) {
            bail!(
                "{current} redirects to {}, where rasp does not send the --header-env values; audit that address",
                origin(&next)
            );
        }
        current = next;
    }
    bail!("{url} redirects more than {MOST_REDIRECTS} times")
}

#[cfg(test)]
mod tests {
    use url::Url;

    use super::{Headers, another_page, another_query, same_site, sent_to};

    fn headers(given: &str) -> anyhow::Result<Headers> {
        Headers::from_variables(&[given.to_owned()], &|name| match name {
            "SECRET" => Some("s3\"cret".to_owned()),
            "BROKEN" => Some("a\nb".to_owned()),
            "EMPTY" => Some(String::new()),
            _ => None,
        })
    }

    #[test]
    fn header_values_come_from_the_environment_and_never_show() {
        let found = headers("x-bypass=SECRET").unwrap();
        assert_eq!(found.json().to_string(), r#"{"x-bypass":"s3\"cret"}"#);
        assert_eq!(format!("{found:?}"), r#"["x-bypass"]"#);
        assert_eq!(
            found.redact(r#"sent s3"cret and {"x-bypass":"s3\"cret"}"#),
            r#"sent *** and {"x-bypass":"***"}"#
        );
        for (given, expected) in [
            ("x-bypass", "NAME=VARIABLE"),
            ("x-bypass=UNSET", "it names is not set"),
            ("x-bypass=EMPTY", "it names is not set"),
            ("x-bypass=BROKEN", "value cannot be sent"),
            ("x bypass=SECRET", "not a header name"),
        ] {
            let error = headers(given).unwrap_err().to_string();
            assert!(error.contains(expected), "{given}: {error}");
        }
        for pasted in ["x-bypass=pa55-word!", "x-bypass=pa55word"] {
            let error = headers(pasted).unwrap_err().to_string();
            assert!(!error.contains("pa55"), "{error}");
        }
    }

    #[test]
    fn a_value_that_starts_another_one_does_not_show_the_rest_of_it() {
        for given in [["a=SHORT", "b=LONG"], ["b=LONG", "a=SHORT"]] {
            let found = Headers::from_variables(&given.map(str::to_owned), &|name| match name {
                "SHORT" => Some("secret".to_owned()),
                _ => Some("secret-123456".to_owned()),
            });
            assert_eq!(found.unwrap().redact("t=secret-123456 secret"), "t=*** ***");
        }
        let cookie = Headers::from_variables(&["cookie=C".to_owned()], &|_| {
            Some("a=abcdefghij; b=abcdefghijklmnop".to_owned())
        });
        assert_eq!(cookie.unwrap().redact("abcdefghijklmnop"), "***");
    }

    #[test]
    fn a_redirect_that_changes_the_query_asked_for_is_another_page() {
        let url = |text: &str| Url::parse(&format!("https://a.test{text}")).unwrap();
        for (asked, answered, other) in [
            ("/i.php?p=account", "/i.php?p=login", true),
            ("/i.php?p=account", "/i.php", true),
            ("/i.php?p=account", "/i.php?lang=en&p=account", false),
            ("/i.php?a=1&b=%20", "/i.php?b=+&a=1#x", false),
            ("/", "/?lang=en", false),
        ] {
            assert_eq!(
                another_query(&url(asked), &url(answered)),
                other,
                "{asked} {answered}"
            );
        }
    }

    #[test]
    fn www_and_the_scheme_do_not_make_another_site() {
        let url = |text: &str| Url::parse(text).unwrap();
        assert!(same_site(
            &url("http://a.test/"),
            &url("https://www.a.test/x")
        ));
        assert!(!same_site(
            &url("https://a.test/"),
            &url("https://b.a.test/")
        ));
        assert!(!same_site(&url("data:x"), &url("data:x")));
        assert!(!same_site(
            &url("http://a.test:8080/"),
            &url("http://a.test:9090/")
        ));
        assert!(!same_site(
            &url("https://a.test/"),
            &url("https://a.test:8443/")
        ));
    }

    #[test]
    fn only_one_www_is_left_out_of_a_host() {
        let url = |text: &str| Url::parse(text).unwrap();
        for (one, other) in [
            ("https://www.www.test/", "https://test/"),
            ("https://www.www.a.test/", "https://a.test/"),
            ("https://www.a.test/", "https://www.www.www.a.test/"),
        ] {
            assert!(!same_site(&url(one), &url(other)), "{one} {other}");
        }
        assert!(same_site(
            &url("https://www.www.test/"),
            &url("https://www.test/")
        ));
    }

    #[test]
    fn a_change_of_only_the_query_or_the_fragment_is_the_same_page() {
        let url = |text: &str| Url::parse(text).unwrap();
        for shown in [
            "/a/?tab=2",
            "/a/",
            "/a/?tab=1#top",
            "/a?x=1&tab=1",
            "/a.html?tab=1",
        ] {
            let shown = url(&format!("https://a.test{shown}"));
            assert!(
                !another_page(&url("https://a.test/a/?tab=1"), &shown),
                "{shown}"
            );
        }
        assert!(another_page(
            &url("https://a.test/a/?tab=1"),
            &url("https://a.test/b/?tab=1")
        ));
    }

    #[test]
    fn headers_only_go_to_the_origins_they_are_given_for() {
        let url = |text: &str| Url::parse(text).unwrap();
        let given = url("https://a.test/x");
        let bound = headers("x-bypass=SECRET")
            .unwrap()
            .only_to(std::iter::once(&given));
        assert!(bound.go_to(&url("https://a.test/y?z")));
        for other in [
            "https://b.test/",
            "https://www.a.test/",
            "http://a.test/",
            "https://a.test:8443/",
        ] {
            assert!(!bound.go_to(&url(other)), "{other}");
        }
        assert!(
            !headers("x-bypass=SECRET").unwrap().go_to(&given),
            "nothing is given"
        );
        assert!(
            !Headers::default()
                .only_to(std::iter::once(&given))
                .go_to(&given)
        );
    }

    #[test]
    fn headers_go_to_the_audited_origin_and_its_https_upgrade() {
        let to = |text: &str| sent_to(&Url::parse(text).unwrap());
        assert_eq!(to("https://a.test/x"), ["https://a.test"]);
        assert_eq!(to("http://a.test/x"), ["http://a.test", "https://a.test"]);
        assert_eq!(to("http://a.test:8080/"), ["http://a.test:8080"]);
    }
}
