//! Device authorization effects for a single provisional attempt.

use super::{AttemptStatus, NextPoll, OAuthError, PollFailure, PollOutcome, PollReply, PollSchedule};
use crate::json::{self, Value};
use std::fmt::Write;
use std::time::Duration;

pub const MAX_RESPONSE_BYTES: usize = 32 * 1024;
const MAX_FIELD_BYTES: usize = 2048;
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    DeviceCode,
    Token,
    Account,
}

impl RequestKind {
    pub fn path(self) -> &'static str {
        match self {
            Self::DeviceCode => "/login/device/code",
            Self::Token => "/login/oauth/access_token",
            Self::Account => "/user",
        }
    }

    pub fn method(self) -> &'static str {
        match self {
            Self::DeviceCode | Self::Token => "POST",
            Self::Account => "GET",
        }
    }
}

/// Private effect. The form body or authorization header can contain a credential.
pub struct Request {
    pub ticket: u64,
    pub kind: RequestKind,
    pub form: Option<String>,
    pub authorization: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Prompt {
    pub user_code: String,
    pub verification_uri: String,
}

pub enum Action {
    Send(Request),
    WaitUntil(Duration),
    InFlight,
    Ready,
    Finished,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Progress {
    ShowPrompt(Prompt),
    Pending,
    ValidateAccount,
    Ready,
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    InvalidConfiguration,
    InvalidResponse,
    HttpStatus(u16),
    Expired,
    AccessDenied,
    DeviceFlowDisabled,
    IncorrectClientCredentials,
    IncorrectDeviceCode,
    UnsupportedGrantType,
    AuthorizationFailed,
    InvalidToken,
    UnresolvedAccount,
    Cancelled,
    Superseded,
}

/// Private token fields. Expirations use the same time origin as the attempt.
pub struct Credential {
    pub access_token: String,
    pub token_type: String,
    pub scopes: Vec<String>,
    pub refresh_token: Option<String>,
    pub access_expires_at: Option<Duration>,
    pub refresh_expires_at: Option<Duration>,
}

/// A provisional credential whose login was resolved with that exact token.
pub struct Session {
    pub credential: Credential,
    pub login: String,
}

struct Challenge {
    device_code: String,
    schedule: PollSchedule,
}

enum Phase {
    Begin { scope: String },
    Starting(u64),
    Waiting(Challenge),
    Polling(u64, Challenge),
    Validate(Credential),
    Validating(u64, Credential),
    Ready(Session),
    Finished,
}

/// The driver owns one attempt. Callers bind it to a verified peer, serialize
/// calls, and retire it before a replacement attempt or on transport loss.
pub struct Attempt {
    client_id: String,
    next_ticket: u64,
    phase: Phase,
}

impl Attempt {
    pub fn new(client_id: &str, scopes: &[&str]) -> Result<Self, Failure> {
        let client_id = client_id.trim();
        if client_id.is_empty() || client_id.len() > MAX_FIELD_BYTES {
            return Err(Failure::InvalidConfiguration);
        }
        let mut unique = Vec::new();
        let mut scope = String::new();
        for item in scopes.iter().map(|value| value.trim()).filter(|value| !value.is_empty()) {
            if unique.contains(&item) {
                continue;
            }
            if item.len() >= MAX_FIELD_BYTES - scope.len() {
                return Err(Failure::InvalidConfiguration);
            }
            if !scope.is_empty() {
                scope.push(' ');
            }
            scope.push_str(item);
            unique.push(item);
        }
        Ok(Self {
            client_id: client_id.to_owned(),
            next_ticket: 1,
            phase: Phase::Begin { scope },
        })
    }

    /// Ask for the next effect. At most one request can be outstanding.
    pub fn advance(&mut self, now: Duration) -> Result<Action, Failure> {
        match std::mem::replace(&mut self.phase, Phase::Finished) {
            Phase::Begin { scope } => {
                let mut form = form_field("client_id", &self.client_id);
                if !scope.is_empty() {
                    form.push('&');
                    form.push_str(&form_field("scope", &scope));
                }
                let request = self.request(RequestKind::DeviceCode, Some(form), None);
                self.phase = Phase::Starting(request.ticket);
                Ok(Action::Send(request))
            }
            Phase::Waiting(challenge) => match challenge.schedule.next(now, AttemptStatus::Current).map_err(map_failure)? {
                NextPoll::WaitUntil(deadline) => {
                    self.phase = Phase::Waiting(challenge);
                    Ok(Action::WaitUntil(deadline))
                }
                NextPoll::SendPoll => {
                    let form = [
                        form_field("client_id", &self.client_id),
                        form_field("device_code", &challenge.device_code),
                        form_field("grant_type", DEVICE_GRANT),
                    ].join("&");
                    let request = self.request(RequestKind::Token, Some(form), None);
                    self.phase = Phase::Polling(request.ticket, challenge);
                    Ok(Action::Send(request))
                }
            },
            Phase::Validate(credential) => {
                // GitHubCore builds the REST header using the Bearer scheme.
                let header = format!("Bearer {}", credential.access_token);
                let request = self.request(RequestKind::Account, None, Some(header));
                self.phase = Phase::Validating(request.ticket, credential);
                Ok(Action::Send(request))
            }
            phase => {
                let action = match phase {
                    Phase::Ready(_) => Action::Ready,
                    Phase::Finished => Action::Finished,
                    _ => Action::InFlight,
                };
                self.phase = phase;
                Ok(action)
            }
        }
    }

    /// Feed a response to the matching effect. Late and repeated completions
    /// cannot change state. Zero denotes a transport failure from the host.
    pub fn complete(
        &mut self, ticket: u64, now: Duration, status: u16, body: &[u8],
    ) -> Result<Progress, Failure> {
        let active = match self.phase {
            Phase::Starting(active) | Phase::Polling(active, _) | Phase::Validating(active, _) => active,
            _ => return Ok(Progress::Ignored),
        };
        if active != ticket {
            return Ok(Progress::Ignored);
        }
        let phase = std::mem::replace(&mut self.phase, Phase::Finished);
        if !(200..300).contains(&status) {
            return Err(Failure::HttpStatus(status));
        }
        let response = json::parse(body, MAX_RESPONSE_BYTES).map_err(|_| Failure::InvalidResponse)?;
        if response.as_object().is_none() {
            return Err(Failure::InvalidResponse);
        }
        let (phase, progress) = match phase {
            Phase::Starting(_) => {
                let challenge = Challenge {
                    device_code: required_text(&response, "device_code")?.to_owned(),
                    schedule: PollSchedule::new(
                        now, required_integer(&response, "expires_in")?, required_integer(&response, "interval")?,
                    ),
                };
                let prompt = Prompt {
                    user_code: required_text(&response, "user_code")?.to_owned(),
                    verification_uri: required_text(&response, "verification_uri")?.to_owned(),
                };
                (Phase::Waiting(challenge), Progress::ShowPrompt(prompt))
            }
            Phase::Polling(_, challenge) => self.poll_reply(challenge, now, &response)?,
            Phase::Validating(_, credential) => {
                let login = required_text(&response, "login")?.trim();
                if login.is_empty() {
                    return Err(Failure::UnresolvedAccount);
                }
                (Phase::Ready(Session { credential, login: login.to_owned() }), Progress::Ready)
            }
            _ => unreachable!("only the matching in-flight phase can complete"),
        };
        self.phase = phase;
        Ok(progress)
    }

    /// Take the validated session once. The app still has to persist it and
    /// authorize installation through its existing session transition.
    pub fn take_session(&mut self) -> Option<Session> {
        if !matches!(self.phase, Phase::Ready(_)) {
            return None;
        }
        let Phase::Ready(session) = std::mem::replace(&mut self.phase, Phase::Finished) else {
            return None;
        };
        Some(session)
    }

    pub fn retire(&mut self) {
        self.phase = Phase::Finished;
    }

    fn request(&mut self, kind: RequestKind, form: Option<String>, authorization: Option<String>) -> Request {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        Request { ticket, kind, form, authorization }
    }

    fn poll_reply(
        &self, challenge: Challenge, now: Duration, response: &Value,
    ) -> Result<(Phase, Progress), Failure> {
        if let Some(code) = optional_text(response, "error")? {
            let reply = PollReply::Error {
                error: OAuthError {
                    code,
                    description: optional_text(response, "error_description")?,
                    documentation_url: optional_text(response, "error_uri")?,
                },
                interval_seconds: optional_integer(response, "interval")?,
            };
            return match challenge.schedule.complete(now, AttemptStatus::Current, reply).map_err(map_failure)? {
                PollOutcome::Pending(schedule) => Ok((
                    Phase::Waiting(Challenge { schedule, ..challenge }),
                    Progress::Pending,
                )),
                PollOutcome::ValidateAccount => Err(Failure::InvalidResponse),
            };
        }
        let credential = credential(response, now)?;
        match challenge.schedule.complete(now, AttemptStatus::Current, PollReply::TokenReady).map_err(map_failure)? {
            PollOutcome::ValidateAccount => Ok((Phase::Validate(credential), Progress::ValidateAccount)),
            PollOutcome::Pending(_) => Err(Failure::InvalidResponse),
        }
    }
}

fn credential(response: &Value, now: Duration) -> Result<Credential, Failure> {
    let access_token = required_text(response, "access_token").map_err(|_| Failure::InvalidToken)?;
    let token_type = required_text(response, "token_type").map_err(|_| Failure::InvalidToken)?;
    if !token_type.eq_ignore_ascii_case("bearer") || !access_token.bytes().all(|byte| (33..=126).contains(&byte)) {
        return Err(Failure::InvalidToken);
    }
    let expiry = |name| -> Result<_, Failure> {
        Ok(optional_integer(response, name)?
            .filter(|value| *value > 0)
            .map(|value| now.saturating_add(Duration::from_secs(value as u64))))
    };
    Ok(Credential {
        access_token: access_token.to_owned(),
        token_type: token_type.to_owned(),
        scopes: optional_text(response, "scope")?.unwrap_or("")
            .split(|ch: char| ch == ',' || ch.is_whitespace())
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect(),
        refresh_token: optional_text(response, "refresh_token")?.map(str::to_owned),
        access_expires_at: expiry("expires_in")?,
        refresh_expires_at: expiry("refresh_token_expires_in")?,
    })
}

fn optional_text<'a>(response: &'a Value, key: &str) -> Result<Option<&'a str>, Failure> {
    field(response, key)
        .map(|value| value.as_str().filter(|text| text.len() <= MAX_FIELD_BYTES).ok_or(Failure::InvalidResponse))
        .transpose()
}

fn required_text<'a>(response: &'a Value, key: &str) -> Result<&'a str, Failure> {
    optional_text(response, key)?.filter(|value| !value.is_empty()).ok_or(Failure::InvalidResponse)
}

fn optional_integer(response: &Value, key: &str) -> Result<Option<i64>, Failure> {
    field(response, key)
        .map(|value| value.as_i64().ok_or(Failure::InvalidResponse))
        .transpose()
}

fn required_integer(response: &Value, key: &str) -> Result<i64, Failure> {
    optional_integer(response, key)?.ok_or(Failure::InvalidResponse)
}

fn field<'a>(response: &'a Value, key: &str) -> Option<&'a Value> {
    response.get(key).filter(|value| !value.is_null())
}

fn form_field(name: &str, value: &str) -> String {
    let mut field = format!("{name}=");
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            field.push(char::from(byte));
        } else {
            write!(field, "%{byte:02X}").expect("writing to a String is infallible");
        }
    }
    field
}

fn map_failure(failure: PollFailure<'_>) -> Failure {
    match failure {
        PollFailure::Cancelled => Failure::Cancelled,
        PollFailure::Superseded => Failure::Superseded,
        PollFailure::ExpiredToken => Failure::Expired,
        PollFailure::AccessDenied { .. } => Failure::AccessDenied,
        PollFailure::DeviceFlowDisabled => Failure::DeviceFlowDisabled,
        PollFailure::IncorrectClientCredentials => Failure::IncorrectClientCredentials,
        PollFailure::IncorrectDeviceCode => Failure::IncorrectDeviceCode,
        PollFailure::UnsupportedGrantType => Failure::UnsupportedGrantType,
        PollFailure::AuthorizationFailed(_) | PollFailure::TokenExchangeFailed(_) => Failure::AuthorizationFailed,
    }
}
