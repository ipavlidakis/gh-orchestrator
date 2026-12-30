use crate::support::viewed_rejection_message;
use serde_json::Value;
use uuid::Uuid;

pub enum WriteFailure {
    Uncertain,
    InvalidReceipt,
    Rejected { message: String, stale_diff: bool },
}

pub fn write_failure(value: Option<&Value>, id: Uuid) -> WriteFailure {
    let Some(backend) = value.and_then(|failure| failure.pointer("/backend/_0")) else {
        return WriteFailure::Uncertain;
    };
    if let Some(command) = backend.pointer("/uncertain/command") {
        let receipt = command.as_str().and_then(|uuid| Uuid::parse_str(uuid).ok());
        return if receipt == Some(id) {
            WriteFailure::Uncertain
        } else {
            WriteFailure::InvalidReceipt
        };
    }
    let viewer = backend.pointer("/viewer/_0").unwrap_or(&Value::Null);
    let github = viewer.pointer("/gitHub/_0").unwrap_or(&Value::Null);
    let (message, stale_diff) = if viewer.get("diffRevisionChanged").is_some()
        || viewer.pointer("/reviewRejected/_0/staleRevision").is_some()
    {
        (
            "The base or head commit changed on GitHub. Review the current diff.",
            true,
        )
    } else if let Some(graphql) = viewer.get("fileViewedGraphQL") {
        let Some(message) = viewed_rejection_message(graphql) else {
            return WriteFailure::Uncertain;
        };
        (message, false)
    } else if let Some(scope) = super::metadata::MissingScope::from_viewer(viewer) {
        (scope.message(), false)
    } else if backend.get("signedOut").is_some()
        || github.get("missingSession").is_some()
        || github.pointer("/httpStatus/_0").and_then(Value::as_u64) == Some(401)
    {
        (
            "Connect GitHub CLI in Settings → GitHub and reopen this pull request.",
            false,
        )
    } else if let Some(message) = viewer
        .pointer("/actionRejected/_0")
        .and_then(action_rejection)
    {
        (message, false)
    } else if backend.get("denied").is_some()
        || viewer.get("actionRejected").is_some()
        || github.pointer("/httpStatus/_0").and_then(Value::as_u64) == Some(403)
    {
        (
            "GitHub denied this change. Check your permissions, then press Command-R.",
            false,
        )
    } else if backend.get("expiredReference").is_some()
        || backend.get("staleReference").is_some()
        || backend.get("staleGeneration").is_some()
    {
        (
            "This pull request changed. Press Command-R before you try again.",
            false,
        )
    } else if github.pointer("/httpStatus/_0").and_then(Value::as_u64) == Some(404) {
        (
            "GitHub could not find this pull request or file. Check your repository access, then press Command-R.",
            false,
        )
    } else if github.get("transportUnavailable").is_some() {
        (
            "Could not reach GitHub. Check your connection and try again.",
            false,
        )
    } else if github.get("invalidResponse").is_some() {
        (
            "GitHub returned an unreadable response. Press Command-R and try again.",
            false,
        )
    } else if backend.get("throttled").is_some() || github.get("throttled").is_some() {
        (
            "GitHub is limiting requests. Wait before trying again.",
            false,
        )
    } else if viewer.get("reviewRejected").is_some()
        || viewer.get("gitHub").is_some()
        || backend.get("invalidMessage").is_some()
        || backend.get("capacityExceeded").is_some()
    {
        (
            "GitHub rejected the change. Press Command-R and try again.",
            false,
        )
    } else {
        return WriteFailure::Uncertain;
    };
    WriteFailure::Rejected {
        message: crate::with_refresh_key(message, cfg!(target_os = "macos")),
        stale_diff,
    }
}

fn action_rejection(reason: &Value) -> Option<&'static str> {
    [
        (
            "unavailableComment",
            "GitHub no longer lets you change this comment. Press Command-R to load the current comments.",
        ),
        (
            "staleLifecycle",
            "The pull request state changed on GitHub. Press Command-R and try again.",
        ),
        (
            "unavailableLifecycle",
            "GitHub does not let you change this pull request. Check your permissions, then press Command-R.",
        ),
        (
            "staleMetadata",
            "This value changed on GitHub. Press Command-R and choose again.",
        ),
        (
            "unavailableMetadata",
            "GitHub does not let you make this change. Check your permissions, then press Command-R.",
        ),
        (
            "refusedMerge",
            "Nothing was sent. The pull request changed on GitHub or merging is no longer allowed. Press Command-R and try again.",
        ),
    ]
    .into_iter()
    .find_map(|(reason_name, message)| reason.get(reason_name).map(|_| message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn viewed_failures_distinguish_http_and_graphql_outcomes() {
        let id = Uuid::new_v4();
        for (viewer, expected) in [
            (
                json!({"gitHub":{"_0":{"httpStatus":{"_0":401}}}}),
                "Connect GitHub CLI",
            ),
            (json!({"gitHub":{"_0":{"httpStatus":{"_0":403}}}}), "denied"),
            (
                json!({"gitHub":{"_0":{"transportUnavailable":{}}}}),
                "connection",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"preflight","reason":"accessDenied"}}),
                "permissions",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"preflight","reason":"rejected"}}),
                "verify the current diff",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"mutation","reason":"samlRequired"}}),
                "SAML single sign-on",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"mutation","reason":"ipNotAllowed"}}),
                "IP allow list",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"mutation","reason":"fromANewerHelper"}}),
                "denied access while changing Viewed",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"mutation","reason":"targetUnavailable"}}),
                "could not find",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"mutation","reason":"rejected"}}),
                "rejected the Viewed change",
            ),
            (
                json!({"actionRejected":{"_0":{"unavailableComment":{}}}}),
                "change this comment",
            ),
            (
                json!({"actionRejected":{"_0":{"staleLifecycle":{}}}}),
                "state changed",
            ),
            (
                json!({"actionRejected":{"_0":{"unavailableLifecycle":{}}}}),
                "permissions",
            ),
            (
                json!({"actionRejected":{"_0":{"refusedMerge":{}}}}),
                "Nothing was sent",
            ),
            (
                json!({"actionRejected":{"_0":{"emptyComment":{}}}}),
                "denied",
            ),
            (
                json!({"actionRejected":{"_0":{"staleMetadata":{}}}}),
                "value changed",
            ),
            (
                json!({"actionRejected":{"_0":{"unavailableMetadata":{}}}}),
                "permissions",
            ),
            (
                json!({"scopeMissing":{"_0":"project"}}),
                "gh auth refresh -s project",
            ),
        ] {
            let failure = json!({"backend":{"_0":{"viewer":{"_0":viewer}}}});
            assert!(matches!(
                write_failure(Some(&failure), id),
                WriteFailure::Rejected { message, stale_diff: false } if message.contains(expected)
            ));
        }
    }

    #[test]
    fn only_the_mac_names_command_r() {
        let text = "Press Command-R and try again.";
        assert_eq!(crate::with_refresh_key(text, true), text);
        assert_eq!(
            crate::with_refresh_key(text, false),
            "Press Ctrl+R and try again."
        );
        let denied = json!({"backend":{"_0":{"denied":{}}}});
        let WriteFailure::Rejected { message, .. } = write_failure(Some(&denied), Uuid::new_v4())
        else {
            panic!("a denial is a rejection");
        };
        let end = format!("then press {}.", crate::REFRESH_KEY);
        assert!(message.ends_with(&end), "{message}");
    }

    #[test]
    fn typed_uncertainty_is_fenced_to_the_original_command() {
        let id = Uuid::new_v4();
        let failure = json!({"backend":{"_0":{"uncertain":{"command":id}}}});
        assert!(matches!(
            write_failure(Some(&failure), id),
            WriteFailure::Uncertain
        ));
        assert!(matches!(
            write_failure(Some(&failure), Uuid::new_v4()),
            WriteFailure::InvalidReceipt
        ));
        assert!(matches!(write_failure(None, id), WriteFailure::Uncertain));
    }

    #[test]
    fn stale_diff_rejection_requests_revalidation_and_keeps_the_draft() {
        let id = Uuid::new_v4();
        for failure in [
            json!({"diffRevisionChanged":{}}),
            json!({"reviewRejected":{"_0":{"staleRevision":{}}}}),
        ] {
            let response = json!({"backend":{"_0":{"viewer":{"_0":failure}}}});
            assert!(matches!(
                write_failure(Some(&response), id),
                WriteFailure::Rejected {
                    stale_diff: true,
                    ..
                }
            ));
        }
        let denied = json!({"backend":{"_0":{"denied":{}}}});
        assert!(matches!(
            write_failure(Some(&denied), id),
            WriteFailure::Rejected {
                stale_diff: false,
                ..
            }
        ));
    }
}
