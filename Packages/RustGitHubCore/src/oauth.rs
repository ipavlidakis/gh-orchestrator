//! Device-code poll timing and classification of parsed OAuth replies.

pub mod device;

use std::time::Duration;

/// A provisional attempt's status as determined by its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttemptStatus {
    Current,
    Cancelled,
    Superseded,
}

impl AttemptStatus {
    /// Require the attempt to be current before dispatching or publishing. The caller
    /// must derive this status again after each suspension, including account lookup.
    pub fn check_current(self) -> Result<(), PollFailure<'static>> {
        match self {
            Self::Current => Ok(()),
            Self::Cancelled => Err(PollFailure::Cancelled),
            Self::Superseded => Err(PollFailure::Superseded),
        }
    }
}

/// Error fields from a parsed token response. The adapter parses the documentation URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OAuthError<'a> {
    pub code: &'a str,
    pub description: Option<&'a str>,
    pub documentation_url: Option<&'a str>,
}

/// A parsed token endpoint reply. The caller owns transport and decoding failures.
#[derive(Debug, PartialEq, Eq)]
pub enum PollReply<'a> {
    /// The parser accepted the token fields. The caller holds the provisional credential.
    TokenReady,
    Error {
        error: OAuthError<'a>,
        interval_seconds: Option<i64>,
    },
}

/// Terminal disposition for this attempt. Cancellation and supersession suppress publication.
#[derive(Debug, PartialEq, Eq)]
pub enum PollFailure<'a> {
    Cancelled,
    Superseded,
    ExpiredToken,
    AccessDenied {
        description: Option<&'a str>,
        documentation_url: Option<&'a str>,
    },
    DeviceFlowDisabled,
    IncorrectClientCredentials,
    IncorrectDeviceCode,
    UnsupportedGrantType,
    AuthorizationFailed(OAuthError<'a>),
    /// A blank but present error belongs to the token-exchange failure path.
    TokenExchangeFailed(OAuthError<'a>),
}

/// What the caller may do at the supplied time.
#[derive(Debug, PartialEq, Eq)]
pub enum NextPoll {
    WaitUntil(Duration),
    SendPoll,
}

/// Successful handling of the token endpoint reply.
#[derive(Debug, PartialEq, Eq)]
pub enum PollOutcome {
    Pending(PollSchedule),
    /// Resolve the account with the provisional token before offering a session to the app.
    ValidateAccount,
}

/// Timing state for one device authorization. The owner serializes polls and routes
/// each completion to the schedule used for that request.
#[derive(Debug, PartialEq, Eq)]
pub struct PollSchedule {
    expires_at: Duration,
    poll_at: Duration,
    interval_seconds: i64,
}

impl PollSchedule {
    /// Begin when the device-code reply arrives. All clock readings and deadlines use
    /// the same caller-supplied time origin. Durations retain subsecond precision.
    pub fn new(now: Duration, expires_in_seconds: i64, interval_seconds: i64) -> Self {
        let expires_at = now.saturating_add(Self::delay(expires_in_seconds));
        Self::schedule(now, expires_at, interval_seconds)
    }

    /// Plan the next wake or admit a poll. Recheck at wake and immediately before
    /// sending. At the expiration deadline the caller must stop without sending.
    pub fn next(
        &self,
        now: Duration,
        status: AttemptStatus,
    ) -> Result<NextPoll, PollFailure<'static>> {
        status.check_current()?;
        if now >= self.expires_at {
            return Err(PollFailure::ExpiredToken);
        }
        if now < self.poll_at {
            return Ok(NextPoll::WaitUntil(self.poll_at.min(self.expires_at)));
        }
        Ok(NextPoll::SendPoll)
    }

    /// Consume the schedule used to dispatch this poll. Call once with the matching
    /// response and its receipt time while serializing the attempt with cancellation.
    /// The code deadline fences new polls. A current in-flight token or error can
    /// still be handled after that deadline, as in the Swift device flow.
    pub fn complete<'a>(
        self,
        now: Duration,
        status: AttemptStatus,
        reply: PollReply<'a>,
    ) -> Result<PollOutcome, PollFailure<'a>> {
        status.check_current()?;
        let PollReply::Error {
            error,
            interval_seconds,
        } = reply
        else {
            return Ok(PollOutcome::ValidateAccount);
        };
        let code = error.code.trim();
        let next_interval = match code {
            "authorization_pending" => self.interval_seconds.max(1),
            "slow_down" => {
                let minimum = self.interval_seconds.saturating_add(5);
                interval_seconds.unwrap_or(minimum).max(minimum)
            }
            "expired_token" | "token_expired" => return Err(PollFailure::ExpiredToken),
            "access_denied" => {
                return Err(PollFailure::AccessDenied {
                    description: error.description,
                    documentation_url: error.documentation_url,
                });
            }
            "device_flow_disabled" => return Err(PollFailure::DeviceFlowDisabled),
            "incorrect_client_credentials" => return Err(PollFailure::IncorrectClientCredentials),
            "incorrect_device_code" => return Err(PollFailure::IncorrectDeviceCode),
            "unsupported_grant_type" => return Err(PollFailure::UnsupportedGrantType),
            "" => return Err(PollFailure::TokenExchangeFailed(error)),
            _ => {
                return Err(PollFailure::AuthorizationFailed(OAuthError {
                    code,
                    ..error
                }));
            }
        };
        if now >= self.expires_at {
            return Err(PollFailure::ExpiredToken);
        }
        Ok(PollOutcome::Pending(Self::schedule(
            now,
            self.expires_at,
            next_interval,
        )))
    }

    fn schedule(now: Duration, expires_at: Duration, interval_seconds: i64) -> Self {
        Self {
            expires_at,
            poll_at: now.saturating_add(Self::delay(interval_seconds)),
            interval_seconds,
        }
    }

    fn delay(seconds: i64) -> Duration {
        Duration::from_secs(seconds.max(0) as u64)
    }
}
