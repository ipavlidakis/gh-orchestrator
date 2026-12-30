//! Where the requests of the app go.

#[cfg(not(feature = "loopback-fixture"))]
use gh_backend_host::Config;

#[cfg(all(feature = "loopback-fixture", not(debug_assertions)))]
compile_error!("A release build must not carry the loopback fixture.");

#[cfg(not(feature = "loopback-fixture"))]
pub fn load() -> Config {
    Config::production()
}

#[cfg(feature = "loopback-fixture")]
pub use fixture::load;

/// A build for tests. It has no way to api.github.com, and no real token leaves
/// it: whatever `gh` prints, the loopback server gets the fixture token.
#[cfg(feature = "loopback-fixture")]
mod fixture {
    use gh_backend_host::{
        CliFailure, Config, Credentials, Endpoint, GitHubCli, SystemClock, Token, UreqTransport,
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

    /// `GHO_FIXTURE_PORT` is the port of the loopback server and `GHO_FIXTURE_GH`
    /// the fake `gh`. A path that does not exist stands for a missing `gh`.
    pub fn load() -> Config {
        let port = env::var("GHO_FIXTURE_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .expect("GHO_FIXTURE_PORT is a port");
        let gh = PathBuf::from(env::var_os("GHO_FIXTURE_GH").expect("GHO_FIXTURE_GH is set"));
        Config {
            endpoint: Endpoint::Loopback(port),
            clock: Arc::new(SystemClock::default()),
            credentials: Arc::new(FakeGh(GitHubCli {
                executables: vec![gh],
                timeout: Duration::from_secs(10),
            })),
            transport: Arc::new(UreqTransport::default()),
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
    }
}
