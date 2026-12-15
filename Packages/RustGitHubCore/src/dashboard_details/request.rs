use super::{DetailEndpoints, Route};
use crate::dashboard::DashboardReference;
use crate::json::append_json_string;
use crate::reads::{ReadKind, ReadRequest};
use std::fmt::Write;

impl DetailEndpoints {
    pub(super) fn request(&self, reference: &DashboardReference, route: Route) -> ReadRequest {
        let address = &reference.address;
        match route {
            Route::CheckRuns(limit) => {
                self.commit_read(reference, "check-runs", "dashboardCheckRuns", limit)
            }
            Route::Statuses(limit) => {
                self.commit_read(reference, "status", "dashboardCommitStatuses", limit)
            }
            _ => {
                let (operation, fields) = match route {
                    Route::Comments(threads, comments) => (
                        "dashboardReviewComments",
                        format!(
                            "headRefOid {}",
                            include_str!("comments.graphql")
                                .trim_end()
                                .replace("{threads}", &threads.to_string())
                                .replace("{comments}", &comments.to_string())
                        ),
                    ),
                    Route::Fallback(limit) => (
                        "dashboardChecksFallback",
                        format!(
                            "headRefOid statusCheckRollup {{ {} }}",
                            include_str!("checks.graphql")
                                .trim_end()
                                .replace("{limit}", &limit.to_string())
                        ),
                    ),
                    Route::Confirm => ("dashboardConfirmHead", String::from("headRefOid")),
                    _ => unreachable!(),
                };
                let query = format!(
                    "query PRViewer($owner: String!, $name: String!, $number: Int!) {{\n  repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ {fields} }} }}\n}}"
                );
                let mut body = String::from("{\"query\":");
                append_json_string(&mut body, &query);
                body.push_str(",\"variables\":{\"name\":");
                append_json_string(&mut body, &address.repository);
                write!(body, ",\"number\":{},\"owner\":", address.number).unwrap();
                append_json_string(&mut body, &address.owner);
                body.push_str("}}");
                ReadRequest::new(
                    self.graphql_origin.clone(),
                    &self.graphql_target,
                    operation,
                    ReadKind::GraphQl,
                    Some(body.into_bytes()),
                )
                .with_header("Accept", "application/json")
                .with_header("Content-Type", "application/json")
            }
        }
    }

    fn commit_read(
        &self,
        reference: &DashboardReference,
        resource: &str,
        operation: &str,
        limit: usize,
    ) -> ReadRequest {
        let base = self.rest_base_path.trim_end_matches('/');
        let address = &reference.address;
        let target = format!(
            "{base}/repos/{}/{}/commits/{}/{resource}?per_page={limit}",
            address.owner, address.repository, reference.head
        );
        ReadRequest::new(
            self.rest_origin.clone(),
            target,
            operation,
            ReadKind::Rest,
            None,
        )
        .with_header("Accept", "application/json")
    }
}
