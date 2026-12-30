use gh_rust_github_core::{
    dashboard::{
        CatalogError, DashboardCatalog, DashboardGeneration, DashboardReference, ListingCategory,
        PullRequestNode, SearchNode, SearchPage,
    },
    dashboard_details::{DashboardScope, DetailFields, DetailUrlParts},
    reads::{
        AttemptId, CacheHeaders, Clock, Completion, CredentialScope, LeaseId, LimitKind, Origin,
        Partition, RateLimit, ReadCoordinator, ReadError, ReadPolicy, ReadRequest, ReadScope,
        Response, SessionIdentity, Subscription, Transport, TransportFailure, Validator,
    },
    viewer::{
        ChangedFile, DiffRevision, FileCatalogPage, ViewerConversationResult, ViewerEndpoints,
        ViewerError, ViewerReads,
    },
    viewer_writes::{
        FileViewedAdmission, FileViewedCommand, FileViewedGraphQlCode, FileViewedGraphQlFailure,
        FileViewedGraphQlReason, FileViewedOutcome, FileViewedPost, FileViewedPreflight,
        FileViewedPreflightError, FileViewedRejection, FileViewedScope, FileViewedSubmission,
        FileViewedWrites,
    },
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

#[path = "viewer_writes/comment.rs"]
mod comment;
#[path = "viewer_writes/comment_create.rs"]
mod comment_create;
#[path = "viewer_writes/conversation.rs"]
mod conversation;
#[path = "viewer_writes/lifecycle.rs"]
mod lifecycle;
#[path = "viewer_writes/line_comment.rs"]
mod line_comment;
#[path = "viewer_writes/merge.rs"]
mod merge;
#[path = "viewer_writes/metadata.rs"]
mod metadata;
#[path = "viewer_writes/review.rs"]
mod review;
#[path = "viewer_writes/reviewers.rs"]
mod reviewers;
#[path = "viewer_writes/text.rs"]
mod text;

const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PATH: &str = "Sources/quoted \"é\".swift";
const CURSOR: &str = "a/b\"é\\\t";
const GENERATION: DashboardGeneration = DashboardGeneration {
    account: SessionIdentity(7),
    configuration: 8,
    epoch: 1,
};
const CREDENTIALS: CredentialScope = CredentialScope {
    session: GENERATION.account,
    lease: LeaseId(9),
};
const VIEWER: u128 = 42;
const COMMAND: u128 = 0xff01_0000_0000_0000_0000_0000_0000_0023;
const PREFLIGHT: &str = include_str!("fixtures/viewer/revision.request.json");
const MARK: &str = include_str!("fixtures/viewer_writes/mark.request.json");
const UNMARK: &str = include_str!("fixtures/viewer_writes/unmark.request.json");
const CURRENT: &str = include_str!("fixtures/viewer_writes/preflight.response.json");
const ACKNOWLEDGED: &str = include_str!("fixtures/viewer_writes/acknowledged.response.json");
const READBACK: &str = include_str!("fixtures/viewer/catalog-opaque-cursor.request.json");
const VIEWED: &str = include_str!("fixtures/viewer_writes/readback.response.json");

#[test]
fn mark_and_unmark_match_swift_requests_and_leave_readback_to_the_app() {
    let mut f = Fixture::new();
    for (id, viewed, post, observed) in [
        (COMMAND, true, MARK, true),
        (COMMAND + 1, false, UNMARK, false),
    ] {
        let expected = revision();
        let preflight = f.begin(command(id, viewed)).preflight.unwrap();
        assert_eq!(f.last_request_body(), PREFLIGHT);
        let completion = f.last_reply(200, CURRENT);
        let submitted = f.submit(preflight, completion, VIEWER).unwrap();
        let wire = f.posts.last().unwrap();
        assert_eq!(wire.command_id, id);
        assert_eq!(wire.scope, f.viewer.scope());
        assert_eq!(wire.scope.lease(), Some(CREDENTIALS.lease));
        assert!(wire.origin == f.endpoints.graphql_origin);
        assert_eq!(wire.target, f.endpoints.graphql_target);
        assert_eq!(wire.operation, "setPullRequestFileViewed");
        assert_eq!(wire.body, post.trim_end().as_bytes());
        let requests = f.wire.0.borrow().len();
        assert_eq!(
            f.finish(submitted, Ok(response(200, ACKNOWLEDGED)), VIEWER),
            FileViewedOutcome::Acknowledged
        );
        assert_eq!(f.wire.0.borrow().len(), requests);

        let readback = f.readback();
        assert!(readback.invalidated.is_empty());
        readback.subscription.unwrap();
        assert_eq!(f.last_request_body(), READBACK);
        let body = if observed {
            VIEWED.to_owned()
        } else {
            VIEWED.replace("\"VIEWED\"", "\"UNVIEWED\"")
        };
        let completion = f.last_reply(200, &body);
        assert_eq!(
            f.complete_readback(completion),
            ViewerConversationResult::FileViewed(observed)
        );
        assert_eq!(f.viewer.diff_revision(), Some(&expected));
        assert_eq!(
            f.viewer
                .catalog()
                .unwrap()
                .file(PATH)
                .unwrap()
                .0
                .viewer_viewed_state,
            "UNVIEWED",
            "a confirmation read retains the displayed Files catalog"
        );
    }
    assert_eq!(f.posts.len(), 2);
    assert_eq!(f.wire.0.borrow().len(), 4);
}

#[test]
fn changed_node_base_head_or_path_and_denied_preflight_send_no_post() {
    let mut f = Fixture::new();
    for (index, field) in ["fixture-pr", "fixture-base", HEAD].into_iter().enumerate() {
        let preflight = f
            .begin(command(COMMAND + index as u128, true))
            .preflight
            .unwrap();
        let held = f.last_reply(200, &CURRENT.replace(field, "changed"));
        assert_eq!(
            f.submit(preflight, held, VIEWER).err(),
            Some(FileViewedPreflightError::TargetChanged)
        );
    }
    let mut wrong_file = command(COMMAND + 4, true);
    wrong_file.path = PATH.to_lowercase();
    assert_eq!(
        f.begin(wrong_file).preflight.err(),
        Some(FileViewedPreflightError::TargetChanged)
    );
    let mut stale_selection = command(COMMAND + 5, true);
    stale_selection.expected.base = "retired".into();
    assert_eq!(
        f.begin(stale_selection).preflight.err(),
        Some(FileViewedPreflightError::TargetChanged)
    );
    assert_eq!(f.wire.0.borrow().len(), 3);

    let preflight = f.begin(command(COMMAND + 6, true)).preflight.unwrap();
    let held = f.last_reply(403, "fixture denied");
    assert_eq!(
        f.submit(preflight, held, VIEWER).err(),
        Some(FileViewedPreflightError::Read(ReadError::HttpStatus(403)))
    );
    let preflight = f.begin(command(COMMAND + 7, true)).preflight.unwrap();
    let partial = envelope_error(CURRENT, "FORBIDDEN", r#"["repository", "pullRequest"]"#);
    let held = f.last_reply(200, &partial);
    assert_eq!(
        f.submit(preflight, held, VIEWER).err(),
        Some(FileViewedPreflightError::GraphQlRejected(graph_ql(
            FileViewedGraphQlReason::AccessDenied,
            FileViewedGraphQlCode::Forbidden
        )))
    );
    let preflight = f.begin(command(COMMAND + 8, true)).preflight.unwrap();
    let missing = r#"{"data":{"repository":null},"errors":[{"message":"Fixture target missing","extensions":{"code":"NOT_FOUND"},"path":["repository"]}]}"#;
    let held = f.last_reply(200, missing);
    assert_eq!(
        f.submit(preflight, held, VIEWER).err(),
        Some(FileViewedPreflightError::GraphQlRejected(graph_ql(
            FileViewedGraphQlReason::TargetUnavailable,
            FileViewedGraphQlCode::NotFound
        )))
    );
    assert!(f.posts.is_empty());
}

#[test]
fn ambiguous_post_consumes_the_command_even_when_payload_or_lease_changes() {
    let mut f = Fixture::new();
    let original = f.viewer.scope();
    let preflight = f.begin(command(COMMAND, true)).preflight.unwrap();
    assert_eq!(
        f.begin(command(COMMAND, false)).preflight.err(),
        Some(FileViewedPreflightError::DuplicateCommand)
    );
    let completion = f.last_reply(200, CURRENT);
    let submitted = f.submit(preflight, completion, VIEWER).unwrap();
    assert_eq!(
        f.finish(submitted, Err(TransportFailure), VIEWER),
        FileViewedOutcome::Uncertain {
            command_id: COMMAND
        }
    );

    let readback = f.readback();
    readback.subscription.unwrap();
    assert_eq!(f.last_request_body(), READBACK);
    // A disagreeing current flag is merely an observation, even after a lost reply.
    let still_unviewed = VIEWED.replace("\"VIEWED\"", "\"UNVIEWED\"");
    let completion = f.last_reply(200, &still_unviewed);
    assert_eq!(
        f.complete_readback(completion),
        ViewerConversationResult::FileViewed(false)
    );
    f.replace_lease();
    assert_ne!(original, f.viewer.scope());
    assert_eq!(
        f.begin(command(COMMAND, true)).preflight.err(),
        Some(FileViewedPreflightError::DuplicateCommand)
    );
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.wire.0.borrow().len(), 2);
}

#[test]
fn mutation_preserves_definite_denials_and_marks_ambiguous_evidence_uncertain() {
    let mut f = Fixture::new();
    let nested = envelope_error(ACKNOWLEDGED, "FORBIDDEN", r#"["action", "pullRequest"]"#);
    let unknown = envelope_error(ACKNOWLEDGED, "INTERNAL", r#"["action"]"#);
    let wrong = ACKNOWLEDGED.replace("fixture-base", "wrong-base");
    let cases = [
        (401, "denied", Some(FileViewedRejection::HttpStatus(401))),
        (403, "denied", Some(FileViewedRejection::HttpStatus(403))),
        (408, "timeout", None),
        (503, "unavailable", None),
        (200, &nested, None),
        (200, &unknown, None),
        (200, &wrong, None),
        (200, r#"{"data":{"action":null}}"#, None),
        (200, "malformed", None),
    ];
    for (index, (status, body, rejected)) in cases.into_iter().enumerate() {
        let id = COMMAND + index as u128;
        let expected = rejected.map_or(
            FileViewedOutcome::Uncertain { command_id: id },
            FileViewedOutcome::Rejected,
        );
        assert_eq!(f.write(id, response(status, body)), expected);
    }
    for (index, (kind, reason)) in [
        (
            "FORBIDDEN",
            graph_ql(
                FileViewedGraphQlReason::AccessDenied,
                FileViewedGraphQlCode::Forbidden,
            ),
        ),
        (
            "UNAUTHORIZED",
            graph_ql(
                FileViewedGraphQlReason::AccessDenied,
                FileViewedGraphQlCode::Unauthorized,
            ),
        ),
        (
            "INSUFFICIENT_SCOPES",
            graph_ql(
                FileViewedGraphQlReason::AccessDenied,
                FileViewedGraphQlCode::InsufficientScopes,
            ),
        ),
        (
            "NOT_FOUND",
            graph_ql(
                FileViewedGraphQlReason::TargetUnavailable,
                FileViewedGraphQlCode::NotFound,
            ),
        ),
        (
            "UNPROCESSABLE",
            graph_ql(
                FileViewedGraphQlReason::Rejected,
                FileViewedGraphQlCode::Unprocessable,
            ),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let denial = envelope_error(r#"{"data":{"action":null}}"#, kind, r#"["action"]"#);
        assert_eq!(
            f.write(COMMAND + 20 + index as u128, response(200, &denial)),
            FileViewedOutcome::Rejected(FileViewedRejection::FileViewedGraphQl(reason))
        );
    }
    let limit = RateLimit {
        status: 429,
        kind: LimitKind::Secondary,
        resource: Some("graphql".into()),
        retry_at: Duration::from_secs(60),
    };
    let mut throttled = response(429, "fixture rate limit");
    throttled.rate_limit = Some(limit.clone());
    assert_eq!(
        f.write(COMMAND + 30, throttled),
        FileViewedOutcome::Rejected(FileViewedRejection::RateLimited(limit))
    );
    assert_eq!(f.posts.len(), 15);
    assert_eq!(f.wire.0.borrow().len(), 15);
}

/// The body GitHub returned for a restricted organization, with a synthetic name.
const RESTRICTED: &str = r#"{"data":{"action":null},"errors":[{"type":"FORBIDDEN","path":["action"],"extensions":{"saml_failure":false,"ip_allow_list_failure":false},"locations":[{"line":2,"column":3}],"message":"Although you appear to have the correct authorization credentials, the `octo-labs` organization has enabled OAuth App access restrictions, meaning that data access to third-parties is limited. For more information on these restrictions, including how to enable this app, visit https://docs.github.com/articles/restricting-access-to-your-organization-s-data/"}]}"#;

#[test]
fn viewed_denials_keep_the_reason_and_the_original_code() {
    use FileViewedGraphQlCode::{Forbidden, InsufficientScopes, Unauthorized};
    use FileViewedGraphQlReason::{AccessDenied, IpNotAllowed, OAuthAppRestricted, SamlRequired};
    let saml = RESTRICTED.replace(r#""saml_failure":false"#, r#""saml_failure":true"#);
    let ip = RESTRICTED.replace(
        r#""ip_allow_list_failure":false"#,
        r#""ip_allow_list_failure":true"#,
    );
    let reworded = RESTRICTED.replace(
        "has enabled OAuth App access restrictions",
        "limits OAuth App access",
    );
    let malformed = RESTRICTED
        .replace("has enabled OAuth App access restrictions", "denied this")
        .replace(r#""saml_failure":false"#, r#""saml_failure":"true""#);
    let first = &RESTRICTED[RESTRICTED.find(r#"{"type""#).unwrap()..RESTRICTED.len() - 2];
    let pair = |second: &str| RESTRICTED.replace(first, &format!("{first},{second}"));
    let mixed_reasons = pair(&first.replace(r#""saml_failure":false"#, r#""saml_failure":true"#));
    let mixed_codes = pair(&first.replace("FORBIDDEN", "UNAUTHORIZED"));
    let mut f = Fixture::new();
    for (index, (body, reason, code)) in [
        (RESTRICTED.to_owned(), OAuthAppRestricted, Some(Forbidden)),
        (
            RESTRICTED.replace("FORBIDDEN", "UNAUTHORIZED"),
            OAuthAppRestricted,
            Some(Unauthorized),
        ),
        (saml, SamlRequired, Some(Forbidden)),
        (ip, IpNotAllowed, Some(Forbidden)),
        (
            reworded.replace("FORBIDDEN", "INSUFFICIENT_SCOPES"),
            AccessDenied,
            Some(InsufficientScopes),
        ),
        (malformed, AccessDenied, Some(Forbidden)),
        (mixed_reasons, AccessDenied, Some(Forbidden)),
        (mixed_codes, OAuthAppRestricted, None),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            f.write(COMMAND + index as u128, response(200, &body)),
            FileViewedOutcome::Rejected(FileViewedRejection::FileViewedGraphQl(
                FileViewedGraphQlFailure { reason, code }
            )),
            "{body}"
        );
    }
}

#[test]
fn preflight_and_readback_invalidate_only_their_own_authenticated_targets() {
    let mut f = Fixture::new();
    let preflight = f.begin(command(COMMAND, false)).preflight.unwrap();
    let original = f.wire.0.borrow()[0].1.clone();
    f.reads.cancel(preflight.subscription()).unwrap();
    let scoped = f.viewer.scope();
    let public = f.reads.scope(Partition::Anonymous).unwrap();
    let mut same_pr = original.clone();
    same_pr.body = Some(PREFLIGHT.replace("fixture", "FIXTURE").into_bytes());
    let same = f.reads.subscribe(scoped, same_pr).unwrap();
    let mut different_pr = original.clone();
    different_pr.body = Some(
        PREFLIGHT
            .replace(r#""number":1"#, r#""number":2"#)
            .into_bytes(),
    );
    let other = f.reads.subscribe(scoped, different_pr).unwrap();
    let mut other_endpoint = original.clone();
    other_endpoint.target = "/another/graphql".into();
    let endpoint = f.reads.subscribe(scoped, other_endpoint).unwrap();
    let mut diff_revision = original.clone();
    diff_revision.operation = "pullRequestDiffRevision".into();
    let revision_read = f.reads.subscribe(scoped, diff_revision).unwrap();
    let public = f.reads.subscribe(public, original).unwrap();
    let admission = f.begin(command(COMMAND + 1, true));
    assert_cancelled(admission.invalidated, same);
    let completion = f.last_reply(200, CURRENT);
    let submitted = f
        .submit(admission.preflight.unwrap(), completion, VIEWER)
        .unwrap();
    assert_eq!(
        f.finish(submitted, Err(TransportFailure), VIEWER),
        FileViewedOutcome::Uncertain {
            command_id: COMMAND + 1
        }
    );
    assert_eq!(f.reply_at(2, 200, CURRENT).subscription, other);
    assert_eq!(f.reply_at(3, 200, CURRENT).subscription, endpoint);
    assert_eq!(f.reply_at(4, 200, CURRENT).subscription, revision_read);
    assert_eq!(f.reply_at(5, 200, CURRENT).subscription, public);

    let first = f.readback().subscription.unwrap();
    let mut other_page = f.wire.0.borrow().last().unwrap().1.clone();
    other_page.body = Some(
        READBACK
            .replace(r#""after":"a\/b\"é\\\t","#, "")
            .into_bytes(),
    );
    let other_page = f.reads.subscribe(scoped, other_page).unwrap();
    let readback = f.readback();
    assert_cancelled(readback.invalidated, first);
    assert_eq!(f.last_request_body(), READBACK);
    assert_eq!(f.reply_at(8, 200, CURRENT).subscription, other_page);
    let completion = f.last_reply(200, VIEWED);
    assert_eq!(completion.subscription, readback.subscription.unwrap());
    assert_eq!(
        f.complete_readback(completion),
        ViewerConversationResult::FileViewed(true)
    );
    assert_eq!(f.posts.len(), 1);
}

#[test]
fn original_peer_subscriber_and_current_revision_are_required_before_dispatch() {
    let mut f = Fixture::new();
    let preflight = f.begin(command(COMMAND, true)).preflight.unwrap();
    let held = f.last_reply(200, CURRENT);
    assert_eq!(
        f.submit(preflight, held, VIEWER + 1).err(),
        Some(FileViewedPreflightError::StaleViewer(ViewerError::Retired))
    );
    let other = f.begin(command(COMMAND + 1, false)).preflight.unwrap();
    let held = f.last_reply(200, CURRENT);
    let preflight = f.begin(command(COMMAND + 2, true)).preflight.unwrap();
    assert_ne!(other.subscription(), preflight.subscription());
    assert_eq!(
        f.submit(preflight, held, VIEWER).err(),
        Some(FileViewedPreflightError::UnexpectedCompletion)
    );

    let preflight = f.begin(command(COMMAND + 3, true)).preflight.unwrap();
    let held = f.last_reply(200, CURRENT);
    republish(&mut f.catalog, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    assert_eq!(
        f.submit(preflight, held, VIEWER).err(),
        Some(FileViewedPreflightError::StaleViewer(
            ViewerError::Dashboard(CatalogError::StaleReference)
        ))
    );
    assert!(f.posts.is_empty());
}

#[test]
fn buffered_preflight_and_post_are_fenced_when_the_credential_is_replaced() {
    let mut f = Fixture::new();
    let preflight = f.begin(command(COMMAND, true)).preflight.unwrap();
    let held = f.last_reply(200, CURRENT);
    let submitted = f.submit(preflight, held, VIEWER).unwrap();
    let preflight = f.begin(command(COMMAND + 1, false)).preflight.unwrap();
    let held = f.last_reply(200, CURRENT);
    f.reads
        .install_credentials(CredentialScope {
            session: SessionIdentity(10),
            lease: LeaseId(11),
        })
        .unwrap();
    assert_eq!(
        f.submit(preflight, held, VIEWER).err(),
        Some(FileViewedPreflightError::StaleViewer(ViewerError::Retired))
    );
    assert_eq!(
        f.finish(submitted, Ok(response(200, ACKNOWLEDGED)), VIEWER),
        FileViewedOutcome::Uncertain {
            command_id: COMMAND
        }
    );
    assert!(f.readback().subscription.is_err());
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.wire.0.borrow().len(), 2);
}

fn assert_cancelled(invalidated: Vec<Completion>, subscription: Subscription) {
    assert_eq!(invalidated.len(), 1);
    assert_eq!(invalidated[0].subscription, subscription);
    assert_eq!(invalidated[0].result, Err(ReadError::Cancelled));
}

fn revision() -> DiffRevision {
    DiffRevision {
        id: "fixture-pr".into(),
        base: "fixture-base".into(),
        head: HEAD.into(),
    }
}

fn command(id: u128, viewed: bool) -> FileViewedCommand {
    FileViewedCommand {
        id,
        viewed,
        path: PATH.into(),
        expected: revision(),
    }
}

fn graph_ql(
    reason: FileViewedGraphQlReason,
    code: FileViewedGraphQlCode,
) -> FileViewedGraphQlFailure {
    FileViewedGraphQlFailure {
        reason,
        code: Some(code),
    }
}

fn envelope_error(envelope: &str, kind: &str, path: &str) -> String {
    format!(
        r#"{{"errors":[{{"message":"synthetic upstream message","type":"{kind}","path":{path}}}],{}"#,
        &envelope[1..]
    )
}

fn response(status: u16, body: &str) -> Response {
    Response {
        status,
        body: body.as_bytes().to_vec(),
        cache: CacheHeaders::default(),
        rate_limit: None,
    }
}

#[derive(Clone, Default)]
struct Wire(Rc<RefCell<Vec<(AttemptId, ReadRequest)>>>);

impl Transport for Wire {
    fn send(
        &mut self,
        attempt: AttemptId,
        _: ReadScope,
        request: &ReadRequest,
        validator: Option<&Validator>,
    ) {
        assert!(validator.is_none());
        self.0.borrow_mut().push((attempt, request.clone()));
    }

    fn cancel(&mut self, _: AttemptId) {}
}

struct Offline;

impl Clock for Offline {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

impl DetailFields for Offline {
    fn url(&self, _: &str) -> Option<String> {
        None
    }
    fn url_parts(&self, _: &str) -> Option<DetailUrlParts> {
        None
    }
    fn date(&self, _: &str) -> Option<SystemTime> {
        None
    }
}

struct SummaryFields;

impl DetailFields for SummaryFields {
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

struct Fixture {
    catalog: DashboardCatalog,
    reference: DashboardReference,
    viewer: ViewerReads,
    endpoints: ViewerEndpoints,
    writes: FileViewedWrites,
    reads: ReadCoordinator<Offline, Wire>,
    wire: Wire,
    posts: Vec<FileViewedPost>,
}

impl Fixture {
    fn new() -> Self {
        let wire = Wire::default();
        let mut reads = ReadCoordinator::new(Offline, wire.clone(), ReadPolicy::SHARING_ONLY);
        reads.install_credentials(CREDENTIALS).unwrap();
        let mut catalog = DashboardCatalog::new(1);
        catalog.install(GENERATION).unwrap();
        let reference = republish(&mut catalog, HEAD);
        let viewer = loaded_viewer(&catalog, &reference, &reads);
        Self {
            catalog,
            reference,
            viewer,
            reads,
            wire,
            endpoints: ViewerEndpoints {
                rest_origin: Origin::new("https", "rest.example.test", None),
                rest_base_path: String::new(),
                graphql_origin: Origin::new("https", "graphql.example.test", Some(444)),
                graphql_target: "/api/graphql?fixture=1".into(),
            },
            writes: FileViewedWrites::new(GENERATION),
            posts: Vec::new(),
        }
    }

    fn begin(&mut self, command: FileViewedCommand) -> FileViewedAdmission {
        self.writes.begin(
            command,
            context(&mut self.viewer, &self.catalog, VIEWER),
            &self.endpoints,
            &mut self.reads,
        )
    }

    fn submit(
        &mut self,
        preflight: FileViewedPreflight,
        completion: Completion,
        viewer_id: u128,
    ) -> Result<FileViewedSubmission, FileViewedPreflightError> {
        preflight.submit(
            completion,
            context(&mut self.viewer, &self.catalog, viewer_id),
            &mut self.reads,
            |request| self.posts.push(request),
        )
    }

    fn finish(
        &mut self,
        submission: FileViewedSubmission,
        response: Result<Response, TransportFailure>,
        viewer_id: u128,
    ) -> FileViewedOutcome {
        submission.finish(
            response,
            context(&mut self.viewer, &self.catalog, viewer_id),
            &mut self.reads,
        )
    }

    fn write(&mut self, id: u128, response: Response) -> FileViewedOutcome {
        let preflight = self.begin(command(id, true)).preflight.unwrap();
        let held = self.last_reply(200, CURRENT);
        let submitted = self.submit(preflight, held, VIEWER).unwrap();
        self.finish(submitted, Ok(response), VIEWER)
    }

    fn replace_lease(&mut self) {
        self.reads
            .install_credentials(CredentialScope {
                lease: LeaseId(41),
                ..CREDENTIALS
            })
            .unwrap();
        self.viewer = loaded_viewer(&self.catalog, &self.reference, &self.reads);
    }

    fn readback(&mut self) -> gh_rust_github_core::viewer::ViewerFreshRead {
        let cursor = self
            .viewer
            .catalog()
            .and_then(|catalog| catalog.file(PATH))
            .and_then(|(_, after)| after.map(str::to_owned));
        self.viewer.subscribe_file_viewed(
            PATH,
            cursor.as_deref(),
            &revision(),
            dashboard(&self.catalog),
            &self.endpoints,
            &mut self.reads,
        )
    }

    fn complete_readback(&mut self, completion: Completion) -> ViewerConversationResult {
        self.viewer
            .complete_conversation(
                completion,
                dashboard(&self.catalog),
                &mut self.reads,
                &Offline,
            )
            .unwrap()
    }

    fn last_request_body(&self) -> String {
        let wire = self.wire.0.borrow();
        String::from_utf8(wire.last().unwrap().1.body.clone().unwrap()).unwrap()
    }

    fn last_reply(&mut self, status: u16, body: &str) -> Completion {
        let last = self.wire.0.borrow().len() - 1;
        self.reply_at(last, status, body)
    }

    fn reply_at(&mut self, index: usize, status: u16, body: &str) -> Completion {
        let attempt = self.wire.0.borrow()[index].0;
        let mut replies = self.reads.complete(attempt, Ok(response(status, body)));
        assert_eq!(replies.len(), 1);
        replies.pop().unwrap()
    }
}

fn dashboard(catalog: &DashboardCatalog) -> DashboardScope<'_> {
    DashboardScope {
        catalog,
        generation: GENERATION,
    }
}

fn context<'a>(
    viewer: &'a mut ViewerReads,
    catalog: &'a DashboardCatalog,
    viewer_id: u128,
) -> FileViewedScope<'a> {
    FileViewedScope {
        viewer_id,
        viewer,
        dashboard: dashboard(catalog),
    }
}

fn republish(catalog: &mut DashboardCatalog, head: &str) -> DashboardReference {
    let mut listing = catalog
        .begin(
            GENERATION,
            ListingCategory::Authored,
            Origin::new("https", "graphql.example.test", Some(444)),
            "/graphql",
            50,
        )
        .unwrap();
    listing
        .accept_page(SearchPage {
            issue_count: 1,
            has_next_page: false,
            end_cursor: None,
            nodes: &[SearchNode::PullRequest(PullRequestNode {
                repository: Some("fixture/project"),
                number: Some(1),
                title: Some("Viewer fixture"),
                url: Some("https://fixture.invalid/pull/1"),
                author: Some("reviewer"),
                is_draft: Some(false),
                updated_at: Some("2026-10-10T00:00:00Z"),
                head: Some(head),
                ..PullRequestNode::default()
            })],
            access: &[],
        })
        .unwrap();
    catalog.publish(listing).unwrap().rows[0]
        .reference
        .clone()
        .unwrap()
}

fn loaded_viewer(
    catalog: &DashboardCatalog,
    reference: &DashboardReference,
    reads: &ReadCoordinator<Offline, Wire>,
) -> ViewerReads {
    let mut viewer = ViewerReads::from_dashboard(catalog, GENERATION, reference, reads).unwrap();
    viewer.set_files_visible(true);
    for (path, next) in [("Sources/first.swift", Some(CURSOR)), (PATH, None)] {
        let page = viewer.request_files().unwrap().unwrap();
        viewer
            .accept_files(
                &page,
                FileCatalogPage {
                    revision: revision(),
                    changed_files: 2,
                    files: vec![ChangedFile {
                        path: path.into(),
                        additions: 1,
                        deletions: 0,
                        change_type: "MODIFIED".into(),
                        viewer_viewed_state: "UNVIEWED".into(),
                    }],
                    has_next_page: next.is_some(),
                    end_cursor: next.map(str::to_owned),
                },
            )
            .unwrap();
    }
    viewer
}
