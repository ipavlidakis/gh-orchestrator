use super::malformed;
use crate::Shell;
use gh_backend::{
    Message, Scope,
    settings::{Catalog, Query},
};
use gh_rust_frontend::{dashboard::BackendFailure, frontend::BackendStatus};
use gpui::App;

pub fn notification_catalog(
    query: Query,
    completion: impl Fn(Result<Catalog, BackendFailure>, &mut App) + Clone + 'static,
    cx: &mut App,
) {
    let shell = cx.global_mut::<Shell>();
    let BackendStatus::Ready(authority) = *shell.frontend.backend_status() else {
        completion(Err(BackendFailure::AuthenticationRequired), cx);
        return;
    };
    let backend = &mut shell.backend;
    let Some(scope) = backend.open(Scope::Repositories) else {
        completion(Err(BackendFailure::Unavailable), cx);
        return;
    };
    if backend
        .submit(scope, Some(authority), query.request(), {
            let completion = completion.clone();
            move |_, message, cx| {
                let result = match message {
                    Message::Success(reply) => query.decode(&reply.reply).ok_or_else(malformed),
                    Message::Failure(error) => Err(error),
                    Message::Prompt(_) => return,
                };
                cx.global::<Shell>().backend.close(scope);
                completion(result, cx);
            }
        })
        .is_none()
    {
        backend.close(scope);
        completion(Err(BackendFailure::Unavailable), cx);
    }
}
