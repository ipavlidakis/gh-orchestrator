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
