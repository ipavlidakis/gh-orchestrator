use super::*;

const FIRST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SECOND: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn page(
    fixture: &mut Fixture,
    source: PatchSource,
) -> (ViewerFilesSubscription, AttemptId, ReadRequest) {
    let request = fixture.viewer.request_commit_page(source, 1).unwrap();
    fixture.send(request.unwrap())
}

/// Completes the REST reply and the revision check, and gives the published reply.
fn publish(
    fixture: &mut Fixture,
    (reply, attempt, _): (ViewerFilesSubscription, AttemptId, ReadRequest),
    raw: &str,
) -> String {
    let confirm = fixture.complete(&reply, attempt, raw).unwrap().unwrap();
    let (reply, attempt, request) = fixture.send(confirm);
    assert_post(&request, "pullRequestDiffRevision", REVISION_REQUEST);
    fixture
        .complete(&reply, attempt, envelope(BASELINE_REVISION))
        .unwrap();
    String::from_utf8(fixture.viewer.take_payload().unwrap().to_vec()).unwrap()
}

#[test]
fn commit_reads_ask_for_the_documented_pages_and_reduce_the_reply() {
    let mut fixture = Fixture::new();
    fixture.load_total(1);

    let sent = page(&mut fixture, PatchSource::Commits);
    assert_eq!(
        sent.2.target,
        "/repos/fixture/project/pulls/1/commits?per_page=100&page=1"
    );
    let raw = format!(
        r#"[{{"sha":"{FIRST}","commit":{{"message":"Add \"it\"\n\nBody"}},"parents":[{{}},{{}}]}}]"#
    );
    assert_eq!(
        publish(&mut fixture, sent, &raw),
        format!(r#"[{{"sha":"{FIRST}","message":"Add \"it\"","parents":2}}]"#)
    );

    let sent = page(&mut fixture, PatchSource::Commit(FIRST.into()));
    assert_eq!(
        sent.2.target,
        format!("/repos/fixture/project/commits/{FIRST}?page=1")
    );
    let raw = format!(
        r#"{{"sha":"{FIRST}","files":[{{"filename":"a","status":"added","sha":null,"additions":1,"deletions":0}}]}}"#
    );
    assert_eq!(
        publish(&mut fixture, sent, &raw),
        r#"[{"filename":"a","status":"added","sha":"","additions":1,"deletions":0,"unavailable":"GitHub did not supply a text patch for this file."}]"#
    );
    // A commit read does not replace the patches of the pull request.
    assert!(fixture.viewer.patch_page().is_none());

    let sent = page(&mut fixture, PatchSource::Commit(SECOND.into()));
    let raw = format!(r#"{{"sha":"{SECOND}","files":[]}}"#);
    assert_eq!(publish(&mut fixture, sent, &raw), "[]");
}

#[test]
fn a_new_choice_replaces_a_waiting_commit_and_another_commit_is_refused() {
    let mut fixture = Fixture::new();
    fixture.load_total(1);
    let (old, old_attempt, _) = page(&mut fixture, PatchSource::Commit(FIRST.into()));
    // The patches of the pull request do not wait for a commit, nor the other way.
    fixture.patch(1);
    let (new, attempt, _) = page(&mut fixture, PatchSource::Commit(SECOND.into()));
    let raw = format!(r#"{{"sha":"{FIRST}","files":[]}}"#);
    assert_eq!(
        fixture.complete(&old, old_attempt, &raw).err(),
        Some(ViewerError::UnexpectedReply.into())
    );
    // The reply names another commit than the one asked for.
    assert!(fixture.complete(&new, attempt, &raw).is_err());
    assert!(fixture.viewer.take_payload().is_none());

    for text in ["main", "../x", &FIRST[1..]] {
        assert_eq!(PatchSource::parse(Some(text)), None, "{text}");
    }
    assert!(
        fixture
            .viewer
            .request_commit_page(PatchSource::Commits, 4)
            .is_err()
    );
}
