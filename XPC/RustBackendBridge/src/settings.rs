mod codec;

use super::{Bridge, Bytes, Command, FULL, INVALID, MAX_BODY, MAX_SETTINGS_BODY, OK, STALE, Scope};
use gh_rust_github_core::reads::{Completion, Origin, Partition, ReadError};
use gh_rust_github_core::dashboard_details::DetailUrlParts;
use gh_rust_github_core::denial::Denial;
use gh_rust_github_core::json::{Value, parse};
use gh_rust_github_core::settings_catalog::driver::{
    SettingsDriver, SettingsEndpoints, SettingsError, SettingsId, SettingsPlatform,
    SettingsTerminal,
};
use gh_rust_github_core::settings_catalog::response::FieldConversions;
use gh_rust_github_core::settings_catalog::{CatalogCollation, CatalogError};
use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Arc;
use std::time::SystemTime;

pub(super) const MAX_INPUT: usize = 4096;
/// Holds 5,000 repositories with the longest names that GitHub allows.
const MAX_RESULT: usize = 1024 * 1024;
pub(super) const MAX_PENDING: usize = 4;
pub(super) const MAX_ATTEMPTS: usize = 8 * MAX_PENDING;

pub(super) fn dashboard_instant(seconds: i64, nanos: u32) -> Option<SystemTime> {
    codec::instant(seconds, nanos)
}

pub(super) fn dashboard_time_bytes(time: SystemTime) -> Option<[u8; 12]> {
    codec::time_bytes(time)
}

const INVALID_REPOSITORY: u32 = 12;
const HTTP_STATUS: u32 = 13;
const ACCESS_DENIED: u32 = 24;

pub(super) struct Runtime {
    driver: SettingsDriver,
    pending: BTreeMap<SettingsId, (Scope, u64)>,
}

impl Runtime {
    pub(super) fn new(origin: Origin) -> Self {
        Self {
            driver: SettingsDriver::new(SettingsEndpoints {
                rest_origin: origin.clone(),
                rest_base_path: String::new(),
                graphql_origin: origin,
                graphql_target: "/graphql".into(),
                maximum_response_bytes: MAX_SETTINGS_BODY,
            }),
            pending: BTreeMap::new(),
        }
    }
}

impl Bridge {
    pub(super) fn synchronize_settings(&mut self, command: &Command) {
        let Some(runtime) = &mut self.settings else {
            return;
        };
        let terminals = runtime.driver.synchronize(&mut self.coordinator);
        for terminal in terminals {
            self.settings_terminal(terminal, command, false);
        }
    }

    pub(super) fn submit_settings(
        &mut self,
        command: &Command,
        bytes: &[u8],
        callbacks: Callbacks,
    ) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) || command.token == 0 {
            return STALE;
        }
        let runtime = self.settings.as_mut().expect("installed Settings runtime");
        if runtime.pending.len() >= MAX_PENDING
            || runtime
                .pending
                .values()
                .any(|&(_, token)| token == command.token)
        {
            return FULL;
        }
        let operation = match codec::decode(bytes) {
            Ok(operation) => operation,
            Err(codec::InputError::Malformed) => return INVALID,
            Err(codec::InputError::Repository) => {
                self.state.entered += 1;
                self.emit_terminal(scope, command.token, INVALID_REPOSITORY, 0, Arc::from([]));
                return OK;
            }
        };
        let Some(read_scope) = self.coordinator.scope(Partition::Authenticated) else {
            return STALE;
        };
        let Ok(id) = runtime.driver.queue(read_scope, operation) else {
            return STALE;
        };
        runtime.pending.insert(id, (scope, command.token));
        self.state.entered += 1;
        let platform = callbacks.operation(command.token);
        if let Some(terminal) = runtime.driver.admit(&mut self.coordinator, id, &platform) {
            self.settings_terminal(terminal, command, false);
        }
        OK
    }

    pub(super) fn cancel_settings(&mut self, command: &Command) -> u32 {
        let runtime = self.settings.as_mut().expect("installed Settings runtime");
        let Some((&id, _)) = runtime
            .pending
            .iter()
            .find(|&(_, identity)| *identity == (command.scope, command.token))
        else {
            return STALE;
        };
        if let Some(terminal) = runtime.driver.cancel(&mut self.coordinator, id) {
            self.settings_terminal(terminal, command, false);
        }
        OK
    }

    pub(super) fn finish_settings(
        &mut self,
        completion: &Completion,
        command: &Command,
        overflow: bool,
        callbacks: Callbacks,
    ) {
        let runtime = self.settings.as_mut().expect("installed Settings runtime");
        let Some(id) = runtime.driver.operation_for(completion) else {
            return;
        };
        let &(_, token) = runtime.pending.get(&id).expect("owned Settings subscriber");
        let platform = callbacks.operation(token);
        if let Some(mut terminal) =
            runtime
                .driver
                .complete(&mut self.coordinator, completion, &platform)
        {
            if terminal.result.is_ok() && platform.failed.get() {
                terminal.result = Err(SettingsError::Catalog(CatalogError::InvalidResponse));
            }
            self.settings_terminal(terminal, command, overflow);
        }
    }

    fn settings_terminal(&mut self, terminal: SettingsTerminal, command: &Command, overflow: bool) {
        let runtime = self.settings.as_mut().expect("installed Settings runtime");
        let (scope, token) = runtime
            .pending
            .remove(&terminal.id)
            .expect("owned Settings terminal");
        let code = match terminal.result {
            Ok(_)
                if !self.coordinator.is_current(terminal.scope)
                    || self.wire.borrow().scope != Some(scope) =>
            {
                1
            }
            Ok(result) => {
                if let Some(bytes) = codec::encode(result, MAX_RESULT) {
                    self.emit_terminal(scope, token, 0, 0, bytes.into());
                    return;
                }
                4
            }
            Err(SettingsError::Read(ReadError::HttpStatus(403))) if self.denial.is_some() => {
                let reason = match self.denial.unwrap() {
                    Denial::OAuthAppRestricted => 1,
                    Denial::SamlRequired => 2,
                    Denial::IpNotAllowed => 3,
                };
                self.emit_terminal(scope, token, ACCESS_DENIED, reason, Arc::from([]));
                return;
            }
            Err(SettingsError::Read(ReadError::HttpStatus(status))) if status != 401 => {
                self.emit_terminal(scope, token, HTTP_STATUS, u64::from(status), Arc::from([]));
                return;
            }
            Err(SettingsError::Read(ReadError::UnmatchedNotModified)) => 8,
            Err(SettingsError::Read(error)) => {
                return self.terminal(scope, token, Err(error), command, overflow);
            }
            Err(SettingsError::Unauthenticated) => 3,
            Err(SettingsError::ScopeMismatch) => 1,
            Err(SettingsError::Catalog(CatalogError::InvalidRepository)) => INVALID_REPOSITORY,
            Err(SettingsError::Catalog(CatalogError::Unavailable)) => 2,
            Err(_) => 8,
        };
        self.emit_terminal(scope, token, code, 0, Arc::from([]));
    }
}

#[repr(C)]
#[derive(Default)]
pub struct PlatformResult {
    pub(crate) value: i64,
    pub(crate) nanos: u32,
    pub(crate) count: u32,
}

pub type Conversion = unsafe extern "C" fn(
    *mut c_void,
    u64,
    u32,
    Bytes,
    Bytes,
    *mut u8,
    u32,
    *mut PlatformResult,
) -> u32;

#[derive(Clone, Copy)]
pub(super) struct Callbacks {
    pub(super) convert: Conversion,
    pub(super) context: *mut c_void,
}

impl Callbacks {
    pub(super) fn operation(self, token: u64) -> Platform {
        Platform {
            callbacks: self,
            token,
            failed: Cell::new(false),
        }
    }
}

pub(super) struct Platform {
    callbacks: Callbacks,
    token: u64,
    failed: Cell<bool>,
}

impl Platform {
    pub(super) fn viewer_identity(&self, value: &str) -> String {
        self.text(9, value).unwrap_or_else(|| {
            self.failed.set(true);
            String::new()
        })
    }

    pub(super) fn conversion_failed(&self) -> bool {
        self.failed.get()
    }

    pub(super) fn scheduler_name(&self, value: &str) -> String {
        self.text(9, value).unwrap_or_default()
    }

    pub(super) fn dashboard_url_parts(&self, value: &str) -> Option<DetailUrlParts> {
        let bytes = self.text(8, value)?;
        let parts = parse(bytes.as_bytes(), MAX_BODY).ok()?;
        let optional_text = |name| parts.get(name).and_then(Value::as_str).map(str::to_owned);
        let port = match parts.get("port") {
            Some(value) => Some(u16::try_from(value.as_i64()?).ok()?),
            None => None,
        };
        Some(DetailUrlParts {
            scheme: optional_text("scheme"),
            host: optional_text("host"),
            port,
            has_user_info: parts.get("hasUserInfo")?.as_bool()?,
            path: parts.get("path")?.as_str()?.to_owned(),
            encoded_path: parts.get("encodedPath")?.as_str()?.to_owned(),
        })
    }

    fn call(
        &self,
        tag: u32,
        first: &[u8],
        second: &[u8],
        output: &mut [u8],
    ) -> Option<PlatformResult> {
        let bytes = |data: &[u8]| Bytes {
            bytes: data.as_ptr(),
            count: data.len() as u32,
        };
        let mut result = PlatformResult::default();
        // The serialized host keeps the callback and context alive for this apply call.
        let status = unsafe {
            (self.callbacks.convert)(
                self.callbacks.context,
                self.token,
                tag,
                bytes(first),
                bytes(second),
                output.as_mut_ptr(),
                output.len() as u32,
                &mut result,
            )
        };
        match status {
            0 if result.count as usize <= output.len() => Some(result),
            1 => None,
            _ => {
                self.failed.set(true);
                None
            }
        }
    }

    fn text(&self, tag: u32, value: &str) -> Option<String> {
        let size = (value.len() * 4 + 32).min(MAX_BODY);
        let mut output = vec![0; size];
        let result = self.call(tag, value.as_bytes(), &[], &mut output)?;
        output.truncate(result.count as usize);
        String::from_utf8(output).ok()
    }

    fn compare(&self, tag: u32, left: &str, right: &str) -> Ordering {
        if let Some(result) = self.call(tag, left.as_bytes(), right.as_bytes(), &mut []) {
            if (-1..=1).contains(&result.value) {
                return result.value.cmp(&0);
            }
        }
        self.failed.set(true);
        Ordering::Equal
    }
}

impl FieldConversions for Platform {
    fn date(&self, value: &str) -> Option<SystemTime> {
        let result = self.call(1, value.as_bytes(), &[], &mut [])?;
        codec::instant(result.value, result.nanos)
    }

    fn url(&self, value: &str) -> Option<String> {
        self.text(2, value)
    }
}

impl CatalogCollation for Platform {
    fn repositories(&self, left: &str, right: &str) -> Ordering {
        self.compare(3, left, right)
    }

    fn display_names(&self, left: &str, right: &str) -> Ordering {
        self.compare(4, left, right)
    }

    fn name_key(&self, value: &str) -> String {
        self.text(5, value).unwrap_or_else(|| {
            self.failed.set(true);
            String::new()
        })
    }
}

impl SettingsPlatform for Platform {
    fn day_start(&self, time: SystemTime) -> SystemTime {
        let converted = codec::time_bytes(time)
            .and_then(|bytes| self.call(7, &bytes, &[], &mut []))
            .and_then(|result| codec::instant(result.value, result.nanos));
        converted.unwrap_or_else(|| {
            self.failed.set(true);
            time
        })
    }

    fn equal_job_names(&self, left: &str, right: &str) -> bool {
        self.compare(6, left, right) == Ordering::Equal
    }
}
