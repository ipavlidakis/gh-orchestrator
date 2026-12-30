//! The caller-thread side. Completions never leave this thread.

use crate::Config;
use crate::engine::{self, Input, Output, Reply};
use crate::viewer::Address;
use gh_backend::{
    Backend, Completion, Message, Scope, ScopeId, Success, Ticket, category_tag, dashboard,
};
use gh_models::dashboard::Authority;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use uuid::Uuid;

const MAX_SCOPES: usize = 64;
const MAX_PENDING: usize = 64;

struct Pending {
    scope: ScopeId,
    /// A session change, or a write that may already be on its way, reports its own outcome
    /// after a cancel.
    answers_cancel: bool,
    completion: Completion,
}

#[derive(Default)]
struct State {
    closed: bool,
    next_ticket: u64,
    next_scope: u64,
    scopes: BTreeSet<u64>,
    /// How many session changes this thread has seen.
    epoch: u64,
    pending: BTreeMap<u64, Pending>,
    /// Outcomes that this thread decided. They wait for [`HostBackend::deliveries`].
    retired: VecDeque<Delivery>,
}

/// One finished request. Call [`Delivery::run`] with no borrow of the host held, so the
/// completion can use the host again.
pub struct Delivery {
    state: Rc<RefCell<State>>,
    ticket: Ticket,
    completion: Completion,
    reply: Reply,
}

impl Delivery {
    /// Runs the completion, unless the host has shut down.
    pub fn run(self) {
        if self.state.borrow().closed {
            return;
        }
        match self.reply {
            Ok((authority, reply)) => (self.completion)(
                self.ticket,
                Message::Success(Success { authority, reply }),
                None,
            ),
            Err(wire) => {
                let failure = dashboard::failure(&wire);
                (self.completion)(self.ticket, Message::Failure(failure), Some(wire))
            }
        }
    }
}

/// The [`Backend`] of one app launch.
pub struct HostBackend {
    state: Rc<RefCell<State>>,
    input: Sender<Input>,
    output: Receiver<Output>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl HostBackend {
    /// `wake` runs on any thread when [`HostBackend::deliveries`] has work. It only has to
    /// schedule that call on the event thread.
    pub fn new(config: Config, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (input, output) = engine::start(config, wake.clone());
        Self {
            state: Rc::default(),
            input,
            output,
            wake,
        }
    }

    /// The finished requests, oldest first.
    pub fn deliveries(&self) -> Vec<Delivery> {
        let mut state = self.state.borrow_mut();
        let mut ready: Vec<_> = state.retired.drain(..).collect();
        loop {
            let output = match self.output.try_recv() {
                Ok(output) => output,
                Err(TryRecvError::Empty) => break,
                // The engine has ended, so no other reply can arrive.
                Err(TryRecvError::Disconnected) => {
                    for (ticket, pending) in std::mem::take(&mut state.pending) {
                        let failure = Err(engine::backend_failure("unavailable"));
                        ready.push(self.delivery(ticket, pending.completion, failure));
                    }
                    break;
                }
            };
            match output {
                Output::SessionChanging => {
                    state.epoch += 1;
                    state.scopes.clear();
                }
                Output::Reply(ticket, reply) => {
                    if let Some(pending) = state.pending.remove(&ticket) {
                        ready.push(self.delivery(ticket, pending.completion, reply));
                    }
                }
            }
        }
        ready
    }

    fn delivery(&self, ticket: u64, completion: Completion, reply: Reply) -> Delivery {
        Delivery {
            state: self.state.clone(),
            ticket: Ticket(ticket),
            completion,
            reply,
        }
    }

    fn retire(&self, ticket: u64, reason: &str) {
        let mut state = self.state.borrow_mut();
        let Some(pending) = state.pending.remove(&ticket) else {
            return;
        };
        let delivery = self.delivery(
            ticket,
            pending.completion,
            Err(engine::backend_failure(reason)),
        );
        state.retired.push_back(delivery);
        drop(state);
        (self.wake)();
    }
}

impl Backend for HostBackend {
    fn open(&self, scope: Scope) -> Option<ScopeId> {
        let repositories = matches!(scope, Scope::Repositories);
        let diagnostics = matches!(scope, Scope::Diagnostics);
        let notifications = matches!(scope, Scope::Notifications);
        let category = match scope {
            Scope::Dashboard(category) => Some(category_tag(category)),
            _ => None,
        };
        let viewer = match &scope {
            Scope::PullRequest(address) => Some(Address {
                owner: address.repository.owner().to_owned(),
                repository: address.repository.name().to_owned(),
                number: address.number,
            }),
            _ => None,
        };
        let mut state = self.state.borrow_mut();
        if state.closed || state.scopes.len() >= MAX_SCOPES {
            return None;
        }
        state.next_scope = state.next_scope.checked_add(1)?;
        let id = state.next_scope;
        state.scopes.insert(id);
        // A stopped engine answers each request on this scope as unavailable.
        let _ = self.input.send(Input::Open {
            scope: id,
            epoch: state.epoch,
            category,
            repositories,
            viewer,
            diagnostics,
            notifications,
        });
        Some(ScopeId(id))
    }

    fn submit(
        &mut self,
        scope: ScopeId,
        authority: Option<Authority>,
        command: Value,
        completion: Completion,
    ) -> Option<Ticket> {
        let mut state = self.state.borrow_mut();
        if state.closed || (scope != ScopeId::ROOT && !state.scopes.contains(&scope.0)) {
            return None;
        }
        state.next_ticket = state.next_ticket.checked_add(1)?;
        let ticket = state.next_ticket;
        let connects = command == json!({"connectGitHubCLI": {}});
        let epoch = state.epoch;
        // Session changes keep two places of their own.
        if state.pending.len() >= MAX_PENDING + if connects { 2 } else { 0 } {
            return None;
        }
        state.pending.insert(
            ticket,
            Pending {
                scope,
                answers_cancel: connects || command.get("write").is_some(),
                completion,
            },
        );
        drop(state);
        let authority = authority.map(|authority| Uuid::from_bytes(authority.0));
        // A stopped engine would leave the request unanswered.
        if self
            .input
            .send(Input::Submit {
                ticket,
                scope: scope.0,
                epoch,
                authority,
                command,
            })
            .is_err()
        {
            self.retire(ticket, "unavailable");
        }
        Some(Ticket(ticket))
    }

    fn cancel(&self, ticket: Ticket) {
        let answers_cancel = match self.state.borrow().pending.get(&ticket.0) {
            Some(pending) => pending.answers_cancel,
            None => return,
        };
        let _ = self.input.send(Input::Cancel(ticket.0));
        if !answers_cancel {
            self.retire(ticket.0, "cancelled");
        }
    }

    fn close(&self, scope: ScopeId) {
        if !self.state.borrow_mut().scopes.remove(&scope.0) {
            return;
        }
        let _ = self.input.send(Input::Close(scope.0));
        let retired: Vec<(u64, bool)> = self
            .state
            .borrow()
            .pending
            .iter()
            .filter(|(_, pending)| pending.scope == scope)
            .map(|(ticket, pending)| (*ticket, pending.answers_cancel))
            .collect();
        for (ticket, answers_cancel) in retired {
            let _ = self.input.send(Input::Cancel(ticket));
            if !answers_cancel {
                self.retire(ticket, "expiredReference");
            }
        }
    }

    /// Returns at once. No completion runs after it.
    fn shutdown(&self) {
        let mut state = self.state.borrow_mut();
        if state.closed {
            return;
        }
        state.closed = true;
        state.scopes.clear();
        let pending = std::mem::take(&mut state.pending);
        let retired = std::mem::take(&mut state.retired);
        drop(state);
        // Dropped with no borrow held, because a completion can own anything.
        drop((pending, retired));
        let _ = self.input.send(Input::Shutdown);
    }
}

impl Drop for HostBackend {
    fn drop(&mut self) {
        self.shutdown();
    }
}
