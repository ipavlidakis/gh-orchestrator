use super::*;
use gh_rust_github_core::viewer_writes::{
    TextAdmission, TextChange, TextCommand, TextDispatch, TextFailure, TextOutcome, TextPreflight,
    TextSubmission, TextUpdate, ViewerWriteAdmissionError,
};

const SUMMARY: &str = include_str!("../fixtures/viewer/summary.response.json");
const READ: &str = include_str!("../fixtures/viewer/summary.request.json");
const TASK: &str = include_str!("../fixtures/viewer_writes/description-task.request.json");
const TEXT: &str = include_str!("../fixtures/viewer_writes/update-text.request.json");
const ORIGINAL_TITLE: &str = "Keep Conversation independent";
const ORIGINAL_BODY: &str = "Summary body";
const TITLE: &str = "  Ready / \"Ship\"  ";
const BODY: &str = "Summary / Cafe\u{301}\nNext";
const TASK_BEFORE: &str = "👩‍💻 Intro\r\n- [ ] Ship **safely**\r\n- [X] Keep `code`\r\n";
const TASK_AFTER: &str = "👩‍💻 Intro\r\n- [x] Ship **safely**\r\n- [X] Keep `code`\r\n";
const HTML: &str = "<p>Saved by GitHub</p>";

#[test]
fn text_and_description_writes_match_swift_requests_and_typed_server_html() {
    let mut f = Fixture::new();
    let before = summary(ORIGINAL_TITLE, TASK_BEFORE, None);
    let task = start(&mut f, checkbox(COMMAND, TASK_BEFORE, 16, true), &before);
    assert_eq!(f.last_request_body(), READ);
    assert_eq!(
        f.wire.0.borrow().last().unwrap().1.operation,
        "pullRequestWritePreflight"
    );
    assert_post(&f, COMMAND, TASK, "setPullRequestDescriptionTask");
    let expected = TextUpdate::Description {
        id: "PR_fixture".into(),
        body: TASK_AFTER.into(),
        body_html: HTML.into(),
    };
    let mutation = ack("PR_fixture", None, TASK_AFTER, Some(HTML));
    assert_eq!(
        finish(&mut f, task, Ok(response(200, &mutation)), VIEWER),
        TextOutcome::Confirmed(expected)
    );

    let text = start(&mut f, edit(COMMAND + 1), SUMMARY);
    assert_eq!(f.last_request_body(), READ);
    assert_post(&f, COMMAND + 1, TEXT, "updatePullRequestText");
    // Swift accepts the typed server rendering and text for the same node.
    let expected = TextUpdate::Text {
        id: "PR_fixture".into(),
        title: "Ready / Ship".into(),
        body: BODY.into(),
        body_html: HTML.into(),
    };
    let mutation = ack("PR_fixture", Some("Ready / Ship"), BODY, Some(HTML));
    assert_eq!(
        finish(&mut f, text, Ok(response(200, &mutation)), VIEWER),
        TextOutcome::Confirmed(expected)
    );
    assert_eq!(f.posts.len(), 2);
    assert_eq!(f.wire.0.borrow().len(), 2);
}

#[test]
fn utf16_offsets_follow_swift_lines_lists_fences_and_comments() {
    let mut f = Fixture::new();
    let body = concat!(
        "👩‍💻 Intro\r\n```md\r\n- [ ] example\r\n```\r\n",
        "<!--\r\n- [x] hidden\r\n--> and - [ ] still hidden\r\n",
        "- [ ] real \u{0085}  * [X] nested\u{2028}> 1. [x] quoted\u{2029}",
        "> 5) ~~~~lang\r\n> - [ ] fenced\r\n> ~~~\r\n> - [ ] still fenced\r\n> ~~~~\u{200b}\r\n",
        "> > 123456789) [ ] deep\n1234567890) [ ] too many digits\n- [ ]no separator\n",
        "- [ ] inline <!-- comment -->\n- [ ]\u{000b}\n- [ ] visible\n<!-- unclosed\n- [ ] never hidden end",
    );
    let current = summary(ORIGINAL_TITLE, body, Some(HTML));
    for (index, (marker, checked)) in [
        ("[ ] real", false),
        ("[X] nested", true),
        ("[x] quoted", true),
        ("[ ] deep", false),
        ("[ ]\u{000b}", false),
        ("[ ] visible", false),
    ]
    .into_iter()
    .enumerate()
    {
        let command = checkbox(COMMAND + index as u128, body, offset(body, marker), checked);
        let preflight = begin(&mut f, command).preflight.unwrap();
        let completion = f.last_reply(200, &current);
        let TextDispatch::AlreadyApplied(update) =
            submit(&mut f, preflight, completion, VIEWER).unwrap()
        else {
            panic!("expected a valid unchanged task")
        };
        let expected = TextUpdate::Description {
            id: "PR_fixture".into(),
            body: body.into(),
            body_html: HTML.into(),
        };
        assert_eq!(update, expected);
    }
    for (index, marker) in [
        "[ ] example",
        "[x] hidden",
        "[ ] still hidden",
        "[ ] fenced",
        "[ ] still fenced",
        "[ ] too many digits",
        "[ ]no separator",
        "[ ] inline",
        "[ ] never hidden end",
    ]
    .into_iter()
    .enumerate()
    {
        let command = checkbox(
            COMMAND + 10 + index as u128,
            body,
            offset(body, marker),
            true,
        );
        let preflight = begin(&mut f, command).preflight.unwrap();
        let completion = f.last_reply(200, &current);
        assert_eq!(
            submit(&mut f, preflight, completion, VIEWER).err(),
            Some(TextFailure::InvalidTaskOffset)
        );
    }
    assert!(f.posts.is_empty());
}

#[test]
fn byte_indices_nonmarkers_and_html_inputs_cannot_select_a_task() {
    let mut f = Fixture::new();
    let inputs = "- [ ] ambiguous\n<InPuT type='checkbox'>";
    for (index, (body, position)) in [
        (TASK_BEFORE, (TASK_BEFORE.find("[ ]").unwrap() + 1) as i64),
        (TASK_BEFORE, 15),
        (TASK_BEFORE, -1),
        (TASK_BEFORE, i64::MAX),
        (inputs, offset(inputs, "[ ] ambiguous")),
    ]
    .into_iter()
    .enumerate()
    {
        let preflight = begin(
            &mut f,
            checkbox(COMMAND + index as u128, body, position, true),
        )
        .preflight
        .unwrap();
        let completion = f.last_reply(200, &summary(ORIGINAL_TITLE, body, Some(HTML)));
        assert_eq!(
            submit(&mut f, preflight, completion, VIEWER).err(),
            Some(TextFailure::InvalidTaskOffset)
        );
    }
    assert!(f.posts.is_empty());
}

#[test]
fn fresh_permission_precedes_noop_and_bytewise_baseline_validation() {
    let mut f = Fixture::new();
    for invalid in ["", " \u{200b}\u{0085}\r\n"] {
        let mut command = edit(COMMAND);
        let TextChange::Text { title, .. } = &mut command.change else {
            unreachable!()
        };
        *title = invalid.into();
        assert_eq!(
            begin(&mut f, command).preflight.err(),
            Some(TextFailure::EmptyTitle)
        );
    }
    assert!(f.wire.0.borrow().is_empty());
    let already = summary(TITLE, BODY, Some(HTML));
    let denied = already.replace("\"viewerCanUpdate\": true", "\"viewerCanUpdate\": false");
    let missing = already.replace("\"id\": \"PR_fixture\"", "\"id\": null");
    for (index, (command, current)) in [
        (edit(COMMAND), denied),
        (edit(COMMAND + 1), missing),
        (
            checkbox(COMMAND + 2, TASK_BEFORE, -1, true),
            SUMMARY.replace("\"viewerCanUpdate\": true", "\"viewerCanUpdate\": null"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let preflight = begin(&mut f, command).preflight.unwrap();
        let completion = f.last_reply(200, &current);
        assert_eq!(
            submit(&mut f, preflight, completion, VIEWER).err(),
            Some(TextFailure::Unavailable),
            "case {index}"
        );
    }
    for (index, (command, current)) in [
        (edit(COMMAND + 3), already),
        (
            checkbox(COMMAND + 4, TASK_BEFORE, 16, true),
            summary(ORIGINAL_TITLE, TASK_AFTER, Some(HTML)),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let preflight = begin(&mut f, command).preflight.unwrap();
        let completion = f.last_reply(200, &current);
        let TextDispatch::AlreadyApplied(value) =
            submit(&mut f, preflight, completion, VIEWER).unwrap()
        else {
            panic!("expected the applied update")
        };
        match value {
            TextUpdate::Text {
                body, body_html, ..
            } => {
                assert_eq!(index, 0);
                assert_eq!(body, BODY);
                assert_eq!(body_html, HTML);
            }
            TextUpdate::Description {
                body, body_html, ..
            } => {
                assert_eq!(index, 1);
                assert_eq!(body, TASK_AFTER);
                assert_eq!(body_html, HTML);
            }
        }
    }
    let mut bytes = edit(COMMAND + 5);
    let TextChange::Text {
        expected_title,
        expected_body,
        ..
    } = &mut bytes.change
    else {
        unreachable!()
    };
    *expected_title = "Cafe\u{301}".into();
    *expected_body = "Cafe\u{301}".into();
    let task_baseline = "- [ ] Cafe\u{301}";
    for (index, (command, current)) in [
        (bytes, summary("Café", "Cafe\u{301}", Some(HTML))),
        (edit(COMMAND + 6), summary(ORIGINAL_TITLE, BODY, None)),
        (
            checkbox(COMMAND + 7, TASK_BEFORE, 16, true),
            summary(ORIGINAL_TITLE, TASK_AFTER, None),
        ),
        (
            checkbox(COMMAND + 8, task_baseline, 3, true),
            summary(ORIGINAL_TITLE, "- [ ] Café", Some(HTML)),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let preflight = begin(&mut f, command).preflight.unwrap();
        let completion = f.last_reply(200, &current);
        assert_eq!(
            submit(&mut f, preflight, completion, VIEWER).err(),
            Some(TextFailure::StaleText),
            "case {index}"
        );
    }
    assert!(f.posts.is_empty());
}

#[test]
fn missing_html_can_require_a_write_when_the_original_baseline_still_matches() {
    let mut f = Fixture::new();
    let before = summary(ORIGINAL_TITLE, TASK_BEFORE, None);
    let command = checkbox(COMMAND, TASK_BEFORE, offset(TASK_BEFORE, "[X] Keep"), true);
    let sent = start(&mut f, command, &before);
    let post = f.posts.last().unwrap();
    let expected = TASK.trim_end().replace("[x] Ship", "[ ] Ship");
    assert_eq!(post.body, expected.as_bytes());
    assert_eq!(
        finish(
            &mut f,
            sent,
            Ok(response(
                200,
                &ack("PR_fixture", None, TASK_BEFORE, Some(HTML))
            )),
            VIEWER
        ),
        TextOutcome::Confirmed(TextUpdate::Description {
            id: "PR_fixture".into(),
            body: TASK_BEFORE.into(),
            body_html: HTML.into()
        })
    );
    assert_eq!(f.wire.0.borrow().len(), 1);
}

#[test]
fn unsuccessful_acknowledgement_preserves_uncertainty_without_an_automatic_read_or_replay() {
    let mut f = Fixture::new();
    let partial = envelope_error(
        &ack("PR_fixture", Some(TITLE), BODY, Some(HTML)),
        "FORBIDDEN",
        r#"["updatePullRequest","pullRequest","bodyHTML"]"#,
    );
    for (index, reply) in [
        Err(TransportFailure),
        Ok(response(503, "fixture lost")),
        Ok(response(
            200,
            &ack("other-node", Some(TITLE), BODY, Some(HTML)),
        )),
        Ok(response(200, &ack("PR_fixture", None, BODY, Some(HTML)))),
        Ok(response(200, &ack("PR_fixture", Some(TITLE), BODY, None))),
        Ok(response(200, &partial)),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let sent = start(&mut f, edit(id), SUMMARY);
        assert_eq!(
            finish(&mut f, sent, reply, VIEWER),
            TextOutcome::Uncertain { command_id: id }
        );
        assert_eq!(
            begin(&mut f, edit(id)).preflight.err(),
            Some(TextFailure::Admission(
                ViewerWriteAdmissionError::DuplicateCommand
            ))
        );
    }
    let sent = start(&mut f, edit(COMMAND + 10), SUMMARY);
    let denied = envelope_error(r#"{"data":null}"#, "FORBIDDEN", r#"["updatePullRequest"]"#);
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &denied)), VIEWER),
        TextOutcome::Rejected(FileViewedRejection::GraphQlRejected)
    );
    assert_eq!(f.posts.len(), 7);
    assert_eq!(f.wire.0.borrow().len(), 7);
}

#[test]
fn preflight_is_targeted_and_retired_viewers_cannot_submit_or_publish() {
    let mut f = Fixture::new();
    let first = begin(&mut f, edit(COMMAND)).preflight.unwrap();
    let request = f.wire.0.borrow()[0].1.clone();
    let mut ordinary = request;
    ordinary.operation = "pullRequestSummary".into();
    let ordinary = f.reads.subscribe(f.viewer.scope(), ordinary).unwrap();
    let refreshed = begin(&mut f, edit(COMMAND + 1));
    assert_cancelled(refreshed.invalidated, first.subscription());
    assert_eq!(f.reply_at(1, 200, SUMMARY).subscription, ordinary);
    let held = f.last_reply(200, SUMMARY);
    assert_eq!(
        submit(&mut f, refreshed.preflight.unwrap(), held, VIEWER + 1).err(),
        Some(TextFailure::Admission(
            ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired)
        ))
    );
    assert!(f.posts.is_empty());

    let command_id = COMMAND + 2;
    let sent = start(&mut f, edit(command_id), SUMMARY);
    assert_eq!(
        f.begin(command(command_id, true)).preflight.err(),
        Some(FileViewedPreflightError::DuplicateCommand)
    );
    f.replace_lease();
    let response = ack("PR_fixture", Some(TITLE), BODY, Some(HTML));
    assert_eq!(
        finish(&mut f, sent, Ok(super::response(200, &response)), VIEWER),
        TextOutcome::Uncertain { command_id }
    );
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.wire.0.borrow().len(), 4);
}

fn offset(body: &str, marker: &str) -> i64 {
    (body[..body.find(marker).unwrap()].encode_utf16().count() + 1) as i64
}

fn checkbox(id: u128, body: &str, offset: i64, checked: bool) -> TextCommand {
    TextCommand {
        id,
        change: TextChange::DescriptionTask {
            offset,
            checked,
            expected_body: body.into(),
        },
    }
}

fn edit(id: u128) -> TextCommand {
    TextCommand {
        id,
        change: TextChange::Text {
            title: TITLE.into(),
            body: BODY.into(),
            expected_title: ORIGINAL_TITLE.into(),
            expected_body: ORIGINAL_BODY.into(),
        },
    }
}

fn json_string(source: &str) -> String {
    let mut escaped = String::from("\"");
    for character in source.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\u{0}'..='\u{1f}' => escaped.push_str(&format!("\\u{:04x}", character as u32)),
            value => escaped.push(value),
        }
    }
    escaped.push('"');
    escaped
}

fn summary(title: &str, body: &str, html: Option<&str>) -> String {
    let html = html.map_or_else(|| "null".into(), json_string);
    SUMMARY
        .replace(
            r#""title": "Keep Conversation independent""#,
            &format!("\"title\": {}", json_string(title)),
        )
        .replace(
            r#""body": "Summary body""#,
            &format!("\"body\": {}", json_string(body)),
        )
        .replace(
            r#""bodyHTML": "<p>Summary body</p>""#,
            &format!("\"bodyHTML\": {html}"),
        )
}

fn ack(id: &str, title: Option<&str>, body: &str, html: Option<&str>) -> String {
    let html = html.map_or_else(|| "null".into(), json_string);
    let title = title.map_or_else(String::new, |title| {
        format!("\"title\": {},", json_string(title))
    });
    let body = json_string(body);
    format!(
        r#"{{"data":{{"updatePullRequest":{{"pullRequest":{{"id":"{id}",{title}"body":{body},"bodyHTML":{html}}}}}}}}}"#
    )
}

fn begin(f: &mut Fixture, command: TextCommand) -> TextAdmission {
    f.writes.begin_text_edit(
        command,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    )
}

fn start(f: &mut Fixture, command: TextCommand, current: &str) -> TextSubmission {
    let preflight = begin(f, command).preflight.unwrap();
    let completion = f.last_reply(200, current);
    assert_eq!(completion.subscription, preflight.subscription());
    let TextDispatch::Submitted(sent) = submit(f, preflight, completion, VIEWER).unwrap() else {
        panic!("expected one mutation")
    };
    sent
}

fn submit(
    f: &mut Fixture,
    preflight: TextPreflight,
    completion: Completion,
    viewer_id: u128,
) -> Result<TextDispatch, TextFailure> {
    preflight.submit(
        completion,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &Fields,
        |post| f.posts.push(post),
    )
}

fn finish(
    f: &mut Fixture,
    submission: TextSubmission,
    reply: Result<Response, TransportFailure>,
    viewer_id: u128,
) -> TextOutcome {
    submission.finish(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
    )
}

fn assert_post(f: &Fixture, command_id: u128, expected: &str, operation: &str) {
    let post = f.posts.last().unwrap();
    assert_eq!(post.body, expected.trim_end().as_bytes());
    assert_eq!(post.operation, operation);
    assert_eq!(post.command_id, command_id);
    assert_eq!(post.scope, f.viewer.scope());
    assert_eq!(post.scope.lease(), Some(CREDENTIALS.lease));
    assert!(post.origin == f.endpoints.graphql_origin);
    assert_eq!(post.target, f.endpoints.graphql_target);
}

struct Fields;

impl DetailFields for Fields {
    fn url(&self, value: &str) -> Option<String> {
        value.starts_with("https://").then(|| value.to_owned())
    }
    fn url_parts(&self, _: &str) -> Option<DetailUrlParts> {
        None
    }
    fn date(&self, value: &str) -> Option<SystemTime> {
        (value == "2026-10-10T00:00:00.500Z")
            .then(|| SystemTime::UNIX_EPOCH + Duration::from_millis(1_791_590_400_500))
    }
}
