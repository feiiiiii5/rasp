use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use url::Url;

use crate::schema::fetch::tls;

const MOST_REDIRECTS: usize = 5;

#[derive(Clone, Default)]
pub(crate) struct Headers(Vec<(String, String)>);

impl std::fmt::Debug for Headers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_list()
            .entries(self.0.iter().map(|(name, _)| name))
            .finish()
    }
}

impl Headers {
    pub(crate) fn from_variables(
        given: &[String],
        read: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self> {
        given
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
            .collect::<Result<Vec<_>>>()
            .map(Self)
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn json(&self) -> String {
        let map: serde_json::Map<String, serde_json::Value> = self
            .0
            .iter()
            .map(|(name, value)| (name.clone(), value.clone().into()))
            .collect();
        serde_json::Value::Object(map).to_string()
    }

    pub(crate) fn redact(&self, text: &str) -> String {
        self.0.iter().fold(text.to_owned(), |text, (_, value)| {
            let quoted = serde_json::Value::from(value.as_str()).to_string();
            let escaped = quoted.trim_matches('"');
            text.replace(value, "***").replace(escaped, "***")
        })
    }
}

pub(crate) fn origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

fn bare_host(url: &Url) -> Option<String> {
    url.host_str()
        .map(|host| host.trim_start_matches("www.").to_ascii_lowercase())
}

pub(crate) fn same_site(one: &Url, other: &Url) -> bool {
    bare_host(one).is_some() && bare_host(one) == bare_host(other)
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .tls_config(tls())
            .timeout_global(Some(Duration::from_mins(1)))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent(concat!("rasp/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    })
}

pub(crate) fn get(url: &Url, headers: &Headers, limit: u64) -> Result<Vec<u8>> {
    let mut current = url.clone();
    for _ in 0..=MOST_REDIRECTS {
        let mut request = agent().get(current.as_str());
        for (name, value) in &headers.0 {
            request = request.header(name, value);
        }
        let mut response = request
            .call()
            .map_err(|error| anyhow!("{}", headers.redact(&error.to_string())))
            .with_context(|| format!("cannot fetch {current}"))?;
        if !response.status().is_redirection() {
            return response
                .body_mut()
                .with_config()
                .limit(limit)
                .read_to_vec()
                .with_context(|| format!("cannot read {current}"));
        }
        let next = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .and_then(|location| current.join(location).ok())
            .ok_or_else(|| anyhow!("{current} redirects to nowhere"))?;
        if !same_site(&current, &next) {
            bail!("{current} redirects to another site, which rasp does not follow");
        }
        let same_server = current.host_str() == next.host_str()
            && (current.port_or_known_default() == next.port_or_known_default()
                || (current.port(), next.port()) == (None, None));
        if !headers.is_empty() && current.scheme() == "https" && next.scheme() != "https" {
            bail!(
                "{current} redirects to plain http, where rasp does not send the --header-env values"
            );
        }
        if !headers.is_empty() && !same_server {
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

    use super::{Headers, same_site};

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
        assert_eq!(found.json(), r#"{"x-bypass":"s3\"cret"}"#);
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
    }
}
