#[path = "dashboard_details/actions.rs"]
mod actions;
#[path = "dashboard_details/attempts.rs"]
mod attempts;

use gh_rust_github_core::dashboard::{
    CatalogError, DashboardCatalog, DashboardGeneration, DashboardRow, ListingCategory,
};
use gh_rust_github_core::dashboard_details::{
    CheckDetails, DashboardDetails, DashboardScope, DetailEndpoints, DetailError, DetailFields,
    DetailId, DetailRead, DetailResult, DetailTerminal, DetailUrlParts, ExternalCheck,
};
use gh_rust_github_core::json::{self, Value};
use gh_rust_github_core::reads::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

const RESPONSES: &[u8] = include_bytes!(
    "../../GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/responses.json"
);
const SCENARIOS: &[u8] = include_bytes!(
    "../../GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/scenarios.json"
);
const RESULTS: &[u8] =
    include_bytes!("../../GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/results.json");
const TRAFFIC: &[u8] =
    include_bytes!("../../GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/traffic.json");
const CONFIRM_BODY: &[u8] = include_bytes!("fixtures/dashboard_details/confirm-head.json");
const COMMENTS_BODY: &[u8] = include_bytes!("fixtures/dashboard_details/comments.json");
const MAX_BYTES: usize = 1024 * 1024;
const REVIEW: &str = "global-review-and-lazy-revisions";
const OBSERVED: &str = "observed-dedup-and-partial-denial";

const GENERATION: DashboardGeneration = DashboardGeneration {
    account: SessionIdentity(10),
    configuration: 20,
    epoch: 1,
};
const CREDENTIALS: CredentialScope = CredentialScope {
    session: GENERATION.account,
    lease: LeaseId(30),
};
const REVIEW_READ: DetailRead = DetailRead::ReviewComments {
    thread_limit: 8,
    comment_limit: 4,
};

#[derive(Default)]
struct FixtureClock;
impl Clock for FixtureClock {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

struct Fields;
impl DetailFields for Fields {
    fn url(&self, value: &str) -> Option<String> {
        value.starts_with("https://").then(|| value.to_owned())
    }

    fn url_parts(&self, value: &str) -> Option<DetailUrlParts> {
        let (scheme, address) = value.split_once("://")?;
        let (authority, path) = address.split_once('/')?;
        let (host, has_user_info) = authority
            .rsplit_once('@')
            .map_or((authority, false), |(_, host)| (host, true));
        let (host, port) = match host.split_once(':') {
            Some((host, port)) => (host, Some(port.parse().ok()?)),
            None => (host, None),
        };
        let path = format!("/{}", path.split(['?', '#']).next()?);
        Some(DetailUrlParts {
            scheme: Some(scheme.into()),
            host: Some(host.into()),
            port,
            has_user_info,
            path: path.clone(),
            encoded_path: path,
        })
    }

    fn date(&self, value: &str) -> Option<SystemTime> {
        (value == "2026-10-10T00:00:00Z")
            .then(|| SystemTime::UNIX_EPOCH + Duration::from_secs(1791590400))
    }
}

struct Send {
    attempt: AttemptId,
    scope: ReadScope,
    request: ReadRequest,
    validator: Option<Validator>,
}

#[derive(Default)]
struct Traffic {
    sends: Vec<Send>,
    cancels: Vec<AttemptId>,
}

#[derive(Clone, Default)]
struct FixtureTransport(Rc<RefCell<Traffic>>);
impl Transport for FixtureTransport {
    fn send(
        &mut self,
        attempt: AttemptId,
        scope: ReadScope,
        request: &ReadRequest,
        validator: Option<&Validator>,
    ) {
        self.0.borrow_mut().sends.push(Send {
            attempt,
            scope,
            request: request.clone(),
            validator: validator.cloned(),
        });
    }

    fn cancel(&mut self, attempt: AttemptId) {
        self.0.borrow_mut().cancels.push(attempt);
    }
}

struct Corpus {
    scenarios: Value,
    responses: Value,
    results: Value,
    traffic: Value,
}

impl Corpus {
    fn new() -> Self {
        Self {
            scenarios: json::parse(SCENARIOS, MAX_BYTES).unwrap(),
            responses: json::parse(RESPONSES, MAX_BYTES).unwrap(),
            results: json::parse(RESULTS, MAX_BYTES).unwrap(),
            traffic: json::parse(TRAFFIC, MAX_BYTES).unwrap(),
        }
    }

    fn step(&self, scenario: &str, step: &str) -> &Value {
        find(
            field(find(field(&self.scenarios, "scenarios"), scenario), "steps"),
            step,
        )
    }

    fn replies(&self, scenario: &str, step: &str) -> Vec<(u16, Vec<u8>)> {
        array(self.step(scenario, step), "replies")
            .iter()
            .map(|reply| {
                let body = field(&self.responses, string(reply, "body"));
                let mut wire = String::new();
                compact_json(body, &mut wire);
                (
                    integer(reply, "status").try_into().unwrap(),
                    wire.into_bytes(),
                )
            })
            .collect()
    }
}

struct Fixture {
    driver: DashboardDetails,
    reads: ReadCoordinator<FixtureClock, FixtureTransport>,
    catalog: DashboardCatalog,
    generation: DashboardGeneration,
    traffic: FixtureTransport,
    origin: Origin,
}

impl Fixture {
    fn new() -> Self {
        Self::with_maximum_job_pages(10)
    }

    fn with_maximum_job_pages(maximum_job_pages: usize) -> Self {
        let origin = Origin::new("https", "api.example.test", None);
        let traffic = FixtureTransport::default();
        let endpoints = DetailEndpoints {
            rest_origin: origin.clone(),
            rest_base_path: String::new(),
            graphql_origin: origin.clone(),
            graphql_target: "/graphql".into(),
            maximum_response_bytes: MAX_BYTES,
            maximum_job_pages,
        };
        let mut reads = ReadCoordinator::new(FixtureClock, traffic.clone(), ReadPolicy::STANDARD);
        reads.install_credentials(CREDENTIALS).unwrap();
        let mut catalog = DashboardCatalog::new(1);
        catalog.install(GENERATION).unwrap();
        Self {
            driver: DashboardDetails::new(endpoints),
            reads,
            catalog,
            generation: GENERATION,
            traffic,
            origin,
        }
    }

    fn list(&mut self, corpus: &Corpus, scenario: &str) -> DashboardRow {
        let (category, page_size, number) = match scenario {
            REVIEW => (ListingCategory::ReviewRequested, 8, 2),
            OBSERVED => (
                ListingCategory::Observed(&["fixture/project", "fixture/another"]),
                3,
                10,
            ),
            _ => panic!("unexpected listing scenario"),
        };
        let mut listing = self
            .catalog
            .begin(
                self.generation,
                category,
                self.origin.clone(),
                "/graphql",
                page_size,
            )
            .unwrap();
        for (status, body) in corpus.replies(scenario, "list") {
            assert_eq!(status, 200);
            assert!(listing.request().is_some());
            self.catalog
                .accept_graphql_page(&mut listing, &body, MAX_BYTES)
                .unwrap();
        }
        self.catalog
            .publish(listing)
            .unwrap()
            .rows
            .iter()
            .find(|row| row.address.number == number)
            .unwrap()
            .clone()
    }

    fn start(&mut self, row: &DashboardRow, read: DetailRead) -> Result<DetailId, DetailError> {
        self.driver.start(
            &mut self.reads,
            DashboardScope {
                catalog: &self.catalog,
                generation: self.generation,
            },
            row.reference.as_ref(),
            read,
        )
    }

    fn handle(&mut self, completions: &[Completion]) -> Vec<DetailTerminal> {
        completions
            .iter()
            .filter_map(|completion| {
                self.driver.complete(
                    &mut self.reads,
                    DashboardScope {
                        catalog: &self.catalog,
                        generation: self.generation,
                    },
                    completion,
                    &Fields,
                )
            })
            .collect()
    }

    fn reply(&mut self, index: usize, status: u16, body: &[u8]) -> Vec<DetailTerminal> {
        self.reply_with_cache(index, status, body, CacheHeaders::default())
    }

    fn reply_with_cache(
        &mut self,
        index: usize,
        status: u16,
        body: &[u8],
        cache: CacheHeaders,
    ) -> Vec<DetailTerminal> {
        let attempt = self.traffic.0.borrow().sends[index].attempt;
        let completions = self.reads.complete(
            attempt,
            Ok(Response {
                status,
                body: body.to_vec(),
                cache,
                rate_limit: None,
            }),
        );
        self.handle(&completions)
    }

    fn switch_account(&mut self) -> Vec<Completion> {
        self.generation.account = SessionIdentity(40);
        self.generation.epoch += 1;
        self.catalog.install(self.generation).unwrap();
        self.reads
            .install_credentials(CredentialScope {
                session: self.generation.account,
                lease: LeaseId(50),
            })
            .unwrap()
    }

    fn replay(&mut self, corpus: &Corpus, scenario: &str, step: &str, row: &DashboardRow) {
        let expected = field(field(&corpus.traffic, scenario), step);
        let expected_result = field(&corpus.results, string(expected, "result"));
        let start = self.traffic.0.borrow().sends.len();
        let action = string(corpus.step(scenario, step), "action");
        let read = if action == "checks" {
            DetailRead::Checks {
                verdict: row.checks,
                context_limit: 9,
            }
        } else {
            REVIEW_READ
        };
        let opened = self.start(row, read);
        let calls = array(expected, "calls");
        let replies = corpus.replies(scenario, step);
        assert_eq!(calls.len(), replies.len());
        let mut terminals = Vec::new();
        let mut decoded_bytes = 0;
        for (index, ((status, body), call)) in replies.iter().zip(calls).enumerate() {
            {
                let traffic = self.traffic.0.borrow();
                let sent = &traffic.sends[start + index];
                assert_eq!(sent.scope.lease(), Some(CREDENTIALS.lease));
                assert_eq!(sent.request.origin.host(), "api.example.test");
                assert_eq!(sent.request.kind.method(), string(call, "method"));
                assert_eq!(sent.request.target, string(call, "target"));
                assert_eq!(sent.request.maximum_response_bytes(), Some(MAX_BYTES));
                assert_eq!(
                    sent.request.headers().get("accept").unwrap(),
                    "application/json"
                );
                assert!(sent.validator.is_none());
                match call.get("query").and_then(Value::as_str) {
                    Some(query) => {
                        let (body, operation) = match query {
                            "confirmHead" => (CONFIRM_BODY, "dashboardConfirmHead"),
                            "comments" => (COMMENTS_BODY, "dashboardReviewComments"),
                            _ => panic!("unexpected GraphQL query"),
                        };
                        assert_eq!(sent.request.operation, operation);
                        assert_eq!(sent.request.body.as_deref(), Some(body));
                        assert_eq!(
                            sent.request.headers().get("content-type").unwrap(),
                            "application/json"
                        );
                    }
                    None => {
                        let operation = if index == 0 {
                            "dashboardCheckRuns"
                        } else {
                            "dashboardCommitStatuses"
                        };
                        assert_eq!(sent.request.operation, operation);
                        assert!(sent.request.body.is_none());
                    }
                }
            }
            assert_eq!(i64::from(*status), integer(call, "status"));
            assert_eq!(body.len(), integer(call, "decodedResponseBytes") as usize);
            decoded_bytes += body.len();
            terminals.extend(self.reply(start + index, *status, body));
        }
        let http_count = self.traffic.0.borrow().sends.len() - start;
        assert_eq!(http_count, integer(expected, "httpRequestCount") as usize);
        assert_eq!(
            decoded_bytes,
            integer(expected, "decodedResponseBytes") as usize
        );
        let result = match opened {
            Ok(id) => {
                let [terminal]: [DetailTerminal; 1] = terminals.try_into().unwrap();
                assert_eq!(terminal.id, id);
                terminal.result
            }
            Err(error) => {
                assert!(terminals.is_empty());
                Err(error)
            }
        };
        assert_eq!(normalized(&result), compact_result(expected_result));
        println!("#28 {scenario}/{step}: {http_count} HTTP, {decoded_bytes} decoded bytes");
    }
}

#[test]
fn replays_external_checks_and_comments_then_rejects_changed_head_and_session() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    assert!(row.reference.is_some());
    for step in ["external", "comments", "changed-head"] {
        fixture.replay(&corpus, REVIEW, step, &row);
    }
    assert!(fixture.switch_account().is_empty());
    fixture.replay(&corpus, REVIEW, "changed-session", &row);
}

#[test]
fn replays_missing_head_from_observed_catalog_without_http() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, OBSERVED);
    assert!(row.reference.is_none());
    fixture.replay(&corpus, OBSERVED, "missing-head", &row);
}

#[test]
fn checks_revalidate_both_rest_inputs_and_confirm_head_before_publication() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    let read = DetailRead::Checks {
        verdict: row.checks,
        context_limit: 9,
    };
    fixture.start(&row, read).unwrap();
    let response = corpus.replies(REVIEW, "external");
    for index in [1, 0] {
        assert!(
            fixture
                .reply_with_cache(
                    index,
                    200,
                    &response[index].1,
                    CacheHeaders {
                        etag: Some(format!("\"fixture-{index}\"")),
                        ..CacheHeaders::default()
                    }
                )
                .is_empty()
        );
    }
    assert!(matches!(
        fixture.reply(2, 200, &response[2].1)[0].result,
        Ok(DetailResult::Checks(_))
    ));

    fixture.start(&row, read).unwrap();
    assert_eq!(
        fixture.traffic.0.borrow().sends[3].validator,
        Some(Validator::Etag("\"fixture-0\"".into()))
    );
    assert_eq!(
        fixture.traffic.0.borrow().sends[4].validator,
        Some(Validator::Etag("\"fixture-1\"".into()))
    );
    assert!(fixture.reply(3, 304, b"").is_empty());
    let updated = String::from_utf8(response[1].1.clone())
        .unwrap()
        .replace("failure", "success");
    assert!(fixture.reply(4, 200, updated.as_bytes()).is_empty());
    let terminal = fixture.reply(5, 200, &response[2].1);
    let Ok(DetailResult::Checks(CheckDetails {
        external_checks: checks,
        ..
    })) = &terminal[0].result
    else {
        panic!("same-head update did not return external checks");
    };
    assert_eq!(checks[0].status, "success");

    fixture.start(&row, read).unwrap();
    assert!(fixture.reply(6, 304, b"").is_empty());
    assert!(fixture.reply(7, 200, updated.as_bytes()).is_empty());
    assert_eq!(
        fixture.reply(
            8,
            200,
            br#"{"data":{"repository":{"pullRequest":{"headRefOid":"changed"}}}}"#
        )[0]
        .result,
        Err(DetailError::ChangedHead)
    );
}

#[test]
fn dashboard_coverage_requires_totals_for_both_rest_collections() {
    let corpus = Corpus::new();
    for (count, complete) in [(Some(1), true), (Some(2), false), (None, false)] {
        let mut fixture = Fixture::new();
        let row = fixture.list(&corpus, REVIEW);
        let head = &row.reference.as_ref().unwrap().head;
        fixture
            .start(
                &row,
                DetailRead::Checks {
                    verdict: row.checks,
                    context_limit: 1,
                },
            )
            .unwrap();
        assert!(
            fixture
                .reply(0, 200, br#"{"total_count":0,"check_runs":[]}"#)
                .is_empty()
        );
        let count = count.map_or(String::new(), |n| format!(r#""total_count":{n},"#));
        let statuses = format!(
            r#"{{{count}"sha":"{head}","statuses":[{{"context":"External CI","state":"failure"}}]}}"#
        );
        assert!(fixture.reply(1, 200, statuses.as_bytes()).is_empty());
        let confirm =
            format!(r#"{{"data":{{"repository":{{"pullRequest":{{"headRefOid":"{head}"}}}}}}}}"#);
        let terminal = fixture.reply(2, 200, confirm.as_bytes());
        let Ok(DetailResult::Checks(details)) = &terminal[0].result else {
            panic!("expected displayable external checks");
        };
        assert_eq!(details.is_complete, complete);
        assert_eq!(details.external_checks[0].name, "External CI");
    }
}

#[test]
fn permissions_use_bounded_fallback_but_a_learned_throttle_sends_no_http() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    let read = DetailRead::Checks {
        verdict: row.checks,
        context_limit: 250,
    };
    fixture.start(&row, read).unwrap();
    assert!(
        fixture.traffic.0.borrow().sends[0]
            .request
            .target
            .ends_with("?per_page=100")
    );
    assert!(fixture.reply(0, 403, b"{}").is_empty());
    let response = corpus.replies(REVIEW, "external");
    assert!(fixture.reply(1, 200, &response[1].1).is_empty());
    {
        let traffic = fixture.traffic.0.borrow();
        let fallback = &traffic.sends[2].request;
        assert_eq!(fallback.operation, "dashboardChecksFallback");
        let body = json::parse(fallback.body.as_ref().unwrap(), MAX_BYTES).unwrap();
        assert!(string(&body, "query").contains("contexts(first: 100)"));
    }
    let body = format!(
        r#"{{"data":{{"repository":{{"pullRequest":{{"headRefOid":"{}","statusCheckRollup":{{"contexts":{{"nodes":[{{"__typename":"StatusContext","context":"CI","state":"SUCCESS"}}]}}}}}}}}}}}}"#,
        row.reference.as_ref().unwrap().head,
    );
    assert!(fixture.reply(2, 200, body.as_bytes()).is_empty());
    let terminal = fixture.reply(3, 200, &response[2].1);
    assert_eq!(
        terminal[0].result,
        Ok(DetailResult::Checks(CheckDetails {
            is_complete: false,
            workflow_runs: Vec::new(),
            external_checks: vec![ExternalCheck {
                name: "CI".into(),
                status: "SUCCESS".into(),
                conclusion: None,
                details_url: None,
                summary: None,
                actions_target: None,
            }],
        }))
    );

    fixture.start(&row, read).unwrap();
    let rate_limit = RateLimit {
        kind: LimitKind::Secondary,
        status: 403,
        resource: None,
        retry_at: Duration::from_secs(60),
    };
    let attempt = fixture.traffic.0.borrow().sends[4].attempt;
    let completions = fixture.reads.complete(
        attempt,
        Ok(Response {
            status: 403,
            body: Vec::new(),
            cache: CacheHeaders::default(),
            rate_limit: Some(rate_limit.clone()),
        }),
    );
    assert_eq!(
        fixture.handle(&completions)[0].result,
        Err(DetailError::Read(ReadError::RateLimited(
            rate_limit.clone()
        )))
    );
    assert_eq!(fixture.traffic.0.borrow().cancels.len(), 1);
    assert!(fixture.reply(5, 200, &response[1].1).is_empty());
    assert_eq!(
        fixture.start(&row, read),
        Err(DetailError::Read(ReadError::RateLimited(rate_limit)))
    );
    assert_eq!(fixture.traffic.0.borrow().sends.len(), 6);
}

#[test]
fn coalesced_comments_cancel_independently_and_reject_a_held_previous_session() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    let first = fixture.start(&row, REVIEW_READ).unwrap();
    let second = fixture.start(&row, REVIEW_READ).unwrap();
    assert_eq!(fixture.traffic.0.borrow().sends.len(), 1);
    assert_eq!(
        fixture
            .driver
            .cancel(&mut fixture.reads, first)
            .unwrap()
            .result,
        Err(DetailError::Read(ReadError::Cancelled))
    );
    assert!(fixture.traffic.0.borrow().cancels.is_empty());
    let response = corpus.replies(REVIEW, "comments");
    let terminals = fixture.reply(0, 200, &response[0].1);
    assert_eq!(terminals.len(), 1);
    assert_eq!(terminals[0].id, second);
    assert!(terminals[0].result.is_ok());

    let held = fixture.start(&row, REVIEW_READ).unwrap();
    let retired = fixture.switch_account();
    let terminals = fixture.handle(&retired);
    assert_eq!(terminals.len(), 1);
    assert_eq!(terminals[0].id, held);
    assert_eq!(terminals[0].result, Err(DetailError::ChangedSession));
    assert!(fixture.reply(1, 200, &response[0].1).is_empty());
    assert_eq!(fixture.traffic.0.borrow().sends.len(), 2);
}

#[test]
fn full_reference_and_current_configuration_are_required_at_dispatch_and_completion() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    let mut forged = row.clone();
    forged.reference.as_mut().unwrap().id += 1;
    assert_eq!(
        fixture.start(&forged, REVIEW_READ),
        Err(DetailError::Reference(CatalogError::StaleReference))
    );
    assert!(fixture.traffic.0.borrow().sends.is_empty());

    fixture.start(&row, REVIEW_READ).unwrap();
    fixture.generation.configuration += 1;
    fixture.generation.epoch += 1;
    fixture.catalog.install(fixture.generation).unwrap();
    let response = corpus.replies(REVIEW, "comments");
    assert_eq!(
        fixture.reply(0, 200, &response[0].1)[0].result,
        Err(DetailError::Reference(CatalogError::ExpiredReference))
    );
    assert_eq!(
        fixture.start(&row, REVIEW_READ),
        Err(DetailError::Reference(CatalogError::ExpiredReference))
    );
    assert_eq!(fixture.traffic.0.borrow().sends.len(), 1);
}

#[test]
fn a_catalog_head_replacement_retires_a_held_read_in_the_same_session() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    fixture.start(&row, REVIEW_READ).unwrap();
    let mut listing = fixture
        .catalog
        .begin(
            fixture.generation,
            ListingCategory::ReviewRequested,
            fixture.origin.clone(),
            "/graphql",
            8,
        )
        .unwrap();
    assert!(listing.request().is_some());
    let body = &corpus.replies(REVIEW, "list")[0].1;
    let replaced = std::str::from_utf8(body).unwrap().replace(
        &row.reference.as_ref().unwrap().head,
        "cccccccccccccccccccccccccccccccccccccccc",
    );
    fixture
        .catalog
        .accept_graphql_page(&mut listing, replaced.as_bytes(), MAX_BYTES)
        .unwrap();
    fixture.catalog.publish(listing).unwrap();
    let response = corpus.replies(REVIEW, "comments");
    assert_eq!(
        fixture.reply(0, 200, &response[0].1)[0].result,
        Err(DetailError::Reference(CatalogError::StaleReference))
    );
    assert_eq!(
        fixture.start(&row, REVIEW_READ),
        Err(DetailError::Reference(CatalogError::StaleReference))
    );
    assert_eq!(fixture.traffic.0.borrow().sends.len(), 1);
}

#[test]
fn comments_filter_resolved_and_outdated_threads_and_preserve_optional_metadata() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    fixture.start(&row, REVIEW_READ).unwrap();
    let body = r#"{"data":{"repository":{"pullRequest":{
        "headRefOid":"LISTED_HEAD","reviewThreads":{"nodes":[
            {"isResolved":true,"isOutdated":false,"path":"Resolved","comments":{"nodes":[]}},
            {"isResolved":false,"isOutdated":true,"path":"Outdated","comments":{"nodes":[]}},
            {"isResolved":false,"isOutdated":false,"path":null,"comments":null},
            {"isResolved":false,"isOutdated":false,"path":"Live","comments":{"nodes":[
                {"url":"https://github.com/comment/1","bodyText":" \n","author":{"login":"reviewer"}},
                {"url":"https://github.com/comment/2","bodyText":"No login","author":null},
                {"url":"https://github.com/comment/3","bodyText":"  Keep the spacing.  ",
                 "author":{"login":"reviewer","avatarUrl":"https://example.test/avatar"}}
            ]}}
        ]}
    }}}}"#.replace("LISTED_HEAD", &row.reference.as_ref().unwrap().head.to_ascii_uppercase());
    let terminal = fixture.reply(0, 200, body.as_bytes());
    let Ok(DetailResult::ReviewComments {
        thread_count,
        comments,
    }) = &terminal[0].result
    else {
        panic!("expected unresolved comments");
    };
    assert_eq!((*thread_count, comments.len()), (2, 1));
    assert_eq!(comments[0].body, "  Keep the spacing.  ");
    assert_eq!(comments[0].file, "Live");
    assert_eq!(
        comments[0].author_avatar_url.as_deref(),
        Some("https://example.test/avatar")
    );
    assert!(comments[0].created_at.is_none());

    fixture.start(&row, REVIEW_READ).unwrap();
    assert_eq!(
        fixture.reply(
            1,
            200,
            br#"{"data":null,"errors":[{"message":" Review access denied "}]}"#
        )[0]
        .result,
        Err(DetailError::GraphQlRejected(vec![
            "Review access denied".into()
        ]))
    );
    assert_eq!(fixture.traffic.0.borrow().sends.len(), 2);
}

fn find<'a>(list: &'a Value, id: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|row| string(row, "id") == id)
        .unwrap()
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    value
        .get(key)
        .unwrap_or_else(|| panic!("missing fixture field {key}"))
}

fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    field(value, key).as_str().unwrap()
}

fn integer(value: &Value, key: &str) -> i64 {
    field(value, key).as_i64().unwrap()
}

fn array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    field(value, key).as_array().unwrap()
}

fn normalized(result: &Result<DetailResult, DetailError>) -> String {
    fn object(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
        Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key.into(), value))
                .collect(),
        )
    }

    fn optional(fields: impl IntoIterator<Item = (&'static str, Option<String>)>) -> Value {
        object(
            fields
                .into_iter()
                .filter_map(|(key, value)| Some((key, Value::String(value?)))),
        )
    }

    fn string(value: &str) -> Value {
        Value::String(value.into())
    }

    let result = match result {
        Ok(DetailResult::Checks(CheckDetails {
            workflow_runs,
            external_checks: checks,
            ..
        })) => object([
            ("kind", string("checks")),
            (
                "workflowRunCount",
                Value::Number(workflow_runs.len().to_string()),
            ),
            (
                "externalChecks",
                Value::Array(
                    checks
                        .iter()
                        .map(|check| {
                            optional([
                                ("name", Some(check.name.clone())),
                                ("status", Some(check.status.clone())),
                                ("conclusion", check.conclusion.clone()),
                                ("detailsURL", check.details_url.clone()),
                                ("summary", check.summary.clone()),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
        Ok(DetailResult::ReviewComments {
            thread_count,
            comments,
        }) => object([
            ("kind", string("comments")),
            ("threadCount", Value::Number(thread_count.to_string())),
            (
                "comments",
                Value::Array(
                    comments
                        .iter()
                        .map(|comment| {
                            let mut fields = BTreeMap::from([
                                ("url".into(), string(&comment.url)),
                                ("author".into(), string(&comment.author_login)),
                                ("body".into(), string(&comment.body)),
                                ("file".into(), string(&comment.file)),
                            ]);
                            if let Some(date) = comment.created_at {
                                fields.insert(
                                    "createdAt".into(),
                                    Value::Number(
                                        date.duration_since(SystemTime::UNIX_EPOCH)
                                            .unwrap()
                                            .as_secs()
                                            .to_string(),
                                    ),
                                );
                            }
                            assert!(comment.author_avatar_url.is_none());
                            Value::Object(fields)
                        })
                        .collect(),
                ),
            ),
        ]),
        Err(error) => {
            let code = match error {
                DetailError::ChangedHead => "changedHead",
                DetailError::ChangedSession => "changedSession",
                DetailError::MissingHead => "missingHead",
                other => panic!("unexpected detail error {other:?}"),
            };
            object([
                ("kind", string("error")),
                ("error", object([("code", string(code))])),
            ])
        }
    };
    compact_result(&result)
}

fn compact_result(result: &Value) -> String {
    let mut output = String::new();
    compact_json(result, &mut output);
    output
}

// Match the Swift corpus loader's sorted compact serialization with escaped solidi.
fn compact_json(value: &Value, output: &mut String) {
    fn quoted(text: &str, output: &mut String) {
        output.push('"');
        for character in text.chars() {
            match character {
                '/' => output.push_str("\\/"),
                '"' => output.push_str("\\\""),
                '\\' => output.push_str("\\\\"),
                '\n' => output.push_str("\\n"),
                '\t' => output.push_str("\\t"),
                '\r' => output.push_str("\\r"),
                '\u{08}' => output.push_str("\\b"),
                '\u{0c}' => output.push_str("\\f"),
                ch if ch.is_control() && ch < ' ' => {
                    output.push_str(&format!("\\u{:04x}", ch as u32))
                }
                ch => output.push(ch),
            }
        }
        output.push('"');
    }

    match value {
        Value::Object(fields) => {
            output.push('{');
            for (index, (key, value)) in fields.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                quoted(key, output);
                output.push(':');
                compact_json(value, output);
            }
            output.push('}');
        }
        Value::Array(values) => {
            output.push('[');
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                compact_json(value, output);
            }
            output.push(']');
        }
        Value::String(text) => quoted(text, output),
        Value::Number(number) => output.push_str(number),
        Value::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
        Value::Null => output.push_str("null"),
    }
}
