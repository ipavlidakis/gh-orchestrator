#![cfg(target_os = "macos")]

#[allow(dead_code)] // Some status constants are consumed only by the native host.
mod abi;

use gh_backend::{Backend, Completion, Message, Scope, ScopeId, Ticket, dashboard};
use gh_models::dashboard::{Authority, BackendFailure};
use serde_json::{Value, json};
use std::{ffi::c_void, rc::Rc};
use uuid::Uuid;

/// Main-thread client for the Swift host registered by the app.
pub struct MacBackend {
    host: abi::Host,
    serial: u64,
}

impl MacBackend {
    pub fn new(host: u64) -> Self {
        Self {
            host: abi::Host(host),
            serial: 0,
        }
    }
}

impl Backend for MacBackend {
    fn open(&self, scope: Scope) -> Option<ScopeId> {
        let wire = scope.wire().to_string();
        let mut native = abi::ROOT_SCOPE;
        let status = unsafe {
            abi::gh_frontend_backend_v1_open(self.host, wire.as_ptr(), wire.len(), &mut native)
        };
        (status == abi::ACCEPTED).then_some(ScopeId(native.0))
    }

    fn submit(
        &mut self,
        scope: ScopeId,
        authority: Option<Authority>,
        command: Value,
        completion: Completion,
    ) -> Option<Ticket> {
        self.serial = self.serial.checked_add(1)?;
        let request = abi::Request(self.serial);
        let wire = json!({
            "authority": authority.map(|authority| Uuid::from_bytes(authority.0)),
            "request": command
        })
        .to_string();
        let context = Rc::into_raw(Rc::new(completion));
        let result = unsafe {
            abi::gh_frontend_backend_v1_submit(
                self.host,
                abi::Scope(scope.0),
                request,
                wire.as_ptr(),
                wire.len(),
                context.cast_mut().cast(),
                Some(receive),
            )
        };
        if result == abi::ACCEPTED {
            Some(Ticket(request.0))
        } else {
            // The native ABI never invokes a rejected request's callback.
            drop(unsafe { Rc::from_raw(context) });
            None
        }
    }

    fn cancel(&self, ticket: Ticket) {
        unsafe { abi::gh_frontend_backend_v1_cancel(self.host, abi::Request(ticket.0)) };
    }

    fn close(&self, scope: ScopeId) {
        unsafe { abi::gh_frontend_backend_v1_close(self.host, abi::Scope(scope.0)) };
    }

    fn shutdown(&self) {
        unsafe { abi::gh_frontend_backend_v1_shutdown(self.host) };
    }
}

unsafe extern "C" fn receive(
    context: *mut c_void,
    id: abi::Request,
    kind: u32,
    bytes: *const u8,
    count: usize,
) {
    // The host keeps the buffer alive through delivery and sends one terminal callback.
    let bytes = unsafe { std::slice::from_raw_parts(bytes, count) };
    let context = context.cast::<Completion>();
    let ticket = Ticket(id.0);
    if kind == abi::DEVICE_PROMPT {
        if let Ok(prompt) = serde_json::from_slice(bytes) {
            // A prompt handler may cancel or shut down, so retain it across the call.
            unsafe { Rc::increment_strong_count(context) };
            let callback = unsafe { Rc::from_raw(context) };
            callback(ticket, Message::Prompt(prompt), None);
        }
        return;
    }
    let callback = unsafe { Rc::from_raw(context) };
    let mut failure = None;
    let message = match kind {
        abi::SUCCESS => serde_json::from_slice(bytes).ok().map(Message::Success),
        abi::FAILURE => {
            failure = serde_json::from_slice(bytes).ok();
            failure
                .as_ref()
                .map(|value| Message::Failure(dashboard::failure(value)))
        }
        _ => None,
    };
    callback(
        ticket,
        message.unwrap_or(Message::Failure(BackendFailure::Unavailable)),
        failure,
    );
}
