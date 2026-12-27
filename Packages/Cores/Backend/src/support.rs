mod viewed;

use crate::dashboard::Diagnostic;
use std::{collections::VecDeque, fmt::Write as _, time::Instant};
pub(crate) use viewed::viewed_rejection_message;
pub use viewed::{Cause, ViewedEvent};

const EVENT_LIMIT: usize = 100;

/// A report-local sequence number, independent of any Viewer, file or command ID.
#[derive(Clone, Copy)]
pub struct ViewedAction(u64);

struct AppEvent {
    elapsed_ms: u128,
    action: ViewedAction,
    event: ViewedEvent,
}

/// Retains only structured events for the running app session.
pub struct AppTimeline {
    started: Instant,
    next_action: u64,
    events: VecDeque<AppEvent>,
}

impl Default for AppTimeline {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            next_action: 0,
            events: VecDeque::with_capacity(EVENT_LIMIT),
        }
    }
}

impl AppTimeline {
    pub fn begin(&mut self, event: ViewedEvent) -> ViewedAction {
        self.next_action += 1;
        let action = ViewedAction(self.next_action);
        self.record(action, event);
        action
    }

    pub fn record(&mut self, action: ViewedAction, event: ViewedEvent) {
        if self.events.len() == EVENT_LIMIT {
            self.events.pop_front();
        }
        self.events.push_back(AppEvent {
            elapsed_ms: self.started.elapsed().as_millis(),
            action,
            event,
        });
    }
}

/// Formats the current app session timeline and up to 50 recent request records.
pub fn support_report(
    version: &str,
    build: &str,
    timeline: &AppTimeline,
    history: &[Diagnostic],
) -> String {
    let version = numeric_version(version);
    let build = numeric_version(build);
    let mut report = format!(
        "GHOrchestrator diagnostics\nApp version: {version}\nApp build: {build}\nPlatform: {} ({})\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    report.push_str(
        "\nRecent app events (current app session, oldest first; ms since app startup)\n",
    );
    if timeline.events.is_empty() {
        report.push_str("No app events recorded.\n");
    }
    for event in &timeline.events {
        let _ = writeln!(
            report,
            "+{} ms | Pull Request Viewer / Viewed action {} | {}",
            event.elapsed_ms, event.action.0, event.event,
        );
    }
    report.push_str("\nRecent GitHub requests (newest first)\n");

    if history.is_empty() {
        report.push_str("No requests recorded.\n");
    }
    for record in history.iter().take(50) {
        let operation = match record.operation.as_deref() {
            Some("setPullRequestFileViewed" | "PRFileViewed") => "Set file viewed",
            Some("pullRequestDiffWritePreflight") => "Check diff revision",
            Some("PRViewer") => "Pull request lookup",
            _ if record.endpoint.ends_with("/graphql") => "GraphQL request",
            _ if record.endpoint.ends_with("/files") => "File diff",
            _ => "GitHub API request",
        };
        let method = match record.method.as_str() {
            "GET" => "GET",
            "POST" => "POST",
            "PATCH" => "PATCH",
            "PUT" => "PUT",
            "DELETE" => "DELETE",
            _ => "Other",
        };
        let outcome = match record.error_message.as_deref() {
            Some("GitHub GraphQL request failed.") => "GraphQL error",
            Some("GitHub returned an invalid GraphQL response.") => "Invalid GraphQL response",
            Some("GitHub transport failed.") => "Transport error",
            Some("GitHub response exceeded the size limit.") => "Response size limit",
            Some(_) => "Request error",
            None if record
                .status
                .is_some_and(|code| (400..=599).contains(&code)) =>
            {
                "HTTP error"
            }
            None => "No error recorded",
        };
        let status = record
            .status
            .filter(|code| (100..=599).contains(code))
            .map_or_else(|| "No HTTP response".into(), |code| format!("HTTP {code}"));
        let _ = writeln!(report, "{method} {operation} | {status} | {outcome}");
    }
    report
}

fn numeric_version(value: &str) -> &str {
    if value.len() <= 24
        && (1..=3).contains(&value.split('.').count())
        && value
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        value
    } else {
        "Unknown"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::RateLimit;
    use gh_models::dashboard::BackendFailure;
    use serde_json::json;
    use uuid::Uuid;

    #[test]
    fn support_report_omits_raw_request_details() {
        let diagnostic = Diagnostic {
            id: "private-id".into(),
            method: "private-method".into(),
            endpoint: "private-host/repos/private-repository/files".into(),
            status: Some(403),
            operation: Some("private-operation".into()),
            error_message: Some("private-response-body".into()),
            rate_limit: Some(RateLimit {
                remaining: 0,
                resource: "private-resource".into(),
            }),
        };
        let timeline = AppTimeline::default();
        let report = support_report("0.9.5", "75", &timeline, std::slice::from_ref(&diagnostic));
        assert!(report.contains("Other File diff | HTTP 403 | Request error"));
        assert!(!report.contains("private-"));
        let report = support_report(
            "0.9.5\nprivate-version",
            "75\nprivate-build",
            &timeline,
            &vec![diagnostic; 51],
        );
        assert!(report.contains("App version: Unknown\n"));
        assert!(report.contains("App build: Unknown\n"));
        assert!(!report.contains("private-"));
        assert_eq!(report.matches("HTTP 403").count(), 50);
    }

    #[test]
    fn viewed_timeline_keeps_typed_outcomes_in_order_and_discards_private_details() {
        let id = Uuid::new_v4();
        let event = |viewer| {
            ViewedEvent::from_write_failure(&json!({"backend":{"_0":{"viewer":{"_0":viewer}}}}), id)
                .unwrap()
        };
        let mut timeline = AppTimeline::default();
        let preflight = timeline.begin(ViewedEvent::Admitted);
        timeline.record(preflight, ViewedEvent::HelperAccepted);
        timeline.record(
            preflight,
            event(json!({"fileViewedGraphQL":{
                "stage":"preflight", "reason":"accessDenied", "message":"SENSITIVE_TOKEN"
            }})),
        );
        let mutation = timeline.begin(ViewedEvent::Admitted);
        timeline.record(mutation, ViewedEvent::HelperAccepted);
        timeline.record(
            mutation,
            event(json!({"fileViewedGraphQL":{
                "stage":"mutation", "reason":"rejected", "path":"/SENSITIVE_PATH"
            }})),
        );
        let ambiguous = timeline.begin(ViewedEvent::Admitted);
        let uncertain = json!({"backend":{"_0":{"uncertain":{
            "command":id, "viewedPost":{"transport":{}}, "url":"https://SENSITIVE_HOST"
        }}}});
        timeline.record(
            ambiguous,
            ViewedEvent::from_write_failure(&uncertain, id).unwrap(),
        );
        timeline.record(ambiguous, ViewedEvent::Checking);
        timeline.record(
            ambiguous,
            ViewedEvent::from_check_failure(&BackendFailure::Request {
                status: Some(503),
                message: "SENSITIVE_REPO - SENSITIVE_PR - SENSITIVE_DEVICE_CODE".into(),
            }),
        );
        let retry = timeline.begin(ViewedEvent::RetryingCheck);
        timeline.record(retry, ViewedEvent::CheckMatched);
        let report = support_report("0.9.6", "76", &timeline, &[]);
        let lines: Vec<_> = report
            .lines()
            .filter_map(|line| line.split_once(" ms | Pull Request Viewer / Viewed action "))
            .collect();
        assert_eq!(
            lines
                .iter()
                .map(|(_, outcome)| *outcome)
                .collect::<Vec<_>>(),
            [
                "1 | Viewer admitted change",
                "1 | Change queued for signed helper",
                "1 | Preflight rejected | GraphQL access denied",
                "2 | Viewer admitted change",
                "2 | Change queued for signed helper",
                "2 | Mutation rejected after POST started | GraphQL rejected",
                "3 | Viewer admitted change",
                "3 | Outcome unconfirmed after POST started | Transport failure",
                "3 | Checking Viewed status after unconfirmed change",
                "3 | Viewed confirmation read failed | HTTP 503",
                "4 | Viewer admitted read-only retry of Viewed status",
                "4 | Viewed confirmation read matched requested state",
            ]
        );
        let times = lines
            .iter()
            .map(|(time, _)| time[1..].parse::<u128>().unwrap());
        assert!(times.is_sorted());
        assert!(!report.contains("SENSITIVE_"));
        assert!(!report.contains(&id.to_string()));
    }

    #[test]
    fn viewed_timeline_exports_the_denial_reason_code_and_safe_request_id_only() {
        let id = Uuid::new_v4();
        let line = |reason: &str, code: &str, request: &str| {
            let failure = json!({"backend":{"_0":{"viewer":{"_0":{"fileViewedGraphQL":{
                "stage":"mutation", "reason":reason, "code":code, "requestID":request,
                "message":"the `SENSITIVE_ORG` organization", "path":"SENSITIVE_PATH"
            }}}}}});
            let event = ViewedEvent::from_write_failure(&failure, id).unwrap();
            assert_eq!(event.needs_oauth_approval(), reason == "oauthAppRestricted");
            assert_eq!(
                event
                    .github_cli_message()
                    .is_some_and(|text| text.contains("gh auth refresh")),
                reason == "samlRequired"
            );
            let mut timeline = AppTimeline::default();
            timeline.begin(event);
            let report = support_report("0.9.6", "76", &timeline, &[]);
            assert!(!report.contains("SENSITIVE_"));
            let line = report
                .lines()
                .find(|line| line.contains("Viewed action"))
                .unwrap();
            line.rsplit_once("POST started | ").unwrap().1.to_owned()
        };
        let request = "C0DE:1A2B:3C4D5E:6F7A8B:65A1B2C3";
        for (reason, code, label) in [
            (
                "oauthAppRestricted",
                "forbidden",
                "GraphQL OAuth app access restricted | Code FORBIDDEN",
            ),
            (
                "samlRequired",
                "unauthorized",
                "GraphQL SAML single sign-on required | Code UNAUTHORIZED",
            ),
            (
                "ipNotAllowed",
                "forbidden",
                "GraphQL IP address not allowed | Code FORBIDDEN",
            ),
            (
                "accessDenied",
                "insufficientScopes",
                "GraphQL access denied | Code INSUFFICIENT_SCOPES",
            ),
        ] {
            assert_eq!(
                line(reason, code, request),
                format!("{label} | GitHub request {request}")
            );
        }
        for unsafe_id in ["", "SENSITIVE_TOKEN", "C0DE\nSENSITIVE_", &"A".repeat(65)] {
            assert_eq!(
                line("SENSITIVE_REASON", "SENSITIVE_CODE", unsafe_id),
                "GraphQL access denied"
            );
        }
    }

    #[test]
    fn viewed_history_keeps_only_the_most_recent_events() {
        let mut timeline = AppTimeline::default();
        for _ in 0..=EVENT_LIMIT {
            timeline.begin(ViewedEvent::Ignored);
        }
        let report = support_report("0.9.6", "76", &timeline, &[]);
        assert_eq!(
            report.matches("Viewer did not admit action").count(),
            EVENT_LIMIT
        );
        assert!(!report.contains("Viewed action 1 |"));
        assert!(report.contains("Viewed action 101 |"));
    }
}
