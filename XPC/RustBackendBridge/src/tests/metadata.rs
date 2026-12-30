//! Metadata operations through the exported bridge, from their wire bytes to the terminal event.

use super::*;

const NO_SCOPE: &str =
    r#"{"errors":[{"type":"INSUFFICIENT_SCOPES","message":"Synthetic token has no such scope."}]}"#;
const ITEMS: &str = r#"{"data":{"repository":{"pullRequest":{"id":"PR","projectItems":{"nodes":[],"pageInfo":{"hasNextPage":false}}}},"node":{"id":"P1","title":"Roadmap","url":"https://github.com/p","closed":false,"viewerCanUpdate":true}}}"#;

fn node(label: &str) -> String {
    format!(
        r#"{{"id":"PR","isArchived":false,"viewerCanAssign":true,"viewerCanLabel":true,"assignees":{{"nodes":[],"pageInfo":{{"hasNextPage":false}}}},"labels":{{"nodes":[{{"id":"{label}","name":"bug","color":"d73a4a"}}],"pageInfo":{{"hasNextPage":false}}}},"milestone":null}}"#
    )
}

fn current(label: &str) -> String {
    format!(
        r#"{{"data":{{"repository":{{"pullRequest":{}}}}}}}"#,
        node(label)
    )
}

pub(super) fn text(output: &mut Vec<u8>, value: &str) {
    output.extend((value.len() as u32).to_be_bytes());
    output.extend(value.as_bytes());
}

/// Replaces the label L1 with L2.
fn labels() -> Vec<u8> {
    let mut change = vec![2];
    for id in ["L2", "L1"] {
        change.extend(1_u32.to_be_bytes());
        text(&mut change, id);
    }
    change
}

fn add_project() -> Vec<u8> {
    let mut change = vec![4];
    text(&mut change, "P1");
    change
}

impl Reads {
    fn write(&self, token: u64, change: &[u8]) -> Event {
        self.submit(token, 19, change)
    }

    pub(super) fn submit(&self, token: u64, operation: u32, change: &[u8]) -> Event {
        let mut bytes = 1_u64.to_be_bytes().to_vec();
        bytes.extend([0; 24]);
        bytes.extend(u128::from(token).to_be_bytes());
        bytes.extend(change);
        assert_eq!(
            self.send(viewer_writes::SUBMIT, token, operation, &bytes),
            OK
        );
        self.0.next().unwrap().0
    }

    /// Answers the preflight, starts the only POST and returns it with its body.
    pub(super) fn post(&self, preflight: &Event, reply: &str) -> (Event, String) {
        self.reply(preflight, reply.as_bytes());
        let (post, bytes) = self.0.next().unwrap();
        assert_eq!((post.tag, post.code), (10, 3));
        assert_eq!(
            self.send(viewer_writes::POST_STARTED, post.token, 0, &[]),
            OK
        );
        (post, String::from_utf8(bytes).unwrap())
    }

    pub(super) fn failure(&self, token: u64) -> (u32, u64) {
        let event = self.0.next().unwrap().0;
        assert_eq!((event.tag, event.token), (3, token));
        assert!(self.0.next().is_none());
        (event.code, event.value)
    }
}

#[test]
fn a_missing_scope_fails_only_its_own_operation() {
    let reads = Reads::viewer();
    let items = reads.start_viewer(2, 19, &[]);
    reads.reply(&items, NO_SCOPE.as_bytes());
    assert_eq!(reads.failure(2), (52, 1));
    let requests = reads.start_viewer(3, 20, &[]);
    reads.reply(&requests, NO_SCOPE.as_bytes());
    assert_eq!(reads.failure(3), (52, 2));
    let preflight = reads.write(4, &add_project());
    reads.reply(&preflight, NO_SCOPE.as_bytes());
    assert_eq!(reads.failure(4), (52, 1));
    let preflight = reads.write(5, &add_project());
    let (post, _) = reads.post(&preflight, ITEMS);
    assert_eq!(
        reads.send(
            viewer_writes::COMPLETE,
            post.token,
            200,
            NO_SCOPE.as_bytes()
        ),
        OK
    );
    assert_eq!(reads.failure(5), (52, 1));

    // An empty query and no cursor.
    let page =
        r#"{"data":{"repository":{"labels":{"nodes":[],"pageInfo":{"hasNextPage":false}}}}}"#;
    let labels = reads.start_viewer(6, 14, &[0, 0, 0]);
    reads.reply(&labels, page.as_bytes());
    assert_eq!(reads.terminal(6, 0), page.as_bytes());
}

#[test]
fn a_label_change_confirms_from_its_payload_or_one_readback() {
    let reads = Reads::viewer();
    let preflight = reads.write(2, &labels());
    let (post, body) = reads.post(&preflight, &current("L1"));
    assert!(body.ends_with(r#""input":{"labelIds":["L2"],"pullRequestId":"PR"}}}"#));
    let reply = format!(
        r#"{{"data":{{"action":{{"pullRequest":{}}}}}}}"#,
        node("L2")
    );
    assert_eq!(
        reads.send(viewer_writes::COMPLETE, post.token, 200, reply.as_bytes()),
        OK
    );
    let confirmed = String::from_utf8(reads.terminal(2, 0)).unwrap();
    assert!(confirmed.contains(r#""id":"L2""#));

    for (token, observed, code) in [(3, "L2", 0), (4, "L1", 41)] {
        let preflight = reads.write(token, &labels());
        let (post, _) = reads.post(&preflight, &current("L1"));
        assert_eq!(reads.send(viewer_writes::COMPLETE, post.token, 0, &[]), OK);
        let readback = reads.0.next().unwrap().0;
        assert_eq!(readback.tag, LARGE_START);
        reads.reply(&readback, current(observed).as_bytes());
        reads.terminal(token, code);
    }
}

#[test]
fn refused_changes_send_no_mutation() {
    let reads = Reads::viewer();
    let denied = current("L1").replace(r#""viewerCanLabel":true"#, r#""viewerCanLabel":false"#);
    for (token, reply, code) in [(2, current("L9"), 50), (3, denied, 51)] {
        let preflight = reads.write(token, &labels());
        reads.reply(&preflight, reply.as_bytes());
        assert_eq!(reads.failure(token), (code, 0));
    }
}

#[test]
fn a_repeated_read_cancels_the_pending_one_and_answers_its_caller() {
    let page = r#"{"data":{"repository":{"pullRequest":{"id":"PR","projectItems":{"nodes":[],"pageInfo":{"hasNextPage":false}}}}}}"#;
    let reads = Reads::viewer();
    let old = reads.start_viewer(2, 19, &[]);
    let mut input = 1_u64.to_be_bytes().to_vec();
    input.extend([0; 24]);
    assert_eq!(reads.send(14, 3, 19, &input), OK);
    let (mut aborted, mut cancelled, mut replacement) = (None, None, None);
    while let Some((event, _)) = reads.0.next() {
        match event.tag {
            2 => aborted = Some(event.token),
            3 => cancelled = Some((event.token, event.code)),
            _ => replacement = Some(event),
        }
    }
    assert_eq!((aborted, cancelled), (Some(old.token), Some((2, 1))));
    assert_eq!(reads.send(7, old.token, 200, page.as_bytes()), STALE);
    reads.reply(&replacement.unwrap(), page.as_bytes());
    assert_eq!(reads.terminal(3, 0), page.as_bytes());

    // Other reads stay pending.
    let requests = reads.start_viewer(4, 20, &[]);
    let items = reads.start_viewer(5, 19, &[]);
    reads.reply(&requests, NO_SCOPE.as_bytes());
    assert_eq!(reads.failure(4), (52, 2));
    reads.reply(&items, page.as_bytes());
    reads.terminal(5, 0);
}
