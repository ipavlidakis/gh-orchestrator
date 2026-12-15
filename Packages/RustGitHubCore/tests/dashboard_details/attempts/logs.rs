use super::*;
use gh_rust_github_core::dashboard_details::attempts::logs::{
    BoundedLogFailure, JobLogError, JobLogHttpRequest, JobLogPreview, JobLogProgress, JobLogRead,
    JobLogRequest, JobLogResponse, JobLogSelection, JobLogTruncation,
};

const STORAGE: &str = "https://productionresultssa18.blob.core.windows.net/synthetic/log?sig=example%2Bfixture%3D&part=1";
const LOG_PATH: &str = "/repos/elsewhere/library/actions/jobs/50/logs";
const BYTE_LIMIT: usize = 64 * 1024;

fn select(
    fixture: &mut AttemptFixture,
    origin: ActionsOrigin,
    status: &str,
) -> ActionsReadTerminal {
    let index = fixture.sends();
    fixture
        .start(
            origin,
            ActionsRead::Details(ActionsTarget::Job {
                id: 50,
                run_id: Some(99),
            }),
        )
        .unwrap();
    fixture.get(index, "actionsCheckJob", JOB);
    let job = action_job(fixture.head(), Some(2)).replace("completed", status);
    assert!(fixture.reply(index, 200, &job).is_empty());
    fixture.get(index + 1, "actionsCheckRun", RUN);
    let run = action_run(fixture.head(), 3);
    assert!(fixture.reply(index + 1, 200, &run).is_empty());
    let permission = access(fixture.head(), "READ");
    let terminal = only(fixture.graph_access(index + 2, "actionsCheckAccess", &permission));
    assert!(matches!(
        terminal.result,
        Ok(ActionsReadResult::Details {
            viewer_can_retry: false,
            ..
        })
    ));
    assert_eq!(fixture.sends(), index + 3);
    terminal
}

fn selection(fixture: &mut AttemptFixture) -> JobLogSelection {
    let origin = fixture.dashboard.clone();
    select(fixture, origin, "completed")
        .job_log_selection()
        .unwrap()
        .clone()
}

fn start(fixture: &AttemptFixture, selection: &JobLogSelection) -> Result<JobLogRead, JobLogError> {
    fixture
        .driver
        .start_job_log(&fixture.runtime.reads, fixture.scopes(), selection)
}

fn bounded(progress: JobLogProgress) -> JobLogRequest {
    let JobLogProgress::BoundedRequest(request) = progress else {
        panic!("expected bounded effect")
    };
    request
}

fn result(progress: JobLogProgress) -> Result<JobLogPreview, JobLogError> {
    let JobLogProgress::Finished(result) = progress else {
        panic!("expected log terminal")
    };
    result
}

fn assert_api(request: &JobLogRequest) {
    let JobLogHttpRequest::Api {
        origin,
        target,
        lease,
    } = request.request()
    else {
        panic!("expected API leg")
    };
    assert_eq!(origin.scheme(), "https");
    assert_eq!(origin.host(), "api.example.test");
    assert_eq!(target, LOG_PATH);
    assert_eq!(*lease, CREDENTIALS.lease);
    assert_eq!(request.maximum_decoded_bytes(), 0);
    assert_eq!(
        request.headers(),
        &[
            ("Accept", "application/vnd.github+json"),
            ("X-GitHub-Api-Version", "2022-11-28")
        ]
    );
}

fn assert_storage(request: &JobLogRequest, location: &str) {
    let JobLogHttpRequest::Storage { signed_url } = request.request() else {
        panic!("expected storage leg")
    };
    assert_eq!(signed_url, location);
    assert_eq!(request.maximum_decoded_bytes(), BYTE_LIMIT);
    assert_eq!(request.headers(), &[("Accept-Encoding", "identity")]);
}

fn admit(
    fixture: &AttemptFixture,
    log: &mut JobLogRead,
    request: &JobLogRequest,
) -> Result<(), JobLogError> {
    log.admit_request(request, &fixture.runtime.reads, fixture.scopes())
}

fn complete_bounded(
    fixture: &AttemptFixture,
    log: &mut JobLogRead,
    request: &JobLogRequest,
    response: Result<JobLogResponse<'_>, BoundedLogFailure>,
) -> Option<JobLogProgress> {
    log.complete_bounded(request, response, &fixture.runtime.reads, fixture.scopes())
}

fn redirect(status: u16, location: Option<&str>) -> JobLogResponse<'_> {
    JobLogResponse {
        status,
        location,
        mime_type: None,
        bytes: &[],
        truncated: false,
    }
}

fn body(status: u16, bytes: &[u8], truncated: bool) -> JobLogResponse<'_> {
    JobLogResponse {
        status,
        location: None,
        mime_type: Some("text/plain"),
        bytes,
        truncated,
    }
}

fn begin(fixture: &AttemptFixture, selection: &JobLogSelection) -> (JobLogRead, JobLogRequest) {
    let log = start(fixture, selection).unwrap();
    let api = log.next_request().unwrap();
    assert_api(&api);
    (log, api)
}

fn download(
    fixture: &AttemptFixture,
    log: &mut JobLogRead,
    api: &JobLogRequest,
    url: &str,
) -> JobLogRequest {
    admit(fixture, log, api).unwrap();
    let storage =
        bounded(complete_bounded(fixture, log, api, Ok(redirect(302, Some(url)))).unwrap());
    assert_storage(&storage, url);
    storage
}

fn finish(
    fixture: &AttemptFixture,
    log: &mut JobLogRead,
    storage: &JobLogRequest,
    response: JobLogResponse<'_>,
) -> JobLogPreview {
    admit(fixture, log, storage).unwrap();
    let preview = result(complete_bounded(fixture, log, storage, Ok(response)).unwrap()).unwrap();
    assert!(log.next_request().is_none());
    preview
}

#[test]
fn both_origins_issue_only_lazy_logs_and_reopen_with_a_fresh_signed_url() {
    for from_viewer in [false, true] {
        let mut fixture = AttemptFixture::new();
        let origin = if from_viewer {
            fixture.viewer_origin()
        } else {
            fixture.dashboard.clone()
        };
        let details = select(&mut fixture, origin, "completed");
        let selection = details.job_log_selection().unwrap();
        assert_eq!(fixture.sends(), 3);
        for location in [
            STORAGE,
            "https://results-receiver.actions.githubusercontent.com/log?sig=other%2Bfixture",
        ] {
            let (mut log, api) = begin(&fixture, selection);
            assert!(
                complete_bounded(&fixture, &mut log, &api, Ok(redirect(302, Some(location))))
                    .is_none()
            );
            let storage = download(&fixture, &mut log, &api, location);
            assert!(
                complete_bounded(&fixture, &mut log, &api, Ok(redirect(302, Some(location))))
                    .is_none()
            );
            let preview = finish(
                &fixture,
                &mut log,
                &storage,
                body(200, b"build complete\n", false),
            );
            assert_eq!(
                preview,
                JobLogPreview {
                    text: "build complete\n".into(),
                    truncation: None
                }
            );
            assert!(
                log.revalidate(&fixture.runtime.reads, fixture.scopes())
                    .is_ok()
            );
            assert_eq!(fixture.sends(), 3);
        }
    }
}

#[test]
fn pending_job_or_run_only_never_issues_a_log_selection_and_foreign_issuers_expire() {
    let mut fixture = AttemptFixture::new();
    let origin = fixture.dashboard.clone();
    assert!(
        select(&mut fixture, origin.clone(), "in_progress")
            .job_log_selection()
            .is_none()
    );

    fixture
        .start(origin, ActionsRead::Details(ActionsTarget::Run(99)))
        .unwrap();
    let run = action_run(fixture.head(), 3);
    assert!(fixture.reply(3, 200, &run).is_empty());
    let write = access(fixture.head(), "ADMIN");
    assert!(
        only(fixture.graph_access(4, "actionsCheckAccess", &write))
            .job_log_selection()
            .is_none()
    );
    assert_eq!(fixture.sends(), 5);

    let issued = selection(&mut fixture);
    let different_client = AttemptFixture::new();
    assert!(matches!(
        start(&different_client, &issued),
        Err(JobLogError::Context(ActionsReadError::ExpiredReference))
    ));
    assert_eq!(different_client.sends(), 0);
}

#[test]
fn api_denial_missing_and_non_redirect_statuses_do_not_send_a_download() {
    let mut fixture = AttemptFixture::new();
    let selection = selection(&mut fixture);
    for (status, error) in [
        (401, JobLogError::AccessDenied),
        (403, JobLogError::AccessDenied),
        (404, JobLogError::Unavailable),
        (410, JobLogError::Unavailable),
        (200, JobLogError::RequestFailed),
        (301, JobLogError::RequestFailed),
        (307, JobLogError::RequestFailed),
        (500, JobLogError::RequestFailed),
    ] {
        let start = fixture.sends();
        let (mut log, api) = begin(&fixture, &selection);
        admit(&fixture, &mut log, &api).unwrap();
        assert_eq!(
            result(
                complete_bounded(
                    &fixture,
                    &mut log,
                    &api,
                    Ok(redirect(status, Some(STORAGE)))
                )
                .unwrap()
            ),
            Err(error)
        );
        assert_eq!(fixture.sends(), start);
    }
}

#[test]
fn redirect_admission_matches_the_literal_storage_origins_and_keeps_query_bytes() {
    let mut fixture = AttemptFixture::new();
    let selection = selection(&mut fixture);
    for location in [
        None,
        Some("http://productionresultssa18.blob.core.windows.net/log?sig=x"),
        Some("https://productionresultssa18.blob.core.windows.net.example.test/log?sig=x"),
        Some("https://user@productionresultssa18.blob.core.windows.net/log?sig=x"),
        Some("https://productionresultssa18.blob.core.windows.net:1234/log?sig=x"),
        Some("https://productionresultssa20.blob.core.windows.net/log?sig=x"),
        Some("https://productionresultssa018.blob.core.windows.net/log?sig=x"),
        Some("https://productionresultssa200.blob.core.windows.net/log?sig=x"),
        Some("https://productionresultssa18.blob.core.windows.net/log"),
        Some("https://results-receiver.actions.githubusercontent.com/log?"),
        Some("https://results-receiver.actions.githubusercontent.com/log?sig=%invalid"),
        Some("https://results-receiver.actions.githubusercontent.com/log?sig=x#fragment"),
        Some("https://results-receiver.actions.githubusercontent.com?sig=x"),
        Some("https://results-receiver.actions.githubusercontent.com.//log?sig=x"),
        Some("https://127.0.0.1/log?sig=x"),
        Some("/relative?sig=x"),
    ] {
        let (mut log, api) = begin(&fixture, &selection);
        admit(&fixture, &mut log, &api).unwrap();
        assert_eq!(
            result(
                complete_bounded(&fixture, &mut log, &api, Ok(redirect(302, location))).unwrap()
            ),
            Err(JobLogError::RedirectRejected),
            "fixture {location:?}",
        );
    }

    for shard in [0, 19, 30, 49, 100, 199] {
        let location = format!(
            "HTTPS://PRODUCTIOnresultssa{shard}.blob.core.windows.net:443/log?sig=fixture%2b%2F&x=%3D&x=2"
        );
        let (mut log, api) = begin(&fixture, &selection);
        let storage = download(&fixture, &mut log, &api, &location);
        assert_storage(&storage, &location);
        assert!(log.cancel().is_none());
    }
}

#[test]
fn storage_failures_are_safe_and_follow_no_second_redirect() {
    let mut fixture = AttemptFixture::new();
    let selection = selection(&mut fixture);
    for (response, expected) in [
        (Ok(redirect(401, None)), JobLogError::Expired),
        (Ok(redirect(403, None)), JobLogError::Expired),
        (Ok(redirect(410, None)), JobLogError::Expired),
        (Ok(redirect(404, None)), JobLogError::Unavailable),
        (
            Ok(redirect(301, Some(STORAGE))),
            JobLogError::RedirectRejected,
        ),
        (
            Ok(redirect(302, Some(STORAGE))),
            JobLogError::RedirectRejected,
        ),
        (Ok(redirect(500, None)), JobLogError::RequestFailed),
        (Err(BoundedLogFailure::Failed), JobLogError::RequestFailed),
        (Err(BoundedLogFailure::Cancelled), JobLogError::Cancelled),
        (Ok(body(200, b"", false)), JobLogError::Unavailable),
        (
            Ok(body(200, b"bad\0bytes", false)),
            JobLogError::Unavailable,
        ),
        (
            Ok(JobLogResponse {
                mime_type: Some("text/html"),
                ..body(200, b"error", false)
            }),
            JobLogError::Unavailable,
        ),
    ] {
        let index = fixture.sends();
        let (mut log, api) = begin(&fixture, &selection);
        let storage = download(&fixture, &mut log, &api, STORAGE);
        admit(&fixture, &mut log, &storage).unwrap();
        assert_eq!(
            result(complete_bounded(&fixture, &mut log, &storage, response).unwrap()),
            Err(expected)
        );
        assert_eq!(fixture.sends(), index);
    }
}

#[test]
fn preview_keeps_64_kib_and_400_lines_at_the_correct_end_with_swift_newlines() {
    let mut fixture = AttemptFixture::new();
    let selection = selection(&mut fixture);
    let numbered = (1..=402)
        .map(|line| format!("{line}\r\n"))
        .collect::<String>();
    let expected_beginning = (1..=400)
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\r\n");
    let expected_end = (3..=402)
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\r\n");
    let full_limit = "A".repeat(BYTE_LIMIT);
    let mut split_utf8 = vec![b'a'; BYTE_LIMIT - 1];
    split_utf8.extend_from_slice("🦀".as_bytes());
    let unicode = "line\u{85}".repeat(400) + "last\u{2028}";
    for (bytes, truncated, expected, truncation) in [
        (
            numbered.as_bytes(),
            true,
            expected_beginning,
            Some(JobLogTruncation::Beginning),
        ),
        (
            numbered.as_bytes(),
            false,
            expected_end,
            Some(JobLogTruncation::End),
        ),
        (full_limit.as_bytes(), false, full_limit.clone(), None),
        (
            full_limit.as_bytes(),
            true,
            full_limit.clone(),
            Some(JobLogTruncation::Beginning),
        ),
        (
            split_utf8.as_slice(),
            false,
            "a".repeat(BYTE_LIMIT - 1) + "�",
            Some(JobLogTruncation::Beginning),
        ),
        (
            unicode.as_bytes(),
            false,
            "line\u{85}".repeat(399) + "last",
            Some(JobLogTruncation::End),
        ),
    ] {
        let (mut log, api) = begin(&fixture, &selection);
        let storage = download(&fixture, &mut log, &api, STORAGE);
        let response = JobLogResponse {
            mime_type: Some("APPLICATION/OCTET-STREAM"),
            ..body(200, bytes, truncated)
        };
        let preview = finish(&fixture, &mut log, &storage, response);
        assert!(
            preview.text == expected,
            "bounded text disagreed with the reference"
        );
        assert_eq!(preview.truncation, truncation);
    }
    let complete = (0..400).map(|_| "a\n").collect::<String>();
    let (mut log, api) = begin(&fixture, &selection);
    let storage = download(&fixture, &mut log, &api, STORAGE);
    let preview = finish(
        &fixture,
        &mut log,
        &storage,
        body(200, complete.as_bytes(), false),
    );
    assert_eq!(
        preview,
        JobLogPreview {
            text: complete,
            truncation: None
        }
    );
}

#[test]
fn historical_job_reopens_after_the_displayed_attempt_advances_with_two_bounded_legs() {
    let mut fixture = AttemptFixture::new();
    let selection = selection(&mut fixture);

    let (mut first, api) = begin(&fixture, &selection);
    let storage = download(&fixture, &mut first, &api, STORAGE);
    assert_eq!(
        finish(
            &fixture,
            &mut first,
            &storage,
            body(200, b"attempt two", false)
        )
        .text,
        "attempt two"
    );
    assert_eq!(fixture.sends(), 3);

    fixture
        .start(
            fixture.dashboard.clone(),
            ActionsRead::Details(ActionsTarget::Run(99)),
        )
        .unwrap();
    fixture.get(3, "actionsCheckRun", RUN);
    let updated = action_run(fixture.head(), 4);
    assert!(fixture.reply(3, 200, &updated).is_empty());
    let permission = access(fixture.head(), "READ");
    let run = only(fixture.graph_access(4, "actionsCheckAccess", &permission));
    assert!(matches!(
        run.result,
        Ok(ActionsReadResult::Details {
            run: ActionsRunDetails { attempt: 4, .. },
            ..
        })
    ));

    let (mut reopened, api) = begin(&fixture, &selection);
    let second_url = "https://results-receiver.actions.githubusercontent.com/log?sig=second";
    let storage = download(&fixture, &mut reopened, &api, second_url);
    assert_eq!(
        finish(
            &fixture,
            &mut reopened,
            &storage,
            body(200, b"attempt two", false)
        )
        .text,
        "attempt two"
    );
    assert_eq!(fixture.sends(), 5);
}

#[test]
fn replaced_lease_or_retired_viewer_prevents_continuation_and_late_publication() {
    let mut fixture = AttemptFixture::new();
    let origin = fixture.viewer_origin();
    let viewer_selection = select(&mut fixture, origin, "completed")
        .job_log_selection()
        .unwrap()
        .clone();
    let (mut log, api) = begin(&fixture, &viewer_selection);
    let storage = download(&fixture, &mut log, &api, STORAGE);
    fixture.viewer.0 = None;
    assert_eq!(
        admit(&fixture, &mut log, &storage),
        Err(JobLogError::Context(ActionsReadError::ExpiredReference))
    );
    assert!(
        complete_bounded(&fixture, &mut log, &storage, Ok(body(200, b"late", false))).is_none()
    );
    assert_eq!(fixture.sends(), 3);

    let selection = selection(&mut fixture);
    let (mut log, api) = begin(&fixture, &selection);
    let storage = download(&fixture, &mut log, &api, STORAGE);
    admit(&fixture, &mut log, &storage).unwrap();
    assert!(
        fixture
            .runtime
            .reads
            .install_credentials(CredentialScope {
                session: CREDENTIALS.session,
                lease: LeaseId(CREDENTIALS.lease.0 + 1),
            })
            .unwrap()
            .is_empty()
    );
    let sends = fixture.sends();
    assert_eq!(
        result(
            complete_bounded(&fixture, &mut log, &storage, Ok(body(200, b"late", false))).unwrap()
        ),
        Err(JobLogError::Context(ActionsReadError::ChangedSession))
    );
    assert!(matches!(
        start(&fixture, &selection),
        Err(JobLogError::Context(ActionsReadError::ChangedSession))
    ));
    assert_eq!(fixture.sends(), sends);
}

#[test]
fn bounded_effects_are_single_use_and_cancellation_drops_the_outstanding_download() {
    let mut fixture = AttemptFixture::new();
    let selection = selection(&mut fixture);
    let (mut log, api) = begin(&fixture, &selection);
    let storage = download(&fixture, &mut log, &api, STORAGE);
    admit(&fixture, &mut log, &storage).unwrap();
    assert_eq!(
        admit(&fixture, &mut log, &storage),
        Err(JobLogError::Cancelled)
    );
    assert!(log.cancel().is_some());
    assert!(
        complete_bounded(&fixture, &mut log, &storage, Ok(body(200, b"late", false))).is_none()
    );
    assert_eq!(fixture.sends(), 3);
}

#[test]
fn log_admission_requires_the_existing_https_api_base_without_a_query() {
    for (scheme, path) in [("http", ""), ("https", "/api?tenant=fixture")] {
        let mut fixture = AttemptFixture::new();
        fixture.driver = ActionsReads::new(DetailEndpoints {
            rest_origin: Origin::new(scheme, "api.example.test", None),
            rest_base_path: path.into(),
            graphql_origin: fixture.runtime.origin.clone(),
            graphql_target: "/graphql".into(),
            maximum_response_bytes: MAX_BYTES,
            maximum_job_pages: 10,
        });
        // Use the ordinary diagnostics read to issue a selection on this client.
        let origin = fixture.dashboard.clone();
        fixture
            .start(
                origin,
                ActionsRead::Details(ActionsTarget::Job {
                    id: 50,
                    run_id: Some(99),
                }),
            )
            .unwrap();
        let job = action_job(fixture.head(), Some(2));
        assert!(fixture.reply(0, 200, &job).is_empty());
        let run = action_run(fixture.head(), 3);
        assert!(fixture.reply(1, 200, &run).is_empty());
        let read = access(fixture.head(), "READ");
        let details = only(fixture.graph_access(2, "actionsCheckAccess", &read));
        assert!(matches!(
            start(&fixture, details.job_log_selection().unwrap()),
            Err(JobLogError::Unavailable)
        ));
        assert_eq!(fixture.sends(), 3);
    }
}
