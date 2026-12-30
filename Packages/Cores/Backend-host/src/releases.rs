//! The latest release of the app, read without a credential. This client is
//! apart from the GitHub transport: it takes no header from a caller and has its
//! own connections, so no token can reach it.

use crate::Endpoint;
use gh_backend::public_releases::{METADATA_LIMIT, ReleaseSource, Response, Validator, response};
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PATH: &str = "/repos/ipavlidakis/gh-orchestrator/releases/latest";

pub struct PublicReleases {
    agent: ureq::Agent,
    url: String,
}

impl PublicReleases {
    pub fn new(endpoint: Endpoint) -> Self {
        let origin = match endpoint {
            Endpoint::GitHub => "https://api.github.com".to_owned(),
            Endpoint::Loopback(port) => format!("http://127.0.0.1:{port}"),
        };
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .proxy(None)
            .user_agent("GHOrchestrator")
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(12)))
            .build();
        Self {
            agent: config.into(),
            url: format!("{origin}{PATH}"),
        }
    }
}

impl ReleaseSource for PublicReleases {
    fn latest(&self, validator: Option<Validator>) -> Result<Response, String> {
        let failed = |_| "GitHub did not answer.".to_owned();
        let mut request = self
            .agent
            .get(&self.url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        request = match &validator {
            Some(Validator::Etag(value)) => request.header("If-None-Match", value),
            Some(Validator::LastModified(value)) => request.header("If-Modified-Since", value),
            None => request,
        };
        let mut reply = request.call().map_err(failed)?;
        let headers = reply.headers();
        let text = |name: &str| {
            headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| value.len() <= 4096)
        };
        let number = |name: &str| text(name).and_then(|value| value.parse::<u64>().ok());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let metadata = json!({
            "status": reply.status().as_u16(),
            "etag": text("etag"),
            "lastModified": text("last-modified"),
            "cacheControl": text("cache-control"),
            "vary": text("vary"),
            "remaining": number("x-ratelimit-remaining"),
            "resetAt": number("x-ratelimit-reset"),
            // GitHub sends seconds. The date form counts as absent.
            "retryAfter": number("retry-after").map(|delay| now.saturating_add(delay)),
        });
        let body = reply
            .body_mut()
            .with_config()
            .limit(METADATA_LIMIT as u64)
            .read_to_vec()
            .map_err(failed)?;
        let mut payload = metadata.to_string().into_bytes();
        payload.push(b'\n');
        payload.extend(body);
        response(&payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    #[test]
    fn the_request_is_anonymous() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut lines = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                lines.push(line.trim().to_ascii_lowercase());
            }
            reader
                .get_mut()
                .write_all(b"HTTP/1.1 304 Not Modified\r\nETag: \"b\"\r\nRetry-After: 5\r\n\r\n")
                .unwrap();
            lines
        });

        let reply = PublicReleases::new(Endpoint::Loopback(port))
            .latest(Some(Validator::Etag("\"a\"".into())))
            .unwrap();
        let lines = server.join().unwrap();

        assert_eq!(lines[0], format!("get {PATH} http/1.1"));
        for header in [
            "accept: application/vnd.github+json",
            "x-github-api-version: 2022-11-28",
            "if-none-match: \"a\"",
        ] {
            assert!(
                lines.iter().any(|line| line == header),
                "{header}: {lines:?}"
            );
        }
        assert!(!lines.iter().any(|line| line.starts_with("authorization:")));
        assert!(!lines.iter().any(|line| line.starts_with("cookie:")));
        assert_eq!(reply.status, 304);
        assert_eq!(reply.headers.etag.as_deref(), Some("\"b\""));
        assert!(reply.headers.retry_after.is_some());
    }
}
