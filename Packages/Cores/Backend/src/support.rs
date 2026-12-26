use crate::dashboard::Diagnostic;

/// Formats up to 50 records from the newest-first diagnostics feed.
pub fn support_report(version: &str, history: &[Diagnostic]) -> String {
    use std::fmt::Write as _;

    let version = if version.len() <= 24
        && (1..=3).contains(&version.split('.').count())
        && version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        version
    } else {
        "Unknown"
    };
    let mut report = format!(
        "GHOrchestrator diagnostics\nApp version: {version}\nPlatform: {} ({})\n\nRecent GitHub requests (newest first)\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    if history.is_empty() {
        report.push_str("No requests recorded.\n");
    }
    for record in history.iter().take(50) {
        let operation = match record.operation.as_deref() {
            Some("setPullRequestFileViewed" | "PRFileViewed") => "Set file viewed",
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::RateLimit;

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
        let report = support_report("0.9.5", std::slice::from_ref(&diagnostic));
        assert!(report.contains("Other File diff | HTTP 403 | Request error"));
        assert!(!report.contains("private-"));
        let report = support_report("0.9.5\nprivate-version", &vec![diagnostic; 51]);
        assert!(report.contains("App version: Unknown\n"));
        assert!(!report.contains("private-"));
        assert_eq!(report.matches("HTTP 403").count(), 50);
    }
}
