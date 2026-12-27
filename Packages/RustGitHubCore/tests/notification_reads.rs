use gh_rust_github_core::dashboard::Review;
use gh_rust_github_core::json;
use gh_rust_github_core::notifications::reader::{
    Coverage, Endpoints, Poll, RepositoryRequest, RepositoryResult, ResponseFields, Signal,
};
use gh_rust_github_core::notifications::{
    Baseline, Generation, Subscription as Settings, Subscriptions, Trigger,
};
use gh_rust_github_core::reads::{
    AttemptId, CacheHeaders, Clock, Completion, CredentialScope, LARGE_RESPONSE_BYTES, LeaseId,
    LimitKind, Origin, Partition, RateLimit, ReadCoordinator, ReadError, ReadKind, ReadPolicy,
    ReadRequest, ReadScope, Response, SessionIdentity, Transport, Validator,
};
use gh_rust_github_core::settings_catalog::Repository;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

#[path = "notification_reads/actions.rs"]
mod actions;
#[path = "notification_reads/replay.rs"]
mod replay;

const REPO: &str = "Example/Project";
const PEER: CredentialScope = CredentialScope {
    session: SessionIdentity(1),
    lease: LeaseId(1),
};
const BASE: [Trigger; 4] = [
    Trigger::PullRequestCreated,
    Trigger::Approval,
    Trigger::ChangesRequested,
    Trigger::NewUnresolvedReviewComment,
];
const SWIFT_REQUESTS: &str = include_str!("fixtures/notification_reads/swift_requests.jsonl");

struct Fields;

impl ResponseFields for Fields {
    fn url(&self, raw: &str) -> Option<String> {
        raw.starts_with("https://").then(|| raw.to_owned())
    }

    fn is_date(&self, raw: &str) -> bool {
        raw == "2026-12-01T10:00:00Z"
    }

    fn canonical_name(&self, raw: &str) -> String {
        raw.replace("e\u{301}", "é")
    }
}

struct FixtureClock(Rc<Cell<Duration>>);

impl Clock for FixtureClock {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

#[derive(Default)]
struct Wire {
    sent: Vec<(AttemptId, ReadRequest)>,
    cancelled: Vec<AttemptId>,
}

struct MockTransport(Rc<RefCell<Wire>>);

impl Transport for MockTransport {
    fn send(
        &mut self,
        attempt: AttemptId,
        _: ReadScope,
        request: &ReadRequest,
        validator: Option<&Validator>,
    ) {
        assert!(validator.is_none());
        self.0.borrow_mut().sent.push((attempt, request.clone()));
    }

    fn cancel(&mut self, attempt: AttemptId) {
        self.0.borrow_mut().cancelled.push(attempt);
    }
}

struct Fixture {
    reads: ReadCoordinator<FixtureClock, MockTransport>,
    wire: Rc<RefCell<Wire>>,
    time: Rc<Cell<Duration>>,
}

impl Fixture {
    fn new() -> Self {
        let wire = Rc::new(RefCell::new(Wire::default()));
        let time = Rc::new(Cell::new(Duration::ZERO));
        let mut reads = ReadCoordinator::new(
            FixtureClock(time.clone()),
            MockTransport(wire.clone()),
            ReadPolicy::STANDARD,
        );
        reads.install_credentials(PEER).unwrap();
        Self { reads, wire, time }
    }

    fn poll(&mut self, requests: impl IntoIterator<Item = RepositoryRequest>) -> Poll {
        let scope = self.reads.scope(Partition::Authenticated);
        Poll::start(endpoints(), scope, requests, &mut self.reads).unwrap()
    }

    fn complete(&mut self, index: usize, status: u16, body: &str) -> Vec<Completion> {
        let attempt = self.wire.borrow().sent[index].0;
        self.reads.complete(
            attempt,
            Ok(Response {
                status,
                body: body.as_bytes().to_vec(),
                cache: CacheHeaders::default(),
                rate_limit: None,
            }),
        )
    }

    fn reply(&mut self, poll: &mut Poll, index: usize, body: &str) {
        self.reply_status(poll, index, 200, body);
    }

    fn reply_status(&mut self, poll: &mut Poll, index: usize, status: u16, body: &str) {
        let completions = self.complete(index, status, body);
        assert_eq!(completions.len(), 1);
        poll.complete(&mut self.reads, &completions[0], &Fields)
            .unwrap();
    }

    fn results(&mut self, poll: &mut Poll) -> Vec<RepositoryResult> {
        let results = poll.take_results(&mut self.reads).unwrap().unwrap();
        assert!(poll.take_results(&mut self.reads).unwrap().is_none());
        results
    }

    fn sends(&self) -> usize {
        self.wire.borrow().sent.len()
    }

    fn assert_swift_request(&self, index: usize, operation: &str, reference: usize) {
        let wire = self.wire.borrow();
        let request = &wire.sent[index].1;
        assert_eq!(request.kind, ReadKind::GraphQl);
        assert_eq!(request.target, "/ghe/graphql?fixture=1");
        assert_eq!(request.operation, operation);
        assert_eq!(
            request.headers(),
            &BTreeMap::from([
                ("accept".into(), "application/json".into()),
                ("content-type".into(), "application/json".into()),
            ])
        );
        assert_eq!(
            std::str::from_utf8(request.body.as_deref().unwrap()).unwrap(),
            SWIFT_REQUESTS.lines().nth(reference).unwrap()
        );
    }

    fn repository_sent(&self, index: usize) -> String {
        let wire = self.wire.borrow();
        let data = json::parse(wire.sent[index].1.body.as_deref().unwrap(), 4096).unwrap();
        data.get("variables")
            .unwrap()
            .get("name")
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }
}

fn endpoints() -> Endpoints {
    Endpoints {
        graphql_origin: Origin::new("https", "api.example.test", None),
        graphql_target: "/ghe/graphql?fixture=1".into(),
        rest_origin: Origin::new("https", "rest.example.test", None),
        rest_base_path: "/ghe/api/v3/".into(),
        maximum_response_bytes: 4096,
        maximum_pages_per_connection: 16,
        maximum_runs_per_repository: 64,
    }
}

fn selected(repository: &str, triggers: impl IntoIterator<Item = Trigger>) -> RepositoryRequest {
    RepositoryRequest::new(
        Repository::parse(repository).unwrap(),
        triggers.into_iter().collect(),
    )
}

fn page(nodes: &str, total: usize, cursor: Option<&str>) -> String {
    let cursor = cursor.unwrap_or("null");
    format!(
        r#"{{"totalCount":{total},"pageInfo":{{"hasNextPage":{},"endCursor":{cursor}}},"nodes":[{nodes}]}}"#,
        cursor != "null"
    )
}

fn listing(rows: &str, total: usize, cursor: Option<&str>, error: &str) -> String {
    let page = page(rows, total, cursor);
    format!(r#"{{"data":{{"repository":{{"isArchived":false,"pullRequests":{page}}}}}{error}}}"#)
}

fn row(number: i64, fields: &str) -> String {
    format!(
        r#"{{"number":{number},"title":"Test PR","url":"https://example.test/Example/Project/pull/{number}","author":{{"login":"owner"}}{fields}}}"#
    )
}

fn thread(id: &str, inactive: &str, comments: &str) -> String {
    format!(
        r#"{{"id":"{id}","path":"File.swift","isResolved":{},"isOutdated":{},"comments":{comments}}}"#,
        inactive == "resolved",
        inactive == "outdated"
    )
}

fn comment(id: u32, author: &str, body: &str) -> String {
    format!(
        r#"{{"url":"https://example.test/comment/{id}","bodyText":"{body}","createdAt":"2026-12-01T10:00:00Z","author":{author}}}"#
    )
}

fn nested_error(signal: &str) -> String {
    format!(
        r#", "errors":[{{"message":"incomplete","type":"FORBIDDEN","path":["repository","pullRequests","nodes",0,"{signal}"]}}]"#
    )
}

#[test]
fn creation_only_pages_the_repository_roster_with_exact_swift_requests() {
    let mut fixture = Fixture::new();
    let mut poll = fixture.poll([selected(REPO, [Trigger::PullRequestCreated])]);
    fixture.assert_swift_request(0, "notificationPullRequests", 0);
    fixture.reply(
        &mut poll,
        0,
        &listing(&row(1, ""), 2, Some(r#""next/\"page""#), ""),
    );
    fixture.assert_swift_request(1, "notificationPullRequests", 1);
    fixture.reply(&mut poll, 1, &listing(&row(2, ""), 2, None, ""));
    let results = fixture.results(&mut poll);
    assert_eq!(fixture.sends(), 2);
    assert_eq!(results[0].snapshot.repository, REPO);
    assert_eq!(
        results[0].coverage,
        BTreeMap::from([(Signal::PullRequests, Coverage::Complete)])
    );
    assert_eq!(
        results[0]
            .snapshot
            .pull_requests
            .iter()
            .map(|pr| pr.number)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(
        results[0].snapshot.complete_triggers,
        BTreeSet::from([Trigger::PullRequestCreated])
    );
}

#[test]
fn pins_four_repositories_and_publishes_in_input_order_after_out_of_order_replies() {
    let mut fixture = Fixture::new();
    let selected_repos = [
        "Example/A",
        "Example/B",
        "Example/C",
        "Example/D",
        "Example/E",
        "Example/F",
    ];
    let mut poll = fixture.poll(selected_repos.map(|repo| selected(repo, [Trigger::Approval])));
    assert_eq!(fixture.sends(), 4);
    assert!(poll.take_results(&mut fixture.reads).unwrap().is_none());
    let empty = listing("", 0, None, "");
    fixture.reply(&mut poll, 2, &empty);
    assert_eq!(fixture.sends(), 5);
    assert_eq!(fixture.repository_sent(4), "E");
    fixture.reply(&mut poll, 4, &empty);
    assert_eq!(fixture.sends(), 6);
    assert_eq!(fixture.repository_sent(5), "F");
    for index in [5, 1, 3, 0] {
        fixture.reply(&mut poll, index, &empty);
    }
    let results = fixture.results(&mut poll);
    assert_eq!(
        results
            .iter()
            .map(|result| result.snapshot.repository.as_str())
            .collect::<Vec<_>>(),
        selected_repos
    );
    assert!(
        results
            .iter()
            .all(|result| result.snapshot.complete_triggers == BTreeSet::from([Trigger::Approval]))
    );
}

#[test]
fn preserves_denied_partial_confirmed_empty_and_unrequested_signals() {
    let mut fixture = Fixture::new();
    let triggers = [
        Trigger::PullRequestCreated,
        Trigger::Approval,
        Trigger::ChangesRequested,
    ];
    let mut poll = fixture.poll(
        ["Example/Denied", "Example/Missing", "Example/Empty", REPO]
            .map(|repo| selected(repo, triggers)),
    );
    fixture.assert_swift_request(3, "notificationPullRequests", 2);
    fixture.reply(&mut poll, 0, r#"{"data":{"repository":null},"errors":[{"type":"FORBIDDEN","path":["repository"],"message":"denied"}]}"#);
    fixture.reply_status(&mut poll, 1, 404, "{}");
    fixture.reply(&mut poll, 2, &listing("", 0, None, ""));
    fixture.reply(
        &mut poll,
        3,
        &listing(&row(1, ""), 1, None, &nested_error("reviewDecision")),
    );
    let results = fixture.results(&mut poll);
    assert_eq!(
        results
            .iter()
            .map(|result| result.coverage[&Signal::PullRequests])
            .collect::<Vec<_>>(),
        [
            Coverage::Denied,
            Coverage::Denied,
            Coverage::Complete,
            Coverage::Complete,
        ]
    );
    assert_eq!(results[3].coverage[&Signal::Reviews], Coverage::Partial);
    assert_eq!(
        results[3].snapshot.complete_triggers,
        BTreeSet::from([Trigger::PullRequestCreated])
    );
    assert_eq!(results[3].snapshot.pull_requests.len(), 1);
    assert!(results[2].snapshot.pull_requests.is_empty());
    assert_eq!(
        results[2].snapshot.complete_triggers,
        triggers.into_iter().collect()
    );
    assert!(
        results
            .iter()
            .all(|result| !result.coverage.contains_key(&Signal::UnresolvedComments))
    );
    assert_eq!(fixture.sends(), 4);
}

#[test]
fn compact_fallback_discards_the_failed_roster_and_recovers_review_coverage() {
    let mut fixture = Fixture::new();
    let mut poll = fixture.poll([selected(REPO, BASE)]);
    fixture.assert_swift_request(0, "notificationPullRequests", 3);
    fixture.reply(
        &mut poll,
        0,
        &listing("null", 1, None, &nested_error("reviewThreads")),
    );
    fixture.assert_swift_request(1, "notificationPullRequests", 2);
    fixture.reply(
        &mut poll,
        1,
        &listing(&row(1, r#", "reviewDecision":"APPROVED""#), 1, None, ""),
    );
    let results = fixture.results(&mut poll);
    assert_eq!(fixture.sends(), 2);
    assert_eq!(
        results[0].snapshot.pull_requests[0].review,
        Review::Approved
    );
    assert_eq!(
        results[0].coverage[&Signal::UnresolvedComments],
        Coverage::Partial
    );
    assert_eq!(
        results[0].snapshot.complete_triggers,
        BTreeSet::from([
            Trigger::PullRequestCreated,
            Trigger::Approval,
            Trigger::ChangesRequested
        ])
    );
}

#[test]
fn threads_and_replies_page_independently_and_map_only_active_attributed_comments() {
    let mut fixture = Fixture::new();
    let mut poll = fixture.poll([selected(REPO, BASE)]);
    let author = r#"{"login":"reviewer"}"#;
    let first = thread(
        "thread/1",
        "",
        &page(&comment(1, author, "First"), 2, Some(r#""reply-next""#)),
    );
    let resolved = thread("thread-2", "resolved", "null");
    let outdated = thread("thread-3", "outdated", "null");
    let initial_threads = page(
        &[first, resolved, outdated].join(","),
        4,
        Some(r#""thread-next""#),
    );
    fixture.reply(
        &mut poll,
        0,
        &listing(
            &row(
                1,
                &format!(r#", "reviewDecision":null,"reviewThreads":{initial_threads}"#),
            ),
            1,
            None,
            "",
        ),
    );
    fixture.assert_swift_request(1, "notificationReviewThreads", 5);
    let entries = [
        comment(3, author, "Later thread"),
        comment(4, "null", "No author"),
        comment(5, author, "   "),
    ]
    .join(",");
    let later_thread = thread("thread-4", "", &page(&entries, 3, None));
    let thread_page = page(&later_thread, 4, None);
    fixture.reply(
        &mut poll,
        1,
        &format!(
            r#"{{"data":{{"repository":{{"pullRequest":{{"reviewThreads":{thread_page}}}}}}}}}"#
        ),
    );
    fixture.assert_swift_request(2, "notificationReviewComments", 6);
    let reply_thread = thread("thread/1", "", &page(&comment(2, author, "Reply"), 2, None));
    fixture.reply(
        &mut poll,
        2,
        &format!(r#"{{"data":{{"node":{reply_thread}}}}}"#),
    );
    let results = fixture.results(&mut poll);
    assert_eq!(fixture.sends(), 3);
    assert_eq!(
        results[0].coverage[&Signal::UnresolvedComments],
        Coverage::Complete
    );
    let comments = &results[0].snapshot.pull_requests[0].comments;
    assert_eq!(
        comments
            .iter()
            .map(|comment| comment.body.as_str())
            .collect::<Vec<_>>(),
        ["First", "Reply", "Later thread"]
    );
    assert!(
        comments
            .iter()
            .all(|comment| comment.file == "File.swift" && comment.author_login == "reviewer")
    );
}

#[test]
fn mismatched_reply_and_missing_review_do_not_advance_their_baselines() {
    let mut fixture = Fixture::new();
    let mut poll = fixture.poll([selected(REPO, BASE)]);
    let author = r#"{"login":"reviewer"}"#;
    let first = thread(
        "thread/1",
        "",
        &page(&comment(1, author, "Initial"), 2, Some(r#""reply-next""#)),
    );
    let threads = page(&first, 1, None);
    fixture.reply(
        &mut poll,
        0,
        &listing(
            &row(1, &format!(r#", "reviewThreads":{threads}"#)),
            1,
            None,
            "",
        ),
    );
    let mismatch = thread(
        "thread/1",
        "resolved",
        &page(&comment(2, author, "Late"), 2, None),
    );
    fixture.reply(
        &mut poll,
        1,
        &format!(r#"{{"data":{{"node":{mismatch}}}}}"#),
    );
    let results = fixture.results(&mut poll);
    assert_eq!(results[0].coverage[&Signal::Reviews], Coverage::Partial);
    assert_eq!(
        results[0].coverage[&Signal::UnresolvedComments],
        Coverage::Partial
    );
    assert_eq!(
        results[0].snapshot.complete_triggers,
        BTreeSet::from([Trigger::PullRequestCreated])
    );
    assert_eq!(fixture.sends(), 2);
}

#[test]
fn action_discovery_shares_the_listing_without_claiming_action_completion() {
    let mut fixture = Fixture::new();
    let mut poll = fixture.poll([selected(
        REPO,
        BASE.into_iter()
            .chain([Trigger::WorkflowRunCompleted, Trigger::WorkflowJobCompleted]),
    )]);
    fixture.assert_swift_request(0, "notificationPullRequests", 4);
    fixture.reply(&mut poll, 0, &listing(&row(1, r#", "reviewDecision":"APPROVED","reviewThreads":{"totalCount":0,"pageInfo":{"hasNextPage":false},"nodes":[]},"headRefOid":"head","commits":{"nodes":[]}"#), 1, None, ""));
    let results = fixture.results(&mut poll);
    assert_eq!(
        results[0].snapshot.complete_triggers,
        BASE.into_iter().collect()
    );
    assert_eq!(
        results[0].coverage[&Signal::WorkflowRuns],
        Coverage::Partial
    );
    assert_eq!(
        results[0].coverage[&Signal::WorkflowJobs],
        Coverage::Partial
    );
    assert!(results[0].snapshot.pull_requests[0].workflows.is_empty());

    let mut actions = fixture.poll([selected(REPO, [Trigger::WorkflowRunCompleted])]);
    fixture.assert_swift_request(1, "notificationPullRequests", 7);
    fixture.reply(
        &mut actions,
        1,
        &listing(&row(1, ""), 1, None, &nested_error("commits")),
    );
    let result = fixture.results(&mut actions);
    assert!(result[0].snapshot.complete_triggers.is_empty());
    assert!(!result[0].coverage.contains_key(&Signal::WorkflowJobs));
    assert_eq!(fixture.sends(), 2);
}

#[test]
fn coverage_advances_the_existing_baseline_only_for_comparable_signals() {
    let mut fixture = Fixture::new();
    let mut baseline = Baseline::default();
    let generation = Generation {
        account: PEER.session,
        epoch: 1,
    };
    let settings = Subscriptions::new([Settings {
        repository: REPO.into(),
        triggers: BASE.into_iter().collect(),
        ..Settings::default()
    }]);
    assert!(baseline.configure(generation, settings, &BTreeSet::new()));
    let empty = page("", 0, None);
    let author = r#"{"login":"reviewer"}"#;
    let new_thread = thread("thread/1", "", &page(&comment(1, author, "New"), 1, None));
    let recovered_threads = page(&new_thread, 1, None);
    let approved = r#", "reviewDecision":"APPROVED""#;
    let polls = [
        (
            row(
                1,
                &format!(r#", "reviewDecision":"REVIEW_REQUIRED","reviewThreads":{empty}"#),
            ),
            "".into(),
            vec![],
        ),
        (
            row(1, approved),
            nested_error("reviewThreads"),
            vec!["example/project#1:approval"],
        ),
        (
            row(
                1,
                &format!(r#"{approved},"reviewThreads":{recovered_threads}"#),
            ),
            "".into(),
            vec!["example/project#1:comment:https://example.test/comment/1"],
        ),
    ];
    for (index, (row, error, expected)) in polls.into_iter().enumerate() {
        let mut poll = fixture.poll([selected(REPO, BASE)]);
        fixture.reply(&mut poll, index, &listing(&row, 1, None, &error));
        let snapshots: Vec<_> = fixture
            .results(&mut poll)
            .into_iter()
            .map(|result| result.snapshot)
            .collect();
        let events = baseline.evaluate(generation, &snapshots).unwrap();
        assert_eq!(
            events.iter().map(|event| event.id()).collect::<Vec<_>>(),
            expected
        );
    }
    assert_eq!(fixture.sends(), 3);
}

#[test]
fn invalid_paging_never_yields_a_comparable_roster() {
    for (first, second) in [
        (
            listing(&row(1, ""), 2, Some(r#""next""#), ""),
            listing(&row(1, ""), 2, None, ""),
        ),
        (
            listing(&row(1, ""), 3, Some(r#""next""#), ""),
            listing(&row(2, ""), 3, Some(r#""next""#), ""),
        ),
        (
            listing(&row(1, ""), 3, Some(r#""next""#), ""),
            listing(&row(2, ""), 2, None, ""),
        ),
        (
            listing(&row(1, ""), 3, Some(r#""next""#), ""),
            listing(&row(2, ""), 3, None, ""),
        ),
    ] {
        let mut fixture = Fixture::new();
        let mut poll = fixture.poll([selected(REPO, [Trigger::PullRequestCreated])]);
        fixture.reply(&mut poll, 0, &first);
        fixture.reply(&mut poll, 1, &second);
        let results = fixture.results(&mut poll);
        assert_eq!(
            results[0].coverage[&Signal::PullRequests],
            Coverage::Partial
        );
        assert!(results[0].snapshot.pull_requests.is_empty());
        assert!(results[0].snapshot.complete_triggers.is_empty());
        assert_eq!(fixture.sends(), 2);
    }
}

#[test]
fn archived_and_confirmed_empty_fallback_are_complete_but_a_page_cap_is_partial() {
    let mut fixture = Fixture::new();
    let mut archived = fixture.poll([selected(REPO, BASE)]);
    fixture.reply(
        &mut archived,
        0,
        r#"{"data":{"repository":{"isArchived":true,"pullRequests":null}}}"#,
    );
    assert_eq!(
        fixture.results(&mut archived)[0].snapshot.complete_triggers,
        BASE.into_iter().collect()
    );

    let mut fallback = fixture.poll([selected(REPO, BASE)]);
    fixture.reply(
        &mut fallback,
        1,
        &listing("null", 1, None, &nested_error("reviewThreads")),
    );
    fixture.reply(&mut fallback, 2, &listing("", 0, None, ""));
    assert_eq!(
        fixture.results(&mut fallback)[0].snapshot.complete_triggers,
        BASE.into_iter().collect()
    );

    let scope = fixture.reads.scope(Partition::Authenticated);
    let bounds = Endpoints {
        maximum_pages_per_connection: 1,
        ..endpoints()
    };
    let mut capped = Poll::start(
        bounds,
        scope,
        [selected(REPO, [Trigger::Approval])],
        &mut fixture.reads,
    )
    .unwrap();
    fixture.reply(
        &mut capped,
        3,
        &listing(
            &row(1, r#", "reviewDecision":null"#),
            2,
            Some(r#""next""#),
            "",
        ),
    );
    let results = fixture.results(&mut capped);
    assert_eq!(
        results[0].coverage[&Signal::PullRequests],
        Coverage::Partial
    );
    assert_eq!(results[0].coverage[&Signal::Reviews], Coverage::Partial);
    assert!(results[0].snapshot.complete_triggers.is_empty());
    assert_eq!(fixture.sends(), 4);
}

#[test]
fn shared_throttle_blocks_wire_until_eligible_and_empty_selection_uses_no_scope() {
    let mut fixture = Fixture::new();
    let mut no_scope =
        Poll::start(endpoints(), None, [selected(REPO, [])], &mut fixture.reads).unwrap();
    assert!(fixture.results(&mut no_scope).is_empty());
    let selected = || [selected(REPO, [Trigger::PullRequestCreated])];
    let mut limited = fixture.poll(selected());
    let attempt = fixture.wire.borrow().sent[0].0;
    let terminal = fixture.reads.complete(
        attempt,
        Ok(Response {
            status: 429,
            body: Vec::new(),
            cache: CacheHeaders::default(),
            rate_limit: Some(RateLimit {
                kind: LimitKind::Secondary,
                status: 429,
                resource: None,
                retry_at: Duration::from_secs(60),
            }),
        }),
    );
    limited
        .complete(&mut fixture.reads, &terminal[0], &Fields)
        .unwrap();
    assert_eq!(
        fixture.results(&mut limited)[0].coverage[&Signal::PullRequests],
        Coverage::Partial
    );
    let mut deferred = fixture.poll(selected());
    assert_eq!(
        fixture.results(&mut deferred)[0].coverage[&Signal::PullRequests],
        Coverage::Partial
    );
    assert_eq!(fixture.sends(), 1);
    fixture.time.set(Duration::from_secs(60));
    let mut eligible = fixture.poll(selected());
    fixture.reply(&mut eligible, 1, &listing("", 0, None, ""));
    assert_eq!(
        fixture.results(&mut eligible)[0].coverage[&Signal::PullRequests],
        Coverage::Complete
    );
    assert_eq!(fixture.sends(), 2);
}

#[test]
fn cancelling_a_coalesced_subscriber_and_replacing_a_lease_fence_continuations() {
    let mut fixture = Fixture::new();
    let request = || [selected(REPO, [Trigger::PullRequestCreated])];
    let mut cancelled = fixture.poll(request());
    let mut retained = fixture.poll(request());
    assert_eq!(fixture.sends(), 1);
    cancelled.cancel(&mut fixture.reads);
    assert!(fixture.wire.borrow().cancelled.is_empty());
    assert!(
        cancelled
            .take_results(&mut fixture.reads)
            .unwrap()
            .is_none()
    );
    let completions = fixture.complete(0, 200, &listing(&row(1, ""), 2, Some(r#""next""#), ""));
    assert_eq!(completions.len(), 1);
    fixture
        .reads
        .install_credentials(CredentialScope {
            lease: LeaseId(2),
            ..PEER
        })
        .unwrap();
    assert_eq!(
        retained.complete(&mut fixture.reads, &completions[0], &Fields),
        Err(ReadError::Cancelled)
    );
    assert!(retained.take_results(&mut fixture.reads).unwrap().is_none());
    assert_eq!(fixture.sends(), 1);
}
