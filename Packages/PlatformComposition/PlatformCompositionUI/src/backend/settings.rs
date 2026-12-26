use super::malformed;
use gh_backend::{
    Message, Scope,
    settings::{Catalog, Query},
};
use gpui::App;
use platform_composition_core::{dashboard::BackendFailure, frontend::BackendStatus};

pub fn notification_catalog(
    composition: &crate::Composition,
    query: Query,
    completion: impl Fn(Result<Catalog, BackendFailure>, &mut App) + Clone + 'static,
    cx: &mut App,
) {
    let mut shell = composition.borrow_mut();
    let BackendStatus::Ready(authority) = *shell.frontend.backend_status() else {
        drop(shell);
        completion(Err(BackendFailure::AuthenticationRequired), cx);
        return;
    };
    let backend = &mut shell.backend;
    let Some(scope) = backend.open(Scope::Repositories) else {
        drop(shell);
        completion(Err(BackendFailure::Unavailable), cx);
        return;
    };
    if backend
        .submit(scope, Some(authority), query.request(), {
            let completion = completion.clone();
            move |composition, _, message, cx| {
                let result = match message {
                    Message::Success(reply) => query.decode(&reply.reply).ok_or_else(malformed),
                    Message::Failure(error) => Err(error),
                    Message::Prompt(_) => return,
                };
                composition.borrow().backend.close(scope);
                completion(result, cx);
            }
        })
        .is_none()
    {
        backend.close(scope);
        drop(shell);
        completion(Err(BackendFailure::Unavailable), cx);
    }
}
