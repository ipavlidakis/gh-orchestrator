//! Each read class accepts a response up to its own bound and fails cleanly one byte above it.

use super::*;

#[path = "merge.rs"]
mod merge;
#[path = "metadata.rs"]
mod metadata;

const ORDINARY: usize = 256 * 1024;
const LARGE: usize = 4 * 1024 * 1024;
const PATCH: usize = 8 * 1024 * 1024;

#[test]
fn the_host_header_declares_the_same_limits_and_events() {
    let header = include_str!("../../BackendBridge.h");
    for line in [
        "GH_BRIDGE_MAX_BODY = 256 * 1024,",
        "GH_BRIDGE_MAX_LARGE_BODY = 4 * 1024 * 1024,",
        "GH_BRIDGE_MAX_PATCH_BODY = 8 * 1024 * 1024,",
        "GH_BRIDGE_START = 1,",
        "GH_BRIDGE_LARGE_START = 11,",
        "GH_BRIDGE_PATCH_START = 12,",
    ] {
        assert!(header.contains(&format!("    {line}\n")), "{line}");
    }
    assert_eq!(
        (MAX_BODY, MAX_LARGE_BODY, MAX_PATCH_BODY),
        (ORDINARY, LARGE, PATCH)
    );
    assert_eq!((LARGE_START, PATCH_START), (11, 12));
}

const HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const REVISION: &str =
    r#""id":"fixture-pr","baseRefOid":"fixture-base","headRefOid":"fixture-head""#;

unsafe extern "C" fn conversion(
    context: *mut std::ffi::c_void,
    operation: u64,
    tag: u32,
    first: Bytes,
    second: Bytes,
    output: *mut u8,
    capacity: u32,
    result: *mut settings::PlatformResult,
) -> u32 {
    let text = match tag {
        2 => unsafe { first.view(MAX_BODY).unwrap() }.to_vec(),
        8 => {
            let url = std::str::from_utf8(unsafe { first.view(MAX_BODY).unwrap() }).unwrap();
            let path = url.strip_prefix("https://github.com").unwrap();
            format!(r#"{{"scheme":"https","host":"github.com","hasUserInfo":false,"path":"{path}","encodedPath":"{path}"}}"#)
                .into_bytes()
        }
        _ => {
            return unsafe {
                settings_conversion(
                    context, operation, tag, first, second, output, capacity, result,
                )
            };
        }
    };
    assert!(text.len() <= capacity as usize);
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), output, text.len());
        result.write(settings::PlatformResult {
            value: 0,
            nanos: 0,
            count: text.len() as u32,
        });
    }
    OK
}

struct Reads(Fixture);

impl Reads {
    fn install(mode: u64, port: u32) -> Self {
        let id = |low| Id { high: 0, low };
        let scope = Scope {
            runtime: id(1),
            account: id(2),
            lease: id(3),
        };
        let handle = gh_bridge_create(
            2,
            size_of::<Command>() as u32,
            size_of::<Event>() as u32,
            scope.runtime,
        );
        assert!(!handle.is_null());
        let reads = Self(Fixture { handle, scope });
        assert_eq!(reads.send(1, mode, port, &[]), OK);
        reads
    }

    /// A viewer bound by address, as the released app opens it.
    fn viewer() -> Self {
        let reads = Self::install(
            7 | GITHUB_API_INSTALL_FLAG
                | actions_writes::INSTALL_FLAG
                | logs::INSTALL_FLAG
                | dashboard_details::INSTALL_FLAG
                | viewer_writes::INSTALL_FLAG
                | viewer::FRESH_READS_INSTALL_FLAG,
            0,
        );
        let mut address = vec![0; 24];
        address.extend_from_slice(b"\x00\x07fixture\x00\x07project");
        address.extend_from_slice(&1_i64.to_be_bytes());
        assert_eq!(reads.send(14, 1, 13, &address), OK);
        assert_eq!(reads.0.next().unwrap().0.code, 0);
        reads
    }

    fn send(&self, tag: u32, token: u64, code: u32, body: &[u8]) -> u32 {
        let bytes = |data: &[u8]| Bytes {
            bytes: data.as_ptr(),
            count: data.len() as u32,
        };
        let command = Command {
            scope: self.0.scope,
            token,
            instant_ms: 0,
            unix_ms: 0,
            tag,
            code,
            headers: bytes(&[]),
            body: bytes(body),
        };
        unsafe {
            gh_bridge_apply_with_settings(
                self.0.handle,
                &command,
                Some(conversion),
                std::ptr::null_mut(),
            )
        }
    }

    fn start_viewer(&self, token: u64, code: u32, input: &[u8]) -> Event {
        let mut bytes = 1_u64.to_be_bytes().to_vec();
        bytes.extend([0; 24]);
        bytes.extend(input);
        assert_eq!(self.send(14, token, code, &bytes), OK);
        self.0.next().unwrap().0
    }

    fn reply(&self, attempt: &Event, body: &[u8]) {
        assert_eq!(
            self.send(7, attempt.token, 200, body),
            OK,
            "a {} byte response",
            body.len()
        );
    }

    /// Rejects one byte above the bound. The host then reports the overflow that it saw itself.
    fn overflow(&self, attempt: &Event, limit: usize) {
        assert_eq!(
            self.send(7, attempt.token, 200, &vec![b' '; limit + 1]),
            INVALID
        );
        assert_eq!(self.send(7, attempt.token, 1, &[]), OK);
    }

    fn terminal(&self, token: u64, code: u32) -> Vec<u8> {
        let (event, bytes) = self.0.next().unwrap();
        assert_eq!((event.tag, event.token, event.code), (3, token, code));
        assert!(self.0.next().is_none());
        bytes
    }

    fn load_catalog(&self, token: u64) {
        let attempt = self.start_viewer(token, 1, &[0]);
        self.reply(&attempt, catalog().as_bytes());
        self.terminal(token, 0);
    }
}

fn catalog() -> String {
    format!(
        r#"{{"data":{{"repository":{{"pullRequest":{{{REVISION},"changedFiles":1,"files":{{"nodes":[],"pageInfo":{{"hasNextPage":false}}}}}}}}}}}}"#
    )
}

fn padded(body: &str, size: usize) -> Vec<u8> {
    let mut bytes = body.as_bytes().to_vec();
    assert!(bytes.len() <= size);
    bytes.resize(size, b' ');
    bytes
}

fn patch_input() -> Vec<u8> {
    let mut input = vec![1];
    for value in ["fixture-pr", "fixture-base", "fixture-head"] {
        dashboard::text(&mut input, value).unwrap();
    }
    input
}

#[test]
fn patch_pages_load_up_to_their_limit_and_retry_after_an_overflow() {
    let reads = Reads::viewer();
    reads.load_catalog(2);
    let failed = reads.start_viewer(3, 2, &patch_input());
    reads.overflow(&failed, PATCH);
    reads.terminal(3, 4);

    for (token, size) in [(4, 775_488), (5, PATCH)] {
        let page = padded(
            r#"[{"filename":"File1.swift","sha":"blob","patch":"@@ -1 +1 @@\n-old\n+new"}]"#,
            size,
        );
        let attempt = reads.start_viewer(token, 2, &patch_input());
        assert_eq!(attempt.tag, PATCH_START);
        reads.reply(&attempt, &page);
        let revision = reads.0.next().unwrap().0;
        // The confirmation is a few fields, so it keeps the ordinary bound.
        assert_eq!(
            reads.send(7, revision.token, 200, &vec![b' '; ORDINARY + 1]),
            INVALID
        );
        reads.reply(
            &revision,
            format!(r#"{{"data":{{"repository":{{"pullRequest":{{{REVISION}}}}}}}}}"#).as_bytes(),
        );
        assert!(reads.terminal(token, 0) == page);
    }
}

#[test]
fn viewer_graphql_pages_load_up_to_their_limit_and_retry_after_an_overflow() {
    let pull =
        |fields: &str| format!(r#"{{"data":{{"repository":{{"pullRequest":{{{fields}}}}}}}}}"#);
    let page = r#"{"nodes":[],"pageInfo":{"hasNextPage":false}}"#;
    let checks = format!(
        r#""headRefOid":"{HEAD}","commits":{{"nodes":[{{"commit":{{"statusCheckRollup":null}}}}]}}"#
    );
    for (code, body, prefix) in [
        (1, catalog(), 0),
        (4, pull(&checks), 17),
        (6, pull(&format!(r#""timelineItems":{page}"#)), 0),
        (7, pull(&format!(r#""reviewThreads":{page}"#)), 0),
    ] {
        let reads = Reads::viewer();
        let failed = reads.start_viewer(2, code, &[0]);
        reads.overflow(&failed, LARGE);
        reads.terminal(2, 4);
        for (token, size) in [(3, ORDINARY + 1), (4, LARGE)] {
            let body = padded(&body, size);
            let attempt = reads.start_viewer(token, code, &[0]);
            assert_eq!(attempt.tag, LARGE_START);
            reads.reply(&attempt, &body);
            assert!(reads.terminal(token, 0)[prefix..] == body, "read {code}");
        }
    }
}

#[test]
fn single_object_viewer_reads_keep_the_ordinary_limit() {
    let reads = Reads::viewer();
    let lifecycle = reads.start_viewer(2, 10, &[]);
    assert_eq!(lifecycle.tag, 1);
    reads.overflow(&lifecycle, ORDINARY);
    reads.terminal(2, 4);
}

/// Dashboard details for `elsewhere/library#2`, whose head has `runs` workflow runs.
struct Details(Reads, Vec<u8>);

impl Details {
    fn new() -> Self {
        use gh_rust_github_core::dashboard::DashboardCategory;

        let reads = Reads::install(dashboard_details::INSTALL_FLAG | 3, 54321);
        let listing = dashboard_listing("elsewhere/library");
        assert_eq!(reads.send(11, 1, 0, &listing), OK);
        let page = reads.0.next().unwrap().0;
        reads.reply(&page, format!(r#"{{"data":{{"search":{{"issueCount":1,"pageInfo":{{"hasNextPage":false}},"nodes":[{{"__typename":"PullRequest","repository":{{"nameWithOwner":"elsewhere/library"}},"number":2,"title":"Fixture","url":"https://github.com/elsewhere/library/pull/2","isDraft":false,"updatedAt":"2026-10-10T00:00:00Z","headRefOid":"{HEAD}"}}]}}}}}}"#).as_bytes());
        reads.terminal(1, 0);
        let bridge = unsafe { &*reads.0.handle };
        let reference = bridge
            .dashboard
            .last_good(DashboardCategory::Observed)
            .unwrap()
            .rows[0]
            .reference
            .clone()
            .unwrap();
        let mut input = listing[..24].to_vec();
        input.extend(reference.incarnation.to_be_bytes());
        input.extend(reference.generation.account.0.to_be_bytes());
        input.extend(&listing[..24]);
        input.push(2);
        input.extend(reference.id.to_be_bytes());
        for value in ["elsewhere", "library"] {
            dashboard::text(&mut input, value).unwrap();
        }
        input.extend(2_i64.to_be_bytes());
        dashboard::text(&mut input, HEAD).unwrap();
        input.extend([4, 100]);
        Self(reads, input)
    }

    /// Answers the check and status listings for `runs` workflows and returns the run listing's attempt.
    fn start(&self, token: u64, runs: usize) -> Event {
        let reads = &self.0;
        assert_eq!(reads.send(dashboard_details::SUBMIT, token, 0, &self.1), OK);
        let (checks, statuses) = (reads.0.next().unwrap().0, reads.0.next().unwrap().0);
        let rows: Vec<_> = (1..=runs).map(|run| format!(
            r#"{{"name":"Check {run}","app":{{"slug":"github-actions"}},"status":"completed","conclusion":"failure","head_sha":"{HEAD}","details_url":"https://github.com/elsewhere/library/actions/runs/{run}"}}"#
        )).collect();
        reads.reply(
            &checks,
            &padded(
                &format!(
                    r#"{{"total_count":{runs},"check_runs":[{}]}}"#,
                    rows.join(",")
                ),
                ORDINARY + 1,
            ),
        );
        reads.reply(
            &statuses,
            format!(r#"{{"sha":"{HEAD}","total_count":0,"statuses":[]}}"#).as_bytes(),
        );
        reads.0.next().unwrap().0
    }
}

fn workflow_runs(count: usize, padding: usize) -> String {
    let rows: Vec<_> = (1..=count).map(|run| format!(
        r#"{{"id":{run},"name":"Workflow {run}","head_sha":"{HEAD}","status":"completed","conclusion":"failure","html_url":"https://github.com/elsewhere/library/actions/runs/{run}","repository":"{}"}}"#,
        "x".repeat(padding)
    )).collect();
    format!(r#"{{"workflow_runs":[{}]}}"#, rows.join(","))
}

fn jobs(run: usize, count: usize, steps: usize) -> String {
    let rows: Vec<_> = (1..=count).map(|job| {
        let id = run * 1000 + job;
        let steps: Vec<_> = (1..=steps).map(|step| format!(
            r#"{{"number":{step},"name":"Run step {step} of the synthetic matrix","status":"completed","conclusion":"success"}}"#
        )).collect();
        format!(
            r#"{{"id":{id},"name":"Job {job}","status":"completed","conclusion":"failure","html_url":"https://github.com/elsewhere/library/actions/runs/{run}/job/{id}","steps":[{}]}}"#,
            steps.join(",")
        )
    }).collect();
    format!(r#"{{"total_count":{count},"jobs":[{}]}}"#, rows.join(","))
}

#[test]
fn check_details_load_a_commit_with_many_runs_and_jobs() {
    let details = Details::new();
    let reads = &details.0;
    let failed = details.start(2, 100);
    reads.overflow(&failed, LARGE);
    reads.terminal(2, 4);

    // GitHub's run objects are about 14 KB each.
    let runs = workflow_runs(100, 13_700);
    assert!(runs.len() > ORDINARY);
    let listing = details.start(3, 100);
    reads.reply(&listing, runs.as_bytes());
    let mut attempts = VecDeque::new();
    let mut answered = 0;
    let bytes = loop {
        while let Some((event, bytes)) = reads.0.next() {
            attempts.push_back((event, bytes));
        }
        let (event, target) = attempts.pop_front().unwrap();
        if event.tag == 3 {
            assert_eq!((event.token, event.code), (3, 0));
            break target;
        }
        if event.code == 3 {
            reads.reply(
                &event,
                format!(
                    r#"{{"data":{{"repository":{{"pullRequest":{{"headRefOid":"{HEAD}"}}}}}}}}"#
                )
                .as_bytes(),
            );
            continue;
        }
        answered += 1;
        let run = String::from_utf8(target)
            .unwrap()
            .split('/')
            .nth(6)
            .unwrap()
            .parse()
            .unwrap();
        let page = jobs(run, 10, 5);
        reads.reply(
            &event,
            &padded(&page, if run == 1 { LARGE } else { ORDINARY + run }),
        );
    };
    assert_eq!(answered, 100);
    // The encoded result is larger than one ordinary response as well.
    assert!(bytes.len() > ORDINARY && bytes.len() <= LARGE);
    assert!(attempts.is_empty() && reads.0.next().is_none());
}
