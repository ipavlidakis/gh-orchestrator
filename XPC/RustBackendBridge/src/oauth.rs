use crate::{Bytes, FATAL, INVALID, OK, SMALL};
use gh_rust_github_core::oauth::device::{Action, Attempt, Failure, Progress, MAX_RESPONSE_BYTES};
use std::mem::size_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

const VERSION: u32 = 1;
const BUFFER_SIZE: usize = 32 * 1024;
const ADVANCE: u32 = 1;
const COMPLETE: u32 = 2;
const TAKE_SESSION: u32 = 3;
const HTTP: u32 = 1;
const WAIT: u32 = 2;
const PROMPT: u32 = 3;
const PROGRESS: u32 = 4;
const READY: u32 = 5;
const SESSION: u32 = 6;
const FAILURE: u32 = 7;
const INACTIVE: u32 = 8;
const MAX_CLIENT_ID_BYTES: usize = 256;
const MAX_SCOPE_BYTES: usize = 2_047;
const MAX_SCOPES: usize = 32;

#[derive(Default)]
#[repr(C)]
pub struct OAuthEvent {
    ticket: u64,
    milliseconds: u64,
    refresh_expiry: u64,
    tag: u32,
    code: u32,
    first: u32,
    second: u32,
    third: u32,
    fourth: u32,
    fifth: u32,
}

impl OAuthEvent {
    fn write(
        &mut self, tag: u32, fields: [&str; 5], buffer: &mut [u8],
    ) -> u32 {
        let length: usize = fields.iter().map(|field| field.len()).sum();
        if length > buffer.len() {
            return FATAL;
        }
        let mut offset = 0;
        for field in fields {
            buffer[offset..offset + field.len()].copy_from_slice(field.as_bytes());
            offset += field.len();
        }
        self.tag = tag;
        [self.first, self.second, self.third, self.fourth, self.fifth] =
            fields.map(|field| field.len() as u32);
        OK
    }

    fn failure(&mut self, failure: Failure) -> u32 {
        self.tag = FAILURE;
        self.code = match failure {
            Failure::Expired => 1,
            Failure::AccessDenied => 2,
            Failure::InvalidResponse | Failure::InvalidToken | Failure::UnresolvedAccount => 3,
            Failure::HttpStatus(401 | 403) => 4,
            Failure::HttpStatus(_) => 5,
            _ => 4,
        };
        OK
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gh_oauth_fixture_create(version: u32, event_size: u32) -> *mut Attempt {
    if version != VERSION || event_size as usize != size_of::<OAuthEvent>() {
        return std::ptr::null_mut();
    }
    Attempt::new("rust-oauth-fixture", &["repo"])
        .map(|attempt| Box::into_raw(Box::new(attempt)))
        .unwrap_or(std::ptr::null_mut())
}

/// Copies the configured public OAuth inputs into a new device attempt.
///
/// # Safety
/// Nonempty byte slices must point to readable buffers for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_oauth_create_configured(
    version: u32, event_size: u32, client_id: Bytes, scopes: Bytes,
) -> *mut Attempt {
    if version != VERSION || event_size as usize != size_of::<OAuthEvent>() {
        return std::ptr::null_mut();
    }
    let configuration = unsafe {
        client_id.view(MAX_CLIENT_ID_BYTES).zip(scopes.view(MAX_SCOPE_BYTES))
    };
    configuration.and_then(|(client_id, scopes)| configured_attempt(client_id, scopes))
        .map_or(std::ptr::null_mut(), |attempt| Box::into_raw(Box::new(attempt)))
}

fn configured_attempt(client_id: &[u8], scopes: &[u8]) -> Option<Attempt> {
    if client_id.is_empty() || !client_id.iter().all(u8::is_ascii_alphanumeric) {
        return None;
    }
    let client_id = std::str::from_utf8(client_id).ok()?;
    let scopes: Vec<_> = std::str::from_utf8(scopes).ok()?.split_ascii_whitespace().collect();
    if scopes.len() > MAX_SCOPES || scopes.iter().any(|scope| {
        !scope.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'_' | b'-'))
    }) {
        return None;
    }
    Attempt::new(client_id, &scopes).ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_oauth_fixture_destroy(handle: *mut Attempt) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_oauth_fixture_step(
    handle: *mut Attempt,
    command: u32,
    ticket: u64,
    now_ms: u64,
    status: u32,
    body: Bytes,
    output: *mut OAuthEvent,
    buffer: *mut u8,
    capacity: u32,
) -> u32 {
    if handle.is_null() || output.is_null() || buffer.is_null() {
        return INVALID;
    }
    if (capacity as usize) < BUFFER_SIZE {
        return SMALL;
    }
    let Some(body) = (unsafe { body.view(MAX_RESPONSE_BYTES) }) else {
        return INVALID;
    };
    let Ok(status) = u16::try_from(status) else {
        return INVALID;
    };
    let now = Duration::from_millis(now_ms);
    let attempt = unsafe { &mut *handle };
    let event = unsafe { &mut *output };
    *event = OAuthEvent::default();
    let buffer = unsafe { std::slice::from_raw_parts_mut(buffer, BUFFER_SIZE) };
    match catch_unwind(AssertUnwindSafe(|| {
        step(attempt, command, ticket, now, status, body, event, buffer)
    })) {
        Ok(OK) => OK,
        Ok(INVALID) => INVALID,
        _ => {
            attempt.retire();
            FATAL
        }
    }
}

fn step(
    attempt: &mut Attempt, command: u32, ticket: u64, now: Duration, status: u16,
    body: &[u8], event: &mut OAuthEvent, buffer: &mut [u8],
) -> u32 {
    match command {
        ADVANCE => match attempt.advance(now) {
            Ok(Action::Send(request)) => {
                event.ticket = request.ticket;
                event.write(HTTP, [
                    request.kind.method(), request.kind.path(),
                    request.form.as_deref().unwrap_or(""),
                    request.authorization.as_deref().unwrap_or(""),
                    "",
                ], buffer)
            }
            Ok(Action::WaitUntil(wake)) => {
                event.tag = WAIT;
                event.milliseconds = milliseconds(Some(wake));
                OK
            }
            Ok(Action::Ready) => {
                event.tag = READY;
                OK
            }
            Ok(Action::InFlight | Action::Finished) => {
                event.tag = INACTIVE;
                OK
            }
            Err(error) => event.failure(error),
        },
        COMPLETE => match attempt.complete(ticket, now, status, body) {
            Ok(Progress::ShowPrompt(prompt)) => {
                event.write(PROMPT, [&prompt.user_code, &prompt.verification_uri, "", "", ""], buffer)
            }
            Ok(progress) => {
                event.tag = match progress {
                    Progress::Pending | Progress::ValidateAccount => PROGRESS,
                    Progress::Ready => READY,
                    _ => INACTIVE,
                };
                OK
            }
            Err(error) => event.failure(error),
        },
        TAKE_SESSION => {
            let Some(session) = attempt.take_session() else {
                event.tag = INACTIVE;
                return OK;
            };
            let credential = session.credential;
            event.milliseconds = milliseconds(credential.access_expires_at);
            event.refresh_expiry = milliseconds(credential.refresh_expires_at);
            event.write(SESSION, [
                &credential.access_token, &credential.token_type,
                &credential.scopes.join(" "), &session.login,
                credential.refresh_token.as_deref().unwrap_or(""),
            ], buffer)
        }
        _ => INVALID,
    }
}

fn milliseconds(deadline: Option<Duration>) -> u64 {
    deadline.map_or(u64::MAX, |value| {
        u64::try_from(value.as_millis()).unwrap_or(u64::MAX - 1).min(u64::MAX - 1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_oauth_emits_the_app_client_and_scopes_without_a_bearer() {
        let version = VERSION;
        let event_size = size_of::<OAuthEvent>() as u32;
        fn bytes(value: &[u8]) -> Bytes {
            Bytes { bytes: value.as_ptr(), count: value.len() as u32 }
        }
        for (client_id, scopes) in [
            (b"".as_slice(), b"repo".as_slice()),
            (b"client+injected=1".as_slice(), b"repo".as_slice()),
            (b"fixtureClient".as_slice(), b"repo&client_id=other".as_slice()),
            (b"fixtureClient".as_slice(), b"\xFF".as_slice()),
        ] {
            let handle = unsafe { gh_oauth_create_configured(version, event_size, bytes(client_id), bytes(scopes)) };
            assert!(handle.is_null());
        }
        let handle = unsafe {
            gh_oauth_create_configured(version, event_size, bytes(b"fixtureClient"), bytes(b"repo read:org repo"))
        };
        assert!(!handle.is_null());
        let mut event = OAuthEvent::default();
        let mut buffer = vec![0; BUFFER_SIZE];
        let status = unsafe {
            gh_oauth_fixture_step(handle, ADVANCE, 0, 0, 0, bytes(b""), &mut event, buffer.as_mut_ptr(), BUFFER_SIZE as u32)
        };
        unsafe { gh_oauth_fixture_destroy(handle) };
        assert_eq!((status, event.tag, event.fourth, event.fifth), (OK, HTTP, 0, 0));
        let length = (event.first + event.second + event.third) as usize;
        assert_eq!(&buffer[..length], b"POST/login/device/codeclient_id=fixtureClient&scope=repo%20read%3Aorg");
    }
}
