//! The in-process host as the backend of the composition. Its completions run on
//! the UI thread, woken from the threads of the host.

use crate::signal::Signal;
use gh_backend::{Backend, Completion, Scope, ScopeId, Ticket};
use gh_backend_host::{Config, HostBackend};
use gh_models::dashboard::Authority;
use gpui::App;
use serde_json::Value;
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub struct HostPump(Rc<RefCell<HostBackend>>);

impl HostPump {
    pub fn start(config: Config, cx: &App) -> Self {
        let signal = Arc::new(Signal::default());
        let raised = signal.clone();
        let host = HostBackend::new(config, Arc::new(move || raised.raise()));
        let host = Rc::new(RefCell::new(host));
        let pumped = Rc::downgrade(&host);
        cx.spawn(async move |_| {
            loop {
                signal.raised().await;
                let Some(host) = pumped.upgrade() else {
                    return;
                };
                // No borrow of the host while a completion runs: it may submit again.
                let deliveries = host.borrow().deliveries();
                drop(host);
                for delivery in deliveries {
                    delivery.run();
                }
            }
        })
        .detach();
        Self(host)
    }
}

impl Backend for HostPump {
    fn open(&self, scope: Scope) -> Option<ScopeId> {
        self.0.borrow().open(scope)
    }

    fn submit(
        &mut self,
        scope: ScopeId,
        authority: Option<Authority>,
        command: Value,
        completion: Completion,
    ) -> Option<Ticket> {
        self.0
            .borrow_mut()
            .submit(scope, authority, command, completion)
    }

    fn cancel(&self, ticket: Ticket) {
        self.0.borrow().cancel(ticket);
    }

    fn close(&self, scope: ScopeId) {
        self.0.borrow().close(scope);
    }

    fn shutdown(&self) {
        self.0.borrow().shutdown();
    }
}
