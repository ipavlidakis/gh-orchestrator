//! The in-process host as the backend of the composition. Its completions run on
//! the UI thread, woken from the threads of the host.

use gh_backend::{Backend, Completion, Scope, ScopeId, Ticket};
use gh_backend_host::{Config, HostBackend};
use gh_models::dashboard::Authority;
use gpui::App;
use serde_json::Value;
use std::{
    cell::RefCell,
    future::poll_fn,
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard},
    task::{Poll, Waker},
};

/// A flag that any thread raises and one task waits for.
#[derive(Default)]
struct Signal(Mutex<(bool, Option<Waker>)>);

impl Signal {
    fn lock(&self) -> MutexGuard<'_, (bool, Option<Waker>)> {
        self.0.lock().expect("nothing panics with the lock held")
    }

    fn raise(&self) {
        let waker = {
            let mut state = self.lock();
            state.0 = true;
            state.1.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Returns when the flag was raised since the last return.
    async fn raised(&self) {
        poll_fn(|context| {
            let mut state = self.lock();
            if std::mem::take(&mut state.0) {
                return Poll::Ready(());
            }
            state.1 = Some(context.waker().clone());
            Poll::Pending
        })
        .await;
    }
}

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
