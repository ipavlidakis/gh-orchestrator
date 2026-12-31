use super::*;
use gh_rust_github_core::json::ErrorKind;
use std::cell::RefCell;
use std::rc::Rc;

#[path = "checks.rs"]
mod checks;
#[path = "commits.rs"]
mod commits;
#[path = "conversation.rs"]
mod conversation;

const CATALOG_FIRST: &[u8] = include_bytes!("../fixtures/viewer/catalog-first.request.json");
const CATALOG_NEXT: &[u8] = include_bytes!("../fixtures/viewer/catalog-next.request.json");
const OPAQUE_CURSOR: &[u8] =
    include_bytes!("../fixtures/viewer/catalog-opaque-cursor.request.json");
const REVISION_REQUEST: &[u8] = include_bytes!("../fixtures/viewer/revision.request.json");
const BASELINE_REVISION: &str =
    r#"{"baseRefOid":"fixture-base","headRefOid":"fixture-head","id":"fixture-pr"}"#;

#[derive(Default)]
struct Wire {
    sent: Vec<(AttemptId, ReadRequest)>,
    cancelled: Vec<AttemptId>,
}

#[derive(Clone, Default)]
struct FixtureTransport(Rc<RefCell<Wire>>);

impl Transport for FixtureTransport {
    fn send(
        &mut self,
        attempt: AttemptId,
        _: ReadScope,
        request: &ReadRequest,
        _: Option<&Validator>,
    ) {
        self.0.borrow_mut().sent.push((attempt, request.clone()));
    }

    fn cancel(&mut self, attempt: AttemptId) {
        self.0.borrow_mut().cancelled.push(attempt);
    }
}

struct Fixture {
    viewer: ViewerReads,
    catalog: DashboardCatalog,
    reads: ReadCoordinator<Offline, FixtureTransport>,
    wire: FixtureTransport,
    endpoints: ViewerFilesEndpoints,
}

impl Fixture {
    fn new() -> Self {
        let wire = FixtureTransport::default();
        let mut reads = ReadCoordinator::new(Offline, wire.clone(), ReadPolicy::STANDARD);
        reads.install_credentials(CREDENTIALS).unwrap();
        let (dashboard, reference) = dashboard();
        let mut viewer =
            ViewerReads::from_dashboard(&dashboard, GENERATION, &reference, &reads).unwrap();
        viewer.set_files_visible(true);
        let endpoints = ViewerFilesEndpoints {
            rest_origin: Origin::new("https", "rest.example.test", Some(444)),
            rest_base_path: String::new(),
            graphql_origin: Origin::new("https", "graphql.example.test", None),
            graphql_target: "/graphql".into(),
        };
        Self {
            viewer,
            catalog: dashboard,
            reads,
            wire,
            endpoints,
        }
    }

    fn subscribe(&mut self, request: &ViewerRequest) -> ViewerFilesSubscription {
        self.viewer
            .subscribe_files_read(request, GENERATION, &self.endpoints, &mut self.reads)
            .unwrap()
    }

    fn send(
        &mut self,
        planned: ViewerRequest,
    ) -> (ViewerFilesSubscription, AttemptId, ReadRequest) {
        let subscription = self.subscribe(&planned);
        let wire = self.wire.0.borrow();
        let (attempt, request) = wire.sent.last().unwrap();
        (subscription, *attempt, request.clone())
    }

    fn files(&mut self) -> (ViewerFilesSubscription, AttemptId, ReadRequest) {
        let request = self.viewer.request_files().unwrap().unwrap();
        self.send(request)
    }

    fn patch(&mut self, page: usize) -> (ViewerFilesSubscription, AttemptId, ReadRequest) {
        let request = self.viewer.request_patch(page).unwrap().unwrap();
        self.send(request)
    }

    fn complete(
        &mut self,
        subscription: &ViewerFilesSubscription,
        attempt: AttemptId,
        raw: impl AsRef<[u8]>,
    ) -> Result<Option<ViewerRequest>, ViewerFilesError> {
        let mut replies = self
            .reads
            .complete(attempt, Ok(response(200, raw.as_ref())));
        assert_eq!(replies.len(), 1);
        self.viewer
            .complete_files_read(subscription, replies.remove(0), GENERATION, &self.reads)
    }

    fn load_total(&mut self, total: usize) {
        let (reply, attempt, _) = self.files();
        self.complete(&reply, attempt, catalog(total, 1..=1, None))
            .unwrap();
    }
}

fn response(status: u16, raw: &[u8]) -> Response {
    Response {
        status,
        body: raw.to_vec(),
        cache: CacheHeaders::default(),
        rate_limit: None,
    }
}

fn envelope(pr: &str) -> String {
    format!(r#"{{"data":{{"repository":{{"pullRequest":{pr}}}}}}}"#)
}

fn catalog(
    total: usize,
    range: std::ops::RangeInclusive<usize>,
    cursor_json: Option<&str>,
) -> String {
    // The #41 Swift transport constructs the same sorted GraphQL payload.
    let nodes = range.map(|index| format!(
        r#"{{"additions":1,"changeType":"MODIFIED","deletions":1,"path":"File{index}.swift","viewerViewedState":"UNVIEWED"}}"#
    )).collect::<Vec<_>>().join(",");
    let info = match cursor_json {
        Some(cursor) => format!(r#"{{"endCursor":{cursor},"hasNextPage":true}}"#),
        None => r#"{"hasNextPage":false}"#.into(),
    };
    envelope(&format!(
        r#"{{"baseRefOid":"fixture-base","changedFiles":{total},"files":{{"nodes":[{nodes}],"pageInfo":{info}}},"headRefOid":"fixture-head","id":"fixture-pr"}}"#
    ))
}

fn patches(range: std::ops::RangeInclusive<usize>) -> String {
    let rows = range.map(|index| format!(
        r#"{{"filename":"File{index}.swift","patch":"@@ -1 +1 @@\n-old\n+new","sha":"blob{index}"}}"#
    )).collect::<Vec<_>>().join(",");
    format!("[{rows}]")
}

fn assert_post(request: &ReadRequest, operation: &str, body: &[u8]) {
    assert_eq!(request.kind.method(), "POST");
    assert_eq!(request.origin.host(), "graphql.example.test");
    assert_eq!(request.target, "/graphql");
    assert_eq!(request.operation, operation);
    assert_eq!(
        request.headers().get("content-type").map(String::as_str),
        Some("application/json")
    );
    assert_eq!(
        request.headers().get("accept").map(String::as_str),
        Some("application/json")
    );
    assert_eq!(request.headers().len(), 2);
    assert_eq!(request.body.as_deref(), Some(body));
}

#[test]
fn replays_swift_101_file_workload_with_exact_requests_and_response_sizes() {
    let mut fixture = Fixture::new();
    let mut observed = Vec::new();
    for (after, range, body) in [
        (Some(r#""catalog-next""#), 1..=100, CATALOG_FIRST),
        (None, 101..=101, CATALOG_NEXT),
    ] {
        let (reply, attempt, request) = fixture.files();
        assert_post(&request, "pullRequestDiffCatalog", body);
        let raw = catalog(101, range, after);
        observed.push((request.operation, raw.len()));
        fixture.complete(&reply, attempt, raw).unwrap();
    }
    assert_eq!(fixture.viewer.catalog().unwrap().files().len(), 101);
    assert_eq!(
        fixture
            .viewer
            .catalog()
            .unwrap()
            .file("File101.swift")
            .unwrap()
            .1,
        Some("catalog-next")
    );
    for (page, range) in [(1, 1..=100), (2, 101..=101)] {
        let (reply, attempt, request) = fixture.patch(page);
        assert_eq!(request.kind.method(), "GET");
        assert_eq!(request.origin.host(), "rest.example.test");
        assert_eq!(request.origin.port(), Some(444));
        assert_eq!(
            request.target,
            format!("/repos/fixture/project/pulls/1/files?per_page=100&page={page}")
        );
        assert_eq!(request.operation, "pullRequestDiffPatches");
        assert_eq!(
            request.headers().get("accept").map(String::as_str),
            Some("application/json")
        );
        assert_eq!(request.headers().len(), 1);
        assert!(request.body.is_none());
        let raw = patches(range);
        observed.push((request.operation, raw.len()));
        let confirm = fixture.complete(&reply, attempt, raw).unwrap().unwrap();
        assert!(
            fixture
                .viewer
                .patch_page()
                .is_none_or(|prior| prior.number < page)
        );
        let (reply, attempt, request) = fixture.send(confirm);
        assert_post(&request, "pullRequestDiffRevision", REVISION_REQUEST);
        let raw = envelope(BASELINE_REVISION);
        observed.push((request.operation, raw.len()));
        fixture.complete(&reply, attempt, raw).unwrap();
    }
    assert_eq!(
        fixture.viewer.patch_page().unwrap().entries[0].filename,
        "File101.swift"
    );
    // Retained #43 final workload, filesAfterConversation.
    assert_eq!(
        observed
            .iter()
            .map(|(op, bytes)| (op.as_str(), *bytes))
            .collect::<Vec<_>>(),
        [
            ("pullRequestDiffCatalog", 10_905),
            ("pullRequestDiffCatalog", 295),
            ("pullRequestDiffPatches", 7_685),
            ("pullRequestDiffRevision", 115),
            ("pullRequestDiffPatches", 80),
            ("pullRequestDiffRevision", 115),
        ]
    );
    assert_eq!(fixture.wire.0.borrow().sent.len(), 6);
}

#[test]
fn preserves_opaque_cursor_file_names_and_missing_patch_semantics() {
    let mut fixture = Fixture::new();
    let (reply, attempt, _) = fixture.files();
    let first = catalog(3, 1..=1, Some(r#""a\/b\"é\\\t""#))
        .replace(r#""additions":1"#, r#""additions":1e0"#)
        .replace(
            r#""path":"File1.swift""#,
            r#""path":"Sources\/é file.swift""#,
        )
        .replace(r#""changeType":"MODIFIED""#, r#""changeType":"RENAMED""#)
        .replace(
            r#""viewerViewedState":"UNVIEWED""#,
            r#""viewerViewedState":"VIEWED""#,
        )
        .replace(r#""nodes":["#, r#""nodes":[null,"#);
    fixture.complete(&reply, attempt, first).unwrap();
    let (reply, attempt, request) = fixture.files();
    assert_post(&request, "pullRequestDiffCatalog", OPAQUE_CURSOR);
    fixture
        .complete(&reply, attempt, catalog(3, 2..=3, None))
        .unwrap();
    let (renamed, cursor) = fixture
        .viewer
        .catalog()
        .unwrap()
        .file("Sources/é file.swift")
        .unwrap();
    assert_eq!(cursor, None);
    assert_eq!(renamed.additions, 1);
    assert_eq!(renamed.change_type, "RENAMED");
    assert_eq!(renamed.viewer_viewed_state, "VIEWED");

    let (reply, attempt, _) = fixture.patch(1);
    let raw = r#"[
      {"filename":"Sources\/é file.swift","previous_filename":"old\/é.swift","sha":"blob","patch":null},
      {"filename":"File2.swift","previous_filename":null,"sha":"blob"},
      {"filename":"File3.swift","sha":"blob","patch":""}
    ]"#;
    let confirm = fixture.complete(&reply, attempt, raw).unwrap().unwrap();
    let (reply, attempt, _) = fixture.send(confirm);
    fixture
        .complete(&reply, attempt, envelope(BASELINE_REVISION))
        .unwrap();
    let [rename, binary, empty] = fixture.viewer.patch_page().unwrap().entries.as_slice() else {
        panic!("three entries expected");
    };
    assert_eq!(rename.filename, "Sources/é file.swift");
    assert_eq!(rename.previous_filename.as_deref(), Some("old/é.swift"));
    assert_eq!(
        rename.unavailable(),
        Some("GitHub did not supply a text patch for this file.")
    );
    assert_eq!(binary.unavailable(), rename.unavailable());
    assert_eq!(binary.previous_filename, None);
    assert_eq!(empty.patch.as_deref(), Some(""));
    assert_eq!(empty.unavailable(), None);
}

#[test]
fn replays_swift_page_21_and_preserves_old_line_5500() {
    let mut fixture = Fixture::new();
    fixture.endpoints.rest_base_path = "/api/v3/".into();
    let (reply, attempt, _) = fixture.files();
    let selected = catalog(2_100, 2_100..=2_100, None);
    fixture.complete(&reply, attempt, selected).unwrap();
    assert!(
        fixture
            .viewer
            .catalog()
            .unwrap()
            .file("File2100.swift")
            .is_some()
    );

    let (reply, attempt, request) = fixture.patch(21);
    assert_eq!(
        request.target,
        "/api/v3/repos/fixture/project/pulls/1/files?per_page=100&page=21"
    );
    let mut expected = String::from("@@ -1,6000 +1,6000 @@\n");
    for line in 1..=6_000 {
        expected.push_str(&format!(" line {line} of the selected fixture file\n"));
    }
    assert!(expected.len() > 64 * 1024);
    let body = format!(
        r#"[{{"filename":"File2100.swift","sha":"blob2100","patch":"{}"}}]"#,
        expected.replace('\n', "\\n")
    );
    let confirm = fixture.complete(&reply, attempt, body).unwrap().unwrap();
    assert!(fixture.viewer.patch_page().is_none());
    let (reply, attempt, _) = fixture.send(confirm);
    fixture
        .complete(&reply, attempt, envelope(BASELINE_REVISION))
        .unwrap();
    let patch = &fixture.viewer.patch_page().unwrap().entries[0];
    assert_eq!(patch.filename, "File2100.swift");
    assert_eq!(patch.patch.as_deref(), Some(expected.as_str()));
    assert_eq!(
        patch.patch.as_deref().unwrap().lines().nth(5_500),
        Some(" line 5500 of the selected fixture file")
    );
    assert_eq!(fixture.wire.0.borrow().sent.len(), 3);
}

#[test]
fn absent_and_malformed_replies_preserve_last_good_and_are_retryable() {
    let mut fixture = Fixture::new();
    fixture.load_total(1);
    let (reply, attempt, _) = fixture.patch(1);
    let confirm = fixture
        .complete(&reply, attempt, patches(1..=1))
        .unwrap()
        .unwrap();
    let (reply, attempt, _) = fixture.send(confirm);
    fixture
        .complete(&reply, attempt, envelope(BASELINE_REVISION))
        .unwrap();

    fixture.viewer.refresh_files().unwrap();
    for (body, error) in [
        (r#"{"data":null}"#, ViewerFilesError::MissingData),
        (
            r#"{"data":{"repository":null}}"#,
            ViewerFilesError::MissingPullRequest,
        ),
        (
            r#"{"data":{"repository":{}}}"#,
            ViewerFilesError::MissingPullRequest,
        ),
        (
            r#"{"errors":[{"message":" denied ","path":false}],"data":3}"#,
            ViewerFilesError::GraphQl(vec!["denied".into()]),
        ),
        (
            r#"{"errors":[{"message":false}]}"#,
            ViewerFilesError::InvalidField("message"),
        ),
        (
            r#"{"data":{"repository":{"pullRequest":{"files":[]}}}}"#,
            ViewerFilesError::InvalidField("files"),
        ),
    ] {
        let (reply, attempt, _) = fixture.files();
        assert_eq!(fixture.complete(&reply, attempt, body).err(), Some(error));
        assert_eq!(fixture.viewer.catalog().unwrap().files().len(), 1);
        assert_eq!(fixture.viewer.patch_page().unwrap().number, 1);
    }
    let raw =
        catalog(1, 1..=1, None).replace(r#"{"data":"#, r#"{"errors":[{"message":" "}],"data":"#);
    let (reply, attempt, _) = fixture.files();
    fixture.complete(&reply, attempt, raw).unwrap();

    for (body, field) in [
        ("[null]", "filename"),
        (r#"[{"filename":"x","sha":"s","patch":42}]"#, "patch"),
        (
            r#"[{"filename":"x","sha":"s","previous_filename":false}]"#,
            "previous_filename",
        ),
    ] {
        let (reply, attempt, _) = fixture.patch(1);
        assert_eq!(
            fixture.complete(&reply, attempt, body).err(),
            Some(ViewerFilesError::InvalidField(field))
        );
        assert_eq!(
            fixture.viewer.patch_page().unwrap().entries[0].filename,
            "File1.swift"
        );
    }
    let (reply, attempt, _) = fixture.patch(1);
    let confirm = fixture
        .complete(&reply, attempt, patches(2..=2))
        .unwrap()
        .unwrap();
    let (reply, attempt, _) = fixture.send(confirm);
    assert_eq!(
        fixture.complete(&reply, attempt, envelope("{}")).err(),
        Some(ViewerFilesError::InvalidField("id"))
    );
    assert_eq!(
        fixture.viewer.patch_page().unwrap().entries[0].filename,
        "File1.swift"
    );

    let (reply, attempt, _) = fixture.patch(1);
    let confirm = fixture
        .complete(&reply, attempt, patches(2..=2))
        .unwrap()
        .unwrap();
    let (reply, attempt, _) = fixture.send(confirm);
    let changed = envelope(&BASELINE_REVISION.replace("fixture-base", "moved-base"));
    assert_eq!(
        fixture.complete(&reply, attempt, changed).err(),
        Some(ViewerError::DiffRevisionChanged.into())
    );
    assert!(fixture.viewer.patch_page().is_none());
}

#[test]
fn bounds_raw_responses_and_does_not_decode_http_failures() {
    let mut fixture = Fixture::new();
    let (reply, attempt, _) = fixture.files();
    let completion = fixture
        .reads
        .complete(attempt, Ok(response(403, b"not JSON")))
        .remove(0);
    assert_eq!(
        fixture
            .viewer
            .complete_files_read(&reply, completion, GENERATION, &fixture.reads)
            .err(),
        Some(ViewerFilesError::Read(ReadError::HttpStatus(403))),
    );

    let (reply, attempt, _) = fixture.files();
    let error = fixture
        .complete(&reply, attempt, vec![b'x'; LARGE_RESPONSE_BYTES + 1])
        .err()
        .unwrap();
    assert!(matches!(error, ViewerFilesError::Json(error) if error.kind == ErrorKind::Size));
    let (reply, attempt, _) = fixture.files();
    let error = fixture.complete(&reply, attempt, b"{").err().unwrap();
    assert!(matches!(error, ViewerFilesError::Json(error) if error.kind == ErrorKind::Syntax));
    let (reply, attempt, _) = fixture.files();
    assert_eq!(
        fixture
            .complete(&reply, attempt, catalog(101, 1..=101, None))
            .err(),
        Some(ViewerError::InvalidFilePage.into())
    );

    fixture.load_total(1);
    let (reply, attempt, _) = fixture.patch(1);
    let error = fixture
        .complete(&reply, attempt, vec![b'x'; PATCH_RESPONSE_BYTES + 1])
        .err()
        .unwrap();
    assert!(matches!(error, ViewerFilesError::Json(error) if error.kind == ErrorKind::Size));
    let (reply, attempt, _) = fixture.patch(1);
    assert_eq!(
        fixture.complete(&reply, attempt, patches(1..=101)).err(),
        Some(ViewerError::InvalidPatchPage.into())
    );
}

#[test]
fn each_read_requests_the_limit_that_its_decoder_accepts() {
    let padded = |body: String, size: usize| {
        let mut bytes = body.into_bytes();
        bytes.resize(size, b' ');
        bytes
    };
    let mut fixture = Fixture::new();
    let (reply, attempt, request) = fixture.files();
    assert_eq!(request.maximum_response_bytes(), Some(LARGE_RESPONSE_BYTES));
    fixture
        .complete(
            &reply,
            attempt,
            padded(catalog(1, 1..=1, None), LARGE_RESPONSE_BYTES),
        )
        .unwrap();

    let (reply, attempt, request) = fixture.patch(1);
    assert_eq!(request.maximum_response_bytes(), Some(PATCH_RESPONSE_BYTES));
    let revision = fixture
        .complete(
            &reply,
            attempt,
            padded(patches(1..=1), PATCH_RESPONSE_BYTES),
        )
        .unwrap()
        .unwrap();
    // The revision read returns three fields, so it keeps the ordinary limit.
    assert_eq!(fixture.send(revision).2.maximum_response_bytes(), None);
}

#[test]
fn coordinator_cancellation_and_retirement_fence_held_bodies() {
    let mut fixture = Fixture::new();
    let (cancelled, attempt, _) = fixture.files();
    let completion = fixture.reads.cancel(cancelled.subscription()).unwrap();
    assert_eq!(
        fixture
            .viewer
            .complete_files_read(&cancelled, completion, GENERATION, &fixture.reads)
            .err(),
        Some(ViewerFilesError::Read(ReadError::Cancelled))
    );
    assert_eq!(fixture.wire.0.borrow().cancelled, [attempt]);
    assert!(
        fixture
            .reads
            .complete(attempt, Ok(response(200, b"not JSON")))
            .is_empty()
    );

    let (stale, attempt, _) = fixture.files();
    let completion = fixture
        .reads
        .complete(attempt, Ok(response(200, b"not JSON")))
        .remove(0);
    fixture.viewer.refresh_files().unwrap();
    let (current, attempt, _) = fixture.files();
    assert_eq!(
        fixture
            .viewer
            .complete_files_read(&stale, completion, GENERATION, &fixture.reads)
            .err(),
        Some(ViewerError::UnexpectedReply.into())
    );
    fixture
        .complete(&current, attempt, catalog(1, 1..=1, None))
        .unwrap();

    let (reply, attempt, _) = fixture.patch(1);
    let confirm = fixture
        .complete(&reply, attempt, patches(1..=1))
        .unwrap()
        .unwrap();
    let (reply, attempt, _) = fixture.send(confirm);
    let held = fixture
        .reads
        .complete(attempt, Ok(response(200, b"not JSON")))
        .remove(0);
    fixture
        .reads
        .install_credentials(CredentialScope {
            lease: LeaseId(10),
            ..CREDENTIALS
        })
        .unwrap();
    assert_eq!(
        fixture
            .viewer
            .complete_files_read(&reply, held, GENERATION, &fixture.reads)
            .err(),
        Some(ViewerError::Retired.into())
    );
    assert!(fixture.viewer.catalog().is_none());
    assert!(fixture.viewer.patch_page().is_none());
}

#[test]
fn a_file_read_names_one_changed_file_at_the_reviewed_commit() {
    let mut fixture = Fixture::new();
    let head = "0123456789abcdef0123456789abcdef01234567";
    let reply = |head: &str| {
        format!(r#"{{"data":{{"repository":{{"pullRequest":{{"headRefOid":"{head}"}},"object":{{"text":"a"}}}}}}}}"#)
    };
    // No read leaves before the catalog gives the reviewed commit.
    assert_eq!(
        fixture.viewer.request_file_text("File1.swift", head).err(),
        Some(ViewerError::DiffRevisionChanged)
    );
    let (reply_to, attempt, _) = fixture.files();
    let files = catalog(1, 1..=1, None).replace("fixture-head", head);
    fixture.complete(&reply_to, attempt, files).unwrap();
    assert_eq!(
        fixture.viewer.request_file_text("../secret", head).err(),
        Some(ViewerError::InvalidFilePage)
    );
    let request = fixture
        .viewer
        .request_file_text("File1.swift", head)
        .unwrap();
    let (subscribed, attempt, sent) = fixture.send(request);
    assert_eq!(sent.operation, "pullRequestDiffFileText");
    assert_eq!(sent.maximum_response_bytes(), Some(LARGE_RESPONSE_BYTES));
    let body = String::from_utf8(sent.body.clone().unwrap()).unwrap();
    assert!(body.contains(&format!(r#""expression":"{head}:File1.swift""#)));
    assert!(fixture
        .complete(&subscribed, attempt, reply(head).into_bytes())
        .unwrap()
        .is_none());

    let request = fixture
        .viewer
        .request_file_text("File1.swift", head)
        .unwrap();
    let (subscribed, attempt, _) = fixture.send(request);
    assert_eq!(
        fixture
            .complete(&subscribed, attempt, reply("another").into_bytes())
            .err(),
        Some(ViewerError::DiffRevisionChanged.into())
    );
}
