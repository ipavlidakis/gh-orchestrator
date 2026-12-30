//! Where the requests of the app go.

#[cfg(not(feature = "loopback-fixture"))]
use gh_backend_host::{Config, Endpoint};

#[cfg(all(feature = "loopback-fixture", not(debug_assertions)))]
compile_error!("A release build must not carry the loopback fixture.");

#[cfg(not(feature = "loopback-fixture"))]
pub fn load() -> Config {
    Config::production()
}

/// Where the anonymous request for the latest release goes.
#[cfg(not(feature = "loopback-fixture"))]
pub fn releases() -> Endpoint {
    Endpoint::GitHub
}

#[cfg(feature = "loopback-fixture")]
pub use fixture::{load, releases};

/// A build for tests. It has no way to api.github.com, and no real token leaves
/// it: whatever `gh` prints, the loopback server gets the fixture token.
#[cfg(feature = "loopback-fixture")]
mod fixture {
    use gh_backend_host::{
        CliFailure, Config, Credentials, Endpoint, GitHubCli, Request, Response, SystemClock,
        Token, Transport, TransportError, UreqTransport,
    };
    use std::{env, path::PathBuf, sync::Arc, sync::atomic::AtomicBool, time::Duration};

    const TOKEN: &str = "fixture-token";

    struct FakeGh(GitHubCli);

    impl Credentials for FakeGh {
        fn token(&self, cancel: &AtomicBool) -> Result<Token, CliFailure> {
            self.0.token(cancel)?;
            Token::new(TOKEN.into()).ok_or(CliFailure::Unusable)
        }
    }

    /// Sends what is for GitHub to the loopback server, and nothing else. The
    /// inner transport follows no redirect, so no answer leaves the loopback.
    struct Loopback {
        port: u16,
        inner: UreqTransport,
    }

    impl Transport for Loopback {
        fn send(&self, request: &Request, cancel: &AtomicBool) -> Result<Response, TransportError> {
            let Some(url) = loopback_url(self.port, &request.url) else {
                eprintln!("the fixture refused a request to {}", host(&request.url));
                return Err(TransportError::Failed);
            };
            let request = Request {
                url,
                headers: request.headers.clone(),
                body: request.body.clone(),
                limit: request.limit,
                truncate: request.truncate,
            };
            self.inner.send(&request, cancel)
        }
    }

    fn loopback_url(port: u16, url: &str) -> Option<String> {
        let path = url.strip_prefix("https://api.github.com/")?;
        Some(format!("http://127.0.0.1:{port}/{path}"))
    }

    /// The host of a URL only: the rest can hold a secret.
    fn host(url: &str) -> &str {
        let rest = url.split_once("://").map_or("", |(_, rest)| rest);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        authority.rsplit('@').next().unwrap_or_default()
    }

    /// `GHO_FIXTURE_PORT` is the port of the loopback server.
    fn port() -> u16 {
        env::var("GHO_FIXTURE_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .expect("GHO_FIXTURE_PORT is a port")
    }

    /// The release client has its own connections, so `Loopback` below does not
    /// see its request. It takes the address of the loopback server itself.
    pub fn releases() -> Endpoint {
        release_endpoint(port())
    }

    fn release_endpoint(port: u16) -> Endpoint {
        Endpoint::Loopback(port)
    }

    /// `GHO_FIXTURE_GH` is the fake `gh`. A path that does not exist stands for
    /// a missing `gh`.
    pub fn load() -> Config {
        let port = port();
        let gh = PathBuf::from(env::var_os("GHO_FIXTURE_GH").expect("GHO_FIXTURE_GH is set"));
        Config {
            // The bridge binds a pull request by address for GitHub only.
            endpoint: Endpoint::GitHub,
            clock: Arc::new(SystemClock::default()),
            credentials: Arc::new(FakeGh(GitHubCli {
                executables: vec![gh],
                timeout: Duration::from_secs(10),
            })),
            transport: Arc::new(Loopback {
                port,
                inner: UreqTransport::default(),
            }),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{host, loopback_url, release_endpoint};
        use gh_backend_host::{Endpoint, PublicReleases};
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };

        #[test]
        fn the_release_request_goes_to_the_loopback() {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            assert!(release_endpoint(port) == Endpoint::Loopback(port));
            let server = std::thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut line = first.clone();
                while !line.trim().is_empty() {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                }
                reader
                    .get_mut()
                    .write_all(b"HTTP/1.1 304 Not Modified\r\n\r\n")
                    .unwrap();
                first
            });
            use gh_backend::public_releases::ReleaseSource;
            PublicReleases::new(release_endpoint(port))
                .latest(None)
                .unwrap();
            assert!(server.join().unwrap().contains("/releases/latest "));
        }

        #[test]
        fn only_the_api_of_github_goes_to_the_loopback() {
            assert_eq!(
                loopback_url(81, "https://api.github.com/graphql").as_deref(),
                Some("http://127.0.0.1:81/graphql")
            );
            for url in [
                "https://github.com/graphql",
                "http://api.github.com/graphql",
                "https://api.github.com.example/graphql",
                "https://api.github.com@example.com/graphql",
                "https://user@api.github.com/graphql",
                "https://api.github.com",
            ] {
                assert_eq!(loopback_url(81, url), None, "{url}");
            }
            assert_eq!(host("https://user:secret@example.com/a?b"), "example.com");
        }
    }
}

#[cfg(all(test, not(feature = "loopback-fixture")))]
mod tests {
    use gh_backend_host::Endpoint;

    /// A production build reads no endpoint from anywhere. The loopback server
    /// and its variables exist only with the `loopback-fixture` feature.
    #[test]
    fn a_production_build_goes_to_github_only() {
        assert!(super::load().endpoint == Endpoint::GitHub);
        assert!(super::releases() == Endpoint::GitHub);
    }
}
