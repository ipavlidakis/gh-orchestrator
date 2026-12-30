use super::*;
use crate::{
    checks::{CheckGroup, headline, tally},
    review::{Attempt, MergeAction, MergeMethod, Phase, Target},
    sheet::sheet,
    state::MergeStatus,
};

const MERGE: MergeAction = MergeAction::Merge {};
const ENABLE: MergeAction = MergeAction::EnableAutoMerge {};
const DISABLE: MergeAction = MergeAction::DisableAutoMerge {};

fn summary(overrides: Value) -> Value {
    let read = Read {
        resource: Resource::Summary,
        ticket: 0,
        after: None,
        file_document: 1,
        patch: None,
        offset: 0,
    };
    let mut value = response(&read);
    for (key, field) in json!({
        "mergeStateStatus":"CLEAN", "isMergeQueueEnabled":false, "viewerCanMergeAsAdmin":false,
        "viewerCanEnableAutoMerge":false, "viewerCanDisableAutoMerge":false,
        "repository":{"viewerPermission":"WRITE","mergeCommitAllowed":false,
            "squashMergeAllowed":true,"rebaseMergeAllowed":true,"autoMergeAllowed":true}
    })
    .as_object()
    .unwrap()
    .iter()
    .chain(overrides.as_object().unwrap())
    {
        value[key] = field.clone();
    }
    value
}

fn with(overrides: Value) -> State {
    let mut state = open("");
    state.drain();
    state.active.clear();
    state.select_section(Section::Merge);
    state.summary = Some(serde_json::from_value(summary(overrides)).unwrap());
    state.drain();
    state.active.clear();
    state
}

fn allowed(state: &State, action: MergeAction, bypass: bool) -> bool {
    state
        .merge_request(action, MergeMethod::Squash, bypass)
        .is_some()
}

fn confirm(state: &mut State) -> Attempt {
    let request = state
        .merge_request(MERGE, MergeMethod::Squash, false)
        .unwrap();
    state.open_merge(request);
    state.submit_review_draft().unwrap()
}

#[test]
fn merging_needs_every_condition_the_signed_service_checks() {
    assert!(allowed(&with(json!({})), MERGE, false));
    for ready in ["HAS_HOOKS", "UNSTABLE"] {
        assert!(allowed(
            &with(json!({"mergeStateStatus":ready})),
            MERGE,
            false
        ));
    }
    for refused in [
        json!({"state":"CLOSED"}),
        json!({"state":"MERGED"}),
        json!({"isDraft":true}),
        json!({"mergeable":"CONFLICTING"}),
        json!({"mergeable":"UNKNOWN"}),
        json!({"mergeStateStatus":"BLOCKED"}),
        json!({"mergeStateStatus":"BEHIND"}),
        json!({"mergeStateStatus":null}),
        json!({"isMergeQueueEnabled":true}),
        json!({"isMergeQueueEnabled":null}),
        json!({"headRefOid":null}),
        json!({"id":""}),
        json!({"repository":null}),
        json!({"repository":{"viewerPermission":"READ","squashMergeAllowed":true}}),
    ] {
        assert!(!allowed(&with(refused.clone()), MERGE, false), "{refused}");
    }
    let mut state = with(json!({}));
    state.restart(Resource::Summary);
    assert!(!allowed(&state, MERGE, false), "the summary is reloading");
}

#[test]
fn a_blocked_or_draft_pull_request_says_when_it_has_no_conflicts() {
    let says_so = |overrides: Value| {
        let reasons = with(overrides).merge_reasons();
        assert!(!reasons[0].contains("no conflicts"), "the blocker is first");
        reasons[1..] == ["This branch has no conflicts with main."]
    };
    assert!(says_so(json!({"mergeStateStatus":"BLOCKED"})));
    assert!(says_so(json!({"mergeStateStatus":"BEHIND"})));
    assert!(says_so(json!({"isDraft":true})));
    assert!(!says_so(json!({"isDraft":true,"mergeable":"UNKNOWN"})));
}

#[test]
fn a_bypass_needs_the_right_and_an_explicit_request() {
    for status in ["BLOCKED", "BEHIND"] {
        let admin = with(json!({"mergeStateStatus":status,"viewerCanMergeAsAdmin":true}));
        assert!(admin.can_bypass_rules());
        assert!(!allowed(&admin, MERGE, false));
        assert!(allowed(&admin, MERGE, true));
        assert!(!allowed(
            &with(json!({"mergeStateStatus":status})),
            MERGE,
            true
        ));
    }
    // Nothing is bypassed when no rule blocks the merge.
    let ready = with(json!({"viewerCanMergeAsAdmin":true}));
    assert!(!ready.can_bypass_rules());
    assert!(!allowed(&ready, MERGE, true));
}

#[test]
fn only_the_methods_of_the_repository_are_offered() {
    let state = with(json!({}));
    assert_eq!(
        state.merge_methods(),
        [MergeMethod::Squash, MergeMethod::Rebase]
    );
    assert!(
        state
            .merge_request(MERGE, MergeMethod::Rebase, false)
            .is_some()
    );
    assert!(
        state
            .merge_request(MERGE, MergeMethod::Merge, false)
            .is_none()
    );
    assert!(with(json!({"repository":null})).merge_methods().is_empty());
}

#[test]
fn auto_merge_follows_the_summary_and_never_bypasses() {
    let blocked = json!({"mergeStateStatus":"BLOCKED","viewerCanEnableAutoMerge":true});
    let state = with(blocked);
    assert!(allowed(&state, ENABLE, false));
    assert!(!allowed(&state, ENABLE, true));
    assert!(!allowed(&with(json!({})), ENABLE, false));
    let scheduled = with(
        json!({"viewerCanEnableAutoMerge":true,"viewerCanDisableAutoMerge":true,
        "autoMergeRequest":{"mergeMethod":"SQUASH"}}),
    );
    assert!(!allowed(&scheduled, ENABLE, false));
    assert!(allowed(&scheduled, DISABLE, false));
    assert!(
        scheduled
            .merge_request(DISABLE, MergeMethod::Rebase, false)
            .is_none()
    );
}

#[test]
fn a_merge_waits_for_confirmation_and_carries_the_reviewed_commit() {
    let mut state = with(json!({}));
    let request = state
        .merge_request(MERGE, MergeMethod::Squash, false)
        .unwrap();
    state.open_merge(request);
    assert_eq!(state.writes.phase(), None);
    let value = sheet(&state);
    assert_eq!(value["title"], "Squash and merge");
    assert_eq!(value["canSubmit"], true);
    assert_eq!(value["editor"], false);

    // A new head commit withdraws the confirmation.
    let head = state
        .summary
        .as_mut()
        .unwrap()
        .head_ref_oid
        .replace("new".into());
    assert_eq!(sheet(&state)["canSubmit"], false);
    assert!(state.submit_review_draft().is_none());
    state.summary.as_mut().unwrap().head_ref_oid = head;

    let attempt = state.submit_review_draft().unwrap();
    assert_eq!(
        attempt.operation(),
        (
            "merge",
            json!({"_0":{"method":"SQUASH","action":{"merge":{}},
                "expectedHeadOID":"bf309f3947283f8f6aae0bc44df1df7da863b36a",
                "expectedBaseRefName":"main","bypassRules":false}}),
            "merge"
        )
    );
    let receipt = json!({"id":"PR_viewer_fixture","state":"MERGED","autoMergeRequest":null});
    let outcome = attempt.outcome(receipt).unwrap();
    state.apply_review_receipt(&attempt, outcome);
    assert_eq!(state.merge_status(), MergeStatus::Merged);
    assert_eq!(state.writes.phase(), None);
    assert!(state.writes.composer.is_none());
    assert!(state.loading(&Resource::Summary));
}

#[test]
fn an_uncertain_merge_is_checked_but_never_sent_again() {
    let mut state = with(json!({}));
    let attempt = confirm(&mut state);
    state.writes.uncertain(attempt.id);
    let request = state
        .merge_request(MERGE, MergeMethod::Squash, false)
        .unwrap();
    for _ in 0..2 {
        // GitHub can still finish the merge after a read that shows an open pull request.
        let check = state.writes.check().unwrap();
        assert_eq!(check.id, attempt.id);
        assert_eq!(check.confirmation().unwrap().0, "summary");
        let unmerged = summary(json!({}));
        assert!(!check.left_unchanged(&unmerged));
        assert!(check.outcome(unmerged).is_none());
        state.writes.uncertain(attempt.id);
        state.open_merge(request.clone());
        assert!(state.submit_review_draft().is_none());
        assert_eq!(state.writes.phase(), Some(Phase::Uncertain));
        assert_eq!(
            state.writes.pending_target(),
            Some(Target::Merge(request.clone()))
        );
    }
    let check = state.writes.check().unwrap();
    let outcome = check.outcome(summary(json!({"state":"MERGED"}))).unwrap();
    state.apply_review_receipt(&check, outcome);
    assert_eq!(state.merge_status(), MergeStatus::Merged);
}

#[test]
fn a_refused_merge_closes_the_confirmation_and_explains() {
    let mut state = with(json!({}));
    let attempt = confirm(&mut state);
    state
        .writes
        .reject(attempt.id, "GitHub denied this change.".into());
    assert!(state.writes.composer.is_none());
    assert_eq!(
        state.writes.message.as_deref(),
        Some("Couldn’t merge this pull request. GitHub denied this change.")
    );
}

#[test]
fn an_unloaded_page_keeps_the_combined_verdict() {
    let mut state = with(json!({}));
    let check = |status: &str, conclusion: Option<&str>| -> Check {
        serde_json::from_value(json!({"name":"Check","status":status,"conclusion":conclusion}))
            .unwrap()
    };
    let slot = &mut state.checks;
    slot.rows.paging.loaded = true;
    assert_eq!(headline(slot, false), "No checks reported");
    slot.rows.rows = vec![check("COMPLETED", Some("SUCCESS"))];
    assert_eq!(headline(slot, false), "All checks have passed");
    slot.rows.paging.next = Some("next".into());
    assert_eq!(headline(slot, false), "Some checks are not loaded");
    slot.rollup_state = Some("FAILURE".into());
    assert_eq!(headline(slot, false), "Some checks were not successful");
    slot.rows.rows.extend([
        check("COMPLETED", Some("TIMED_OUT")),
        check("EXPECTED", None),
        check("QUEUED", None),
        check("COMPLETED", Some("CANCELLED")),
    ]);
    assert_eq!(headline(slot, true), "Checks awaiting conflict resolution");
    assert_eq!(
        tally(&slot.rows.rows),
        "1 failing, 1 pending, 1 expected, 1 other, 1 successful checks"
    );
    assert_eq!(CheckGroup::of(&slot.rows.rows[2]), CheckGroup::Pending);
}

#[test]
fn a_message_names_the_refresh_key_of_its_system() {
    let key = if cfg!(target_os = "macos") {
        "Command-R"
    } else {
        "Ctrl+R"
    };
    let unknown = with(json!({"mergeable":"UNKNOWN"})).merge_reasons();
    assert_eq!(
        unknown,
        [format!(
            "GitHub has not calculated the result yet. Press {key} in a moment."
        )]
    );
}
