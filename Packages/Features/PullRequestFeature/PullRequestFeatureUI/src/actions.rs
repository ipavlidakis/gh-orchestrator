use crate::{
    commands::{commands, handle, read_actions},
    state::State,
    wire::Check,
};
use gh_design_system::{Palette, column, control, label, row as controls};
use gh_models::{checks::CheckEntry, dashboard::BackendFailure};
use gh_presentation::Section;
use gpui::{App, Div, prelude::*};
use pull_request_feature_core::actions::{Request, Selection, check_status, current};
use serde_json::Value;
use uuid::Uuid;

pub fn row(state: &State, check: &Check, index: usize, window: u64, p: Palette, cx: &App) -> Div {
    let request = Request::for_check(state, check);
    let selection = request.as_ref().and_then(|request| {
        state
            .checks
            .details
            .as_ref()
            .filter(|selected| selected.request.same_occurrence(request))
    });
    let result = selection.and_then(|selected| selected.result.as_ref());
    let mut entry = match result {
        Some(Ok(detail)) => detail.clone(),
        _ => CheckEntry {
            name: check.name.clone(),
            status: check_status(check),
            started_at_ms: None,
            finished_at_ms: None,
            context: None,
            url: None,
        },
    };
    entry.url = check.details_url.clone();
    let mut body = column()
        .p_2()
        .gap_1()
        .border_b_1()
        .border_color(p.border)
        .child((commands(cx).check_row)(("viewer-check", index), &entry, p));
    if let Some(request) = request {
        let expanded = selection.is_some();
        let title = if expanded {
            "Hide Actions details"
        } else {
            "Show Actions details"
        };
        let verb = if expanded { "Hide" } else { "Show" };
        body = body.child(
            controls().child(
                control(("viewer-check-details", index), title, p, move |cx| {
                    toggle(window, request.clone(), cx)
                })
                .aria_label(format!("{verb} Actions details for {}", check.name)),
            ),
        );
    }
    match (selection, result) {
        (Some(_), None) => body.child(label(
            "Loading Actions details…",
            gh_design_system::typography::BODY,
            p.secondary,
        )),
        (_, Some(Err(BackendFailure::StaleReference))) => body.child((commands(cx).stale)(p)),
        (_, Some(Err(error))) => body.child(label(
            (commands(cx).failure)(error),
            gh_design_system::typography::BODY,
            p.warning,
        )),
        _ => body,
    }
}

#[cfg(feature = "render-fixture")]
pub fn open_fixture_job(window: u64, cx: &mut App) {
    let Some(view) = handle(window, cx) else {
        return;
    };
    let request = view
        .update(cx, |viewer, _, _| {
            viewer.state.checks.rows.rows.iter().find_map(|check| {
                let request = Request::for_check(&viewer.state, check)?;
                matches!(
                    request.target,
                    pull_request_feature_core::actions::Target::Job { .. }
                )
                .then_some(request)
            })
        })
        .ok()
        .flatten();
    if let Some(request) = request {
        toggle(window, request, cx);
    }
}

fn toggle(window: u64, mut request: Request, cx: &mut App) {
    request.token = Uuid::new_v4();
    let Some(view) = handle(window, cx) else {
        return;
    };
    let started = view
        .update(cx, |viewer, _, cx| {
            let state = &mut viewer.state;
            if state.section != Section::Checks || !current(state, &request) {
                return false;
            }
            let closing = state
                .checks
                .details
                .as_ref()
                .is_some_and(|selected| selected.request.same_occurrence(&request));
            state.checks.details = (!closing).then(|| Selection {
                request: request.clone(),
                result: None,
            });
            cx.notify();
            !closing
        })
        .unwrap_or(false);
    if started {
        read_actions(window, request, cx);
    }
}

pub fn complete(
    window: u64,
    request: &Request,
    result: Result<Value, BackendFailure>,
    cx: &mut App,
) {
    let Some(view) = handle(window, cx) else {
        return;
    };
    let _ = view.update(cx, |viewer, _, cx| {
        let state = &mut viewer.state;
        if state.section != Section::Checks || !current(state, request) {
            return;
        }
        if let Some(selected) = state
            .checks
            .details
            .as_mut()
            .filter(|selected| selected.request.token == request.token)
        {
            selected.result = Some(result.and_then(|payload| request.decode(payload)));
            cx.notify();
        }
    });
}
