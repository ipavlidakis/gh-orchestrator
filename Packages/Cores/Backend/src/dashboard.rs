use gh_models::dashboard::{
    BackendFailure, CheckTally, CheckVerdict, DashboardReference, DashboardRow, DashboardSnapshot,
    DashboardWarning, Mergeability, PullRequestAddress, PullRequestLabel, QuotaBucket,
    ReviewVerdict,
};
use gh_settings::Repository;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

// The ABI uses Swift's Codable layout and Foundation's reference date.
pub fn milliseconds(reference_seconds: f64) -> i64 {
    ((reference_seconds + 978_307_200.) * 1_000.).round() as i64
}

#[derive(Deserialize, PartialEq, Eq)]
pub struct Address {
    owner: String,
    repository: String,
    number: u64,
}

impl Address {
    fn portable(self) -> Option<PullRequestAddress> {
        Some(PullRequestAddress {
            repository: Repository::new(&self.owner, &self.repository)?,
            number: self.number,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    address: Address,
    title: String,
    url: String,
    author: Option<String>,
    is_draft: bool,
    created_at: Option<f64>,
    updated_at: Option<f64>,
    review: Review,
    mergeability: Merge,
    checks: Verdict,
    tally: Option<Tally>,
    #[serde(default)]
    comments: u32,
    #[serde(default)]
    labels: Vec<Label>,
}

#[derive(Deserialize)]
struct Tally {
    passed: u32,
    total: u32,
}

#[derive(Deserialize)]
struct Label {
    name: String,
    color: u32,
}

impl Row {
    fn portable(self, handles: &[Reference]) -> Option<DashboardRow> {
        let reference = handles
            .iter()
            .find(|reference| reference.address == self.address)
            .map(|reference| DashboardReference(reference.handle.into_bytes()));
        Some(DashboardRow {
            address: self.address.portable()?,
            title: self.title,
            url: self.url,
            author: self.author,
            is_draft: self.is_draft,
            created_at_ms: self.created_at.map(milliseconds),
            updated_at_ms: self.updated_at.map(milliseconds),
            review: self.review.into(),
            mergeability: self.mergeability.into(),
            verdict: self.checks.into(),
            tally: self.tally.map(|tally| CheckTally {
                passed: tally.passed,
                total: tally.total,
            }),
            comments: self.comments,
            labels: self
                .labels
                .into_iter()
                .map(|label| PullRequestLabel {
                    name: label.name,
                    color: label.color,
                })
                .collect(),
            reference,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", remote = "ReviewVerdict")]
enum ReviewWire {
    None,
    Required,
    Approved,
    ChangesRequested,
}

#[derive(Deserialize)]
struct Review(#[serde(with = "ReviewWire")] ReviewVerdict);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", remote = "Mergeability")]
enum MergeWire {
    Conflicting,
    Mergeable,
    Unknown,
}

#[derive(Deserialize)]
struct Merge(#[serde(with = "MergeWire")] Mergeability);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", remote = "CheckVerdict")]
enum VerdictWire {
    Pending,
    #[serde(rename = "successful")]
    Passed,
    Failed,
    Missing,
    Withheld,
}

#[derive(Deserialize)]
struct Verdict(#[serde(with = "VerdictWire")] CheckVerdict);

impl From<Review> for ReviewVerdict {
    fn from(value: Review) -> Self {
        value.0
    }
}
impl From<Merge> for Mergeability {
    fn from(value: Merge) -> Self {
        value.0
    }
}
impl From<Verdict> for CheckVerdict {
    fn from(value: Verdict) -> Self {
        value.0
    }
}

#[derive(Deserialize)]
pub struct Reference {
    address: Address,
    handle: Uuid,
}

#[derive(Deserialize)]
pub struct Warning {
    address: Option<Address>,
    message: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Snapshot {
    SignedOut {},
    Empty {},
    Loading {
        #[serde(rename = "lastGood")]
        last_good: Vec<Row>,
    },
    Ready {
        _0: Vec<Row>,
    },
    Partial {
        _0: Vec<Row>,
        warnings: Vec<Warning>,
    },
    Stale {
        #[serde(rename = "lastGood")]
        last_good: Vec<Row>,
        reason: Value,
    },
    Throttled {
        #[serde(rename = "lastGood")]
        last_good: Vec<Row>,
        throttle: Throttle,
    },
}

impl Snapshot {
    pub fn portable(self, handles: &[Reference]) -> Option<DashboardSnapshot> {
        let rows = |source: Vec<Row>| {
            source
                .into_iter()
                .filter_map(|row| row.portable(handles))
                .collect()
        };
        Some(match self {
            Self::SignedOut {} => return None,
            Self::Empty {} => DashboardSnapshot::Ready {
                rows: vec![],
                warnings: vec![],
            },
            Self::Loading { last_good } => DashboardSnapshot::Loading {
                last_good: rows(last_good),
            },
            Self::Ready { _0 } => DashboardSnapshot::Ready {
                rows: rows(_0),
                warnings: vec![],
            },
            Self::Partial { _0, warnings } => DashboardSnapshot::Ready {
                rows: rows(_0),
                warnings: warnings
                    .into_iter()
                    .map(|warning| DashboardWarning {
                        address: warning.address.and_then(Address::portable),
                        message: warning
                            .message
                            .unwrap_or_else(|| "GitHub withheld some pull request details.".into()),
                    })
                    .collect(),
            },
            Self::Stale { last_good, reason } => DashboardSnapshot::Stale {
                last_good: rows(last_good),
                failure: backend_failure(&reason),
            },
            Self::Throttled {
                last_good,
                throttle,
            } => DashboardSnapshot::Stale {
                last_good: rows(last_good),
                failure: throttle.failure(),
            },
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Throttle {
    bucket: Bucket,
    retry_at: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Bucket {
    Rest,
    #[serde(rename = "graphQL")]
    GraphQl,
    Secondary,
}

impl Throttle {
    fn failure(self) -> BackendFailure {
        BackendFailure::RateLimited {
            bucket: match self.bucket {
                Bucket::Rest => QuotaBucket::Rest,
                Bucket::GraphQl => QuotaBucket::GraphQl,
                Bucket::Secondary => QuotaBucket::Secondary,
            },
            retry_at_ms: self.retry_at.map(milliseconds),
        }
    }
}

pub fn failure(value: &Value) -> BackendFailure {
    if let Some(backend) = value.pointer("/backend/_0") {
        return backend_failure(backend);
    }
    match tag(value) {
        "incompatibleHelper" | "connectionRejected" => BackendFailure::Incompatible,
        "sessionExpired" | "invalidSavedSession" => BackendFailure::AuthenticationRequired,
        _ => BackendFailure::Unavailable,
    }
}

fn backend_failure(value: &Value) -> BackendFailure {
    match tag(value) {
        "incompatibleVersion" => BackendFailure::Incompatible,
        "signedOut" => BackendFailure::AuthenticationRequired,
        "cancelled" => BackendFailure::Cancelled,
        "denied" => BackendFailure::AccessDenied,
        "expiredReference" | "staleReference" | "missingHead" | "staleGeneration" => {
            BackendFailure::StaleReference
        }
        "throttled" => serde_json::from_value::<Throttle>(value["throttled"]["_0"].clone())
            .map_or(BackendFailure::Unavailable, Throttle::failure),
        "responseTooLarge" => BackendFailure::Request {
            status: None,
            message: "The GitHub response exceeded the size limit.".into(),
        },
        "settings" => crate::settings::failure(&value["settings"]["_0"]),
        "viewer" => crate::viewer::read_failure(&value["viewer"]["_0"]),
        "dashboard" => {
            let failure = &value["dashboard"]["_0"];
            let status = failure
                .pointer("/requestStatus/_0")
                .or_else(|| failure.pointer("/workflowJobs/status"))
                .and_then(Value::as_u64)
                .and_then(|code| u16::try_from(code).ok());
            if failure.get("detail").is_some() {
                BackendFailure::StaleReference
            } else {
                BackendFailure::Request {
                    status,
                    message: "GitHub could not load pull request data.".into(),
                }
            }
        }
        _ => BackendFailure::Unavailable,
    }
}

pub fn tag(value: &Value) -> &str {
    value
        .as_object()
        .and_then(|object| object.keys().next())
        .map_or("", String::as_str)
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub id: String,
    pub method: String,
    pub endpoint: String,
    pub status: Option<u16>,
    pub operation: Option<String>,
    pub error_message: Option<String>,
    pub rate_limit: Option<RateLimit>,
}

#[derive(Clone, Deserialize)]
pub struct RateLimit {
    pub remaining: u32,
    pub resource: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_partial_dashboard_projects_opaque_handles_and_foundation_dates() {
        let address = json!({"owner": "example", "repository": "repo", "number": 42});
        let native_row = json!({
            "address": address, "title": "Synthetic pull request", "isDraft": false,
            "createdAt": 3.25, "url": "https://github.com/example/repo/pull/42",
            "checks": "successful", "tally": {"passed": 16, "total": 18}, "comments": 4,
            "labels": [{"name": "bug", "color": 14109258}], "review": "approved", "mergeability": "mergeable"
        });
        let handles = serde_json::from_value::<Vec<Reference>>(json!([
            {"address": address, "handle": "00010203-0405-0607-0809-0A0B0C0D0E0F"}
        ]))
        .unwrap();
        let snapshot = serde_json::from_value::<Snapshot>(json!({"partial": {
            "_0": [native_row], "warnings": [{"address": address, "message": "A check was withheld"}]
        }})).unwrap().portable(&handles);
        let Some(DashboardSnapshot::Ready { rows, warnings }) = snapshot else {
            panic!("expected a usable partial dashboard");
        };
        assert_eq!(
            rows[0].reference,
            Some(DashboardReference([
                0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
            ]))
        );
        assert_eq!(rows[0].created_at_ms, Some(978_307_203_250));
        assert_eq!(rows[0].verdict, CheckVerdict::Passed);
        let tally = rows[0].tally.unwrap();
        assert_eq!((tally.passed, tally.total, rows[0].comments), (16, 18, 4));
        assert_eq!(rows[0].labels[0].name, "bug");
        assert_eq!(warnings[0].address.as_ref(), Some(&rows[0].address));
    }
}
