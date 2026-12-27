use super::*;

fn revision() -> Revision {
    Revision {
        id: "PR_fixture".into(),
        base_ref_oid: "base".into(),
        head_ref_oid: "head".into(),
    }
}

fn selection(start_side: Side, end_side: Side, start: u32, end: u32) -> Selection {
    Selection {
        path: "Sources/Branches.swift".into(),
        start,
        end,
        start_side,
        end_side,
    }
}

#[test]
fn lost_reply_uses_original_evidence_and_never_issues_another_write() {
    let mut writes = Writes::default();
    let target = Target::Reply("thread-3".into());
    writes.open(target.clone());
    writes.edit_body("Fixture reply".into());
    writes.dismiss();
    writes.open(target.clone());
    let draft = writes.draft_action(["previous".into()].into()).unwrap();
    let attempt = writes.begin(draft.clone()).unwrap();
    assert_eq!(
        attempt.operation().1,
        json!({"threadID":"thread-3","body":"Fixture reply"})
    );
    assert!(writes.begin(draft.clone()).is_none());
    writes.uncertain(Uuid::new_v4());
    assert_eq!(writes.phase(), Some(Phase::Sending));
    writes.uncertain(attempt.id);
    assert!(writes.begin(draft).is_none());
    writes.edit_body("Late keyboard input".into());
    assert_eq!(writes.body(&target), "Fixture reply");
    let check = writes.check().unwrap();
    assert_eq!(check.id, attempt.id);
    let (operation, fields, reply) = check.confirmation().unwrap();
    assert_eq!((operation, reply), ("confirmComment", "confirmedComment"));
    assert_eq!(fields["confirmation"]["knownIDs"], json!(["previous"]));
    assert_eq!(fields["confirmation"]["body"], "Fixture reply");
    assert!(writes.check().is_none());
    let mut value = json!({"id":"previous","body":"Fixture reply","url":"https://github.com/octo-labs/workbench/pull/42#discussion_r42","createdAt":819_999_000.0});
    assert!(check.outcome(value.clone()).is_none());
    value["id"] = json!("confirmed");
    writes.complete(attempt.id, &check.outcome(value).unwrap());
    assert!(writes.body(&target).is_empty());
    assert!(writes.composer.is_none());
}

#[test]
fn old_new_and_cross_side_coordinates_keep_the_original_revision_and_draft() {
    for (start, end, first, last) in [
        (Side::Left, Side::Left, 3, 3),
        (Side::Right, Side::Right, 4, 6),
        (Side::Left, Side::Right, 12, 4),
    ] {
        let selection = selection(start, end, first, last);
        let revision = revision();
        let target = Target::Line {
            selection: selection.clone(),
            revision: revision.clone(),
        };
        let mut writes = Writes::default();
        writes.open(target.clone());
        writes.edit_body("Keep this Markdown\n".into());
        let action = writes.draft_action(BTreeSet::new()).unwrap();
        let attempt = writes.begin(action).unwrap();
        let (operation, fields, _) = attempt.operation();
        assert_eq!(operation, "addLineComment");
        assert_eq!(fields["expected"], json!(revision));
        assert_eq!(fields["selection"], json!(selection));
        writes.reject(attempt.id, "The revision changed".into());
        assert_eq!(writes.body(&target), "Keep this Markdown\n");
        let replacement = Revision {
            head_ref_oid: "new head".into(),
            ..revision
        };
        writes.open(Target::Line {
            selection,
            revision: replacement,
        });
        assert_eq!(
            writes.body(writes.composer.as_ref().unwrap()),
            "Keep this Markdown\n"
        );
    }
}

#[test]
fn review_outcomes_enforce_required_content_and_pin_the_receipt_uuid() {
    let mut writes = Writes::default();
    let revision = revision();
    let selection = selection(Side::Right, Side::Right, 2, 4);
    writes.open(Target::Line {
        selection,
        revision: revision.clone(),
    });
    writes.edit_body("Line annotation".into());
    writes.add_annotation(Vec::new());
    writes.open(Target::Review);
    for (event, text, label, state) in [
        (Event::Comment, "", "COMMENT", "COMMENTED"),
        (Event::Approve, "", "APPROVE", "APPROVED"),
        (
            Event::RequestChanges,
            "Please address the annotation.",
            "REQUEST_CHANGES",
            "CHANGES_REQUESTED",
        ),
    ] {
        writes.formal.event = event;
        writes.edit_body("   ".into());
        assert_eq!(
            writes.draft_action(BTreeSet::new()).is_none(),
            event == Event::RequestChanges
        );
        writes.edit_body(text.into());
        let action = writes.draft_action(BTreeSet::new()).unwrap();
        let attempt = Attempt {
            id: Uuid::new_v4(),
            action,
        };
        let (_, fields, _) = attempt.operation();
        assert_eq!(fields["_0"]["event"], label);
        assert_eq!(fields["_0"]["revision"], json!(revision));
        assert_eq!(fields["_0"]["annotations"][0]["body"], "Line annotation");
        assert_eq!(
            attempt.confirmation().unwrap().1,
            json!({"attempt":attempt.id})
        );
        let mut response = json!({"kind":"PullRequestReview","id":"fixture-review","state":"PENDING","body":text,"createdAt":819_999_000.0});
        assert!(attempt.outcome(response.clone()).is_none());
        response["state"] = json!(state);
        assert!(matches!(
            attempt.outcome(response),
            Some(Confirmed::Review(_))
        ));
    }
}

#[test]
fn resolution_receipt_requires_the_original_thread_and_requested_state() {
    for resolved in [false, true] {
        let attempt = Attempt {
            id: Uuid::new_v4(),
            action: Action::Resolve {
                thread: "thread-3".into(),
                resolved,
            },
        };
        assert_eq!(
            attempt.operation().1,
            json!({"threadID":"thread-3","resolved":resolved})
        );
        assert!(attempt.confirmation().is_none());
        assert!(
            attempt
                .outcome(json!({"id":"another-thread","isResolved":resolved}))
                .is_none()
        );
        assert!(
            attempt
                .outcome(json!({"id":"thread-3","isResolved":!resolved}))
                .is_none()
        );
        assert!(matches!(
            attempt.outcome(json!({"id":"thread-3","isResolved":resolved})),
            Some(Confirmed::Resolution(_))
        ));
    }
}
