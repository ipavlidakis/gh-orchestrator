//! The notices of the configured rules where no platform module of the app delivers them:
//! the host evaluates the rules, and GPUI shows what it finds.
//! A macOS test cannot link this: the app has the Swift symbols.

use crate::{Composition, dispatch, platform};
use gh_backend::{Message, Scope, ScopeId};
use gpui::{App, SystemNotification};
use notifications_feature_core::{Notice, escape_markup};
use platform_composition_core::frontend::{BackendStatus, Event};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::VecDeque, io::Write, rc::Rc, time::Duration};
use uuid::Uuid;

/// The app runs for days, so only the last notices can still open their page.
const OPENABLE: usize = 100;
const RETRY: Duration = Duration::from_secs(5);

#[derive(Default)]
struct State {
    /// The schedule scope that is listened to, and its binding in the host.
    feed: Option<(Uuid, ScopeId)>,
    /// Tag and page of the last notices.
    urls: VecDeque<(String, String)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn listening() -> Option<(Uuid, ScopeId)> {
    STATE.with_borrow(|state| state.feed)
}

/// Opens the page of a clicked notice. The system reports a click only while the app runs.
pub fn install(composition: &Composition, cx: &mut App) {
    let composition = Rc::downgrade(composition);
    cx.on_system_notification_response(move |response, cx| {
        let url = STATE.with_borrow(|state| {
            let mut urls = state.urls.iter();
            let found = urls.find(|(tag, _)| *tag == *response.tag);
            found.map(|(_, url)| url.clone())
        });
        if let (Some(url), Some(composition)) = (url, composition.upgrade()) {
            dispatch(&composition, Event::NotificationClicked(url), cx);
        }
    });
}

/// Listens for the notices of this schedule scope, or for none. The composition must not be
/// borrowed.
pub fn activate(composition: &Composition, scope: Option<Uuid>) {
    let previous = listening();
    if previous.map(|feed| feed.0) == scope {
        return;
    }
    STATE.with_borrow_mut(|state| state.feed = None);
    if let Some((_, native)) = previous {
        composition.borrow_mut().backend.close(native);
    }
    let Some(scope) = scope else {
        return;
    };
    let Some(native) = composition.borrow_mut().backend.open(Scope::Notifications) else {
        return;
    };
    STATE.with_borrow_mut(|state| state.feed = Some((scope, native)));
    synchronize(composition, (scope, native));
}

fn synchronize(composition: &Composition, feed: (Uuid, ScopeId)) {
    if listening() != Some(feed) {
        return;
    }
    let authority = composition.borrow().frontend.backend_status().authority();
    let accepted = composition.borrow_mut().backend.submit(
        feed.1,
        authority,
        json!({"synchronize": {"wait": true}}),
        move |composition, _, message, cx| match message {
            _ if listening() != Some(feed) => {}
            Message::Success(reply) => {
                show(composition, feed.0, &reply.reply["feed"]["_0"], cx);
                synchronize(composition, feed);
            }
            // As on macOS: ask again later, as long as this scope is the current one.
            Message::Failure(_) => {
                let composition = Rc::downgrade(composition);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(RETRY).await;
                    cx.update(|_| {
                        if let Some(composition) = composition.upgrade() {
                            synchronize(&composition, feed);
                        }
                    });
                })
                .detach();
            }
        },
    );
    if accepted.is_none() {
        STATE.with_borrow_mut(|state| state.feed = None);
    }
}

/// Asks the system about markup once for the whole delivery, and not on the UI thread: a
/// notification service that hangs must not stop the app.
fn show(composition: &Composition, scope: Uuid, state: &Value, cx: &mut App) {
    let notices = state["notifications"].as_array().into_iter().flatten();
    let notices: Vec<_> = notices.filter_map(Notice::read).collect();
    if notices.is_empty() {
        return;
    }
    let reads_markup = platform::shell().markup_probe();
    let composition = Rc::downgrade(composition);
    cx.spawn(async move |cx| {
        let markup = cx
            .background_executor()
            .spawn(async move { reads_markup() });
        let markup = markup.await;
        cx.update(|cx| {
            if let Some(composition) = composition.upgrade() {
                post(&composition, scope, notices, markup, cx);
            }
        });
    })
    .detach();
}

/// The session and the scope can have ended while the system answered.
fn post(composition: &Composition, scope: Uuid, notices: Vec<Notice>, markup: bool, cx: &mut App) {
    let signed_in = matches!(
        composition.borrow().frontend.backend_status(),
        BackendStatus::Ready(_)
    );
    if !signed_in || listening().is_none_or(|feed| feed.0 != scope) {
        return;
    }
    for notice in notices {
        let tag = format!("{scope}-{}", notice.revision);
        STATE.with_borrow_mut(|state| {
            state.urls.push_back((tag.clone(), notice.url));
            if state.urls.len() > OPENABLE {
                state.urls.pop_front();
            }
        });
        let body = match markup {
            true => escape_markup(&notice.body),
            false => notice.body,
        };
        cx.show_system_notification(SystemNotification {
            tag: tag.into(),
            title: notice.title.into(),
            body: body.into(),
            actions: Vec::new(),
        });
        // For the runner checks. It names nothing of the notice. The reader of stderr can
        // be gone, and `eprintln!` would then end the app.
        let _ = writeln!(std::io::stderr(), "showed a notification");
    }
}

#[cfg(test)]
mod tests;
