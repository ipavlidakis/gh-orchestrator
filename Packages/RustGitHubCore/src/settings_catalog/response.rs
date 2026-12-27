//! Bounded decoding for repository and Actions Settings replies.

use super::{
    CatalogCollation, CatalogError, CatalogPage, CatalogPageKind, CatalogProgress,
    CatalogRequestId, Job, SettingsCatalog, Workflow,
};
use crate::json::{self, Value, swift_integer};
use crate::reads::{ReadError, ReadScope};
use crate::settings_insights::jobs::{CheckRuns, RawJob, RestJobPage};
use crate::settings_insights::runs::{InsightsReadError, RawRun, RunPage};
use std::collections::BTreeMap;
use std::time::SystemTime;

/// Mechanical platform conversions for fields that used Foundation in Swift.
pub trait FieldConversions {
    /// Interpret the wire string as `.withInternetDateTime` with fractional
    /// seconds first, then without fractional seconds. Return the actual instant.
    fn date(&self, value: &str) -> Option<SystemTime>;

    /// Decode the same string as Foundation's `URL` and return its normalized
    /// representation. Display URLs may include relative references.
    fn url(&self, value: &str) -> Option<String>;
}

#[derive(Debug, Eq, PartialEq)]
pub enum ResponseError {
    Json(json::Error),
    InvalidField(&'static str),
    /// Nonblank GitHub GraphQL error messages, in response order.
    Rejected(Vec<String>),
    Admission(InsightsReadError),
}

/// Decode one Settings response with the caller's decoded byte budget.
/// HTTP, throttle and cancellation failures stay with the read coordinator.
pub struct ResponseDecoder<'a> {
    maximum_bytes: usize,
    fields: &'a dyn FieldConversions,
}

impl<'a> ResponseDecoder<'a> {
    pub fn new(maximum_bytes: usize, fields: &'a dyn FieldConversions) -> Self {
        Self {
            maximum_bytes,
            fields,
        }
    }

    pub fn catalog(
        &self,
        kind: CatalogPageKind,
        payload: &[u8],
    ) -> Result<CatalogPage, ResponseError> {
        let value = self.parse(payload)?;
        match kind {
            CatalogPageKind::Repositories => {
                let rows = array(&value, "repositories")?
                    .iter()
                    .map(|row| object(row, "repository")?.required("full_name", string))
                    .collect::<Result<_, _>>()?;
                Ok(CatalogPage::Repositories(rows))
            }
            CatalogPageKind::Repository => Ok(CatalogPage::Repository(
                object(&value, "repository")?.required("full_name", string)?,
            )),
            CatalogPageKind::Workflows => {
                let rows = object(&value, "response")?
                    .array("workflows")?
                    .iter()
                    .map(|row| {
                        let row = object(row, "workflow")?;
                        Ok(Workflow {
                            id: row.required("id", swift_integer)?,
                            name: row.required("name", string)?,
                            path: row.required("path", string)?,
                            state: row.required("state", string)?,
                            html_url: self.url(row, "html_url")?,
                            badge_url: self.url(row, "badge_url")?,
                        })
                    })
                    .collect::<Result<_, _>>()?;
                Ok(CatalogPage::Workflows(rows))
            }
            CatalogPageKind::Runs => {
                let (_, rows) = self.workflow_runs(&value)?;
                Ok(CatalogPage::Runs(
                    rows.into_iter().map(|row| row.id).collect(),
                ))
            }
            CatalogPageKind::Jobs => {
                let (total_count, rows) = self.workflow_jobs(&value)?;
                let jobs = rows
                    .into_iter()
                    .map(|(id, job)| Job { id, name: job.name })
                    .collect();
                Ok(CatalogPage::Jobs { total_count, jobs })
            }
        }
    }

    pub fn runs(&self, payload: &[u8]) -> Result<RunPage, ResponseError> {
        let (total_count, runs) = self.workflow_runs(&self.parse(payload)?)?;
        Ok(RunPage { total_count, runs })
    }

    pub fn rest_jobs(&self, payload: &[u8]) -> Result<RestJobPage, ResponseError> {
        let (total_count, rows) = self.workflow_jobs(&self.parse(payload)?)?;
        Ok(RestJobPage {
            total_count,
            jobs: rows.into_iter().map(|(_, job)| job).collect(),
        })
    }

    /// Keep GraphQL positions and null entries intact for cache eligibility and
    /// cardinality validation by the issuing job batch.
    pub fn check_runs(&self, payload: &[u8]) -> Result<Vec<Option<CheckRuns>>, ResponseError> {
        let value = self.parse(payload)?;
        let envelope = object(&value, "response")?;
        let mut messages = Vec::new();
        for error in envelope
            .optional("errors", Value::as_array)?
            .unwrap_or_default()
        {
            let message = object(error, "error")?
                .required("message", Value::as_str)?
                .trim();
            if !message.is_empty() {
                messages.push(message.into());
            }
        }
        if !messages.is_empty() {
            return Err(ResponseError::Rejected(messages));
        }
        envelope
            .required("data", Value::as_object)
            .map(Fields)?
            .array("nodes")?
            .iter()
            .map(|node| self.check_run_connection(node))
            .collect()
    }

    fn parse(&self, payload: &[u8]) -> Result<Value, ResponseError> {
        json::parse(payload, self.maximum_bytes).map_err(ResponseError::Json)
    }

    fn date(
        &self,
        fields: Fields<'_>,
        name: &'static str,
    ) -> Result<Option<SystemTime>, ResponseError> {
        fields.optional(name, |value| self.fields.date(value.as_str()?))
    }

    fn url(&self, fields: Fields<'_>, name: &'static str) -> Result<Option<String>, ResponseError> {
        fields.optional(name, |value| self.fields.url(value.as_str()?))
    }

    fn workflow_runs(&self, value: &Value) -> Result<(Option<i64>, Vec<RawRun>), ResponseError> {
        let response = object(value, "response")?;
        let total_count = response.optional("total_count", swift_integer)?;
        let runs = response
            .array("workflow_runs")?
            .iter()
            .map(|value| {
                let row = object(value, "workflow_run")?;
                // Validate projected-away fields too, as the Swift DTO decodes them.
                row.optional("name", Value::as_str)?;
                self.url(row, "html_url")?;
                Ok(RawRun {
                    id: row.required("id", swift_integer)?,
                    node_id: row.optional("node_id", string)?,
                    status: row.optional("status", string)?.unwrap_or_default(),
                    conclusion: row.optional("conclusion", string)?,
                    updated_at: self.date(row, "updated_at")?,
                    run_started_at: self.date(row, "run_started_at")?,
                    created_at: self.date(row, "created_at")?,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok((total_count, runs))
    }

    fn workflow_jobs(
        &self,
        value: &Value,
    ) -> Result<(Option<i64>, Vec<(i64, RawJob)>), ResponseError> {
        let response = object(value, "response")?;
        let total_count = response.optional("total_count", swift_integer)?;
        let jobs = response
            .array("jobs")?
            .iter()
            .map(|value| {
                let row = object(value, "job")?;
                self.url(row, "html_url")?;
                self.date(row, "created_at")?;
                for step in row.optional("steps", Value::as_array)?.unwrap_or_default() {
                    let step = object(step, "step")?;
                    step.required("number", swift_integer)?;
                    step.required("name", Value::as_str)?;
                    step.required("status", Value::as_str)?;
                    step.optional("conclusion", Value::as_str)?;
                    self.date(step, "started_at")?;
                    self.date(step, "completed_at")?;
                }
                let id = row.required("id", swift_integer)?;
                let job = self.job(row, "started_at", "completed_at")?;
                Ok((id, job))
            })
            .collect::<Result<_, _>>()?;
        Ok((total_count, jobs))
    }

    fn check_run_connection(&self, value: &Value) -> Result<Option<CheckRuns>, ResponseError> {
        if value.is_null() {
            return Ok(None);
        }
        let node = object(value, "node")?;
        let Some(suite) = node.optional("checkSuite", Value::as_object)?.map(Fields) else {
            return Ok(None);
        };
        let Some(checks) = suite.optional("checkRuns", Value::as_object)?.map(Fields) else {
            return Ok(None);
        };
        let nodes = checks
            .optional("nodes", Value::as_array)?
            .map(|nodes| {
                nodes
                    .iter()
                    .map(|value| {
                        if value.is_null() {
                            Ok(None)
                        } else {
                            self.job(object(value, "checkRun")?, "startedAt", "completedAt")
                                .map(Some)
                        }
                    })
                    .collect::<Result<_, _>>()
            })
            .transpose()?;
        Ok(Some(CheckRuns {
            total_count: checks.optional("totalCount", swift_integer)?,
            nodes,
        }))
    }

    fn job(
        &self,
        row: Fields<'_>,
        started: &'static str,
        completed: &'static str,
    ) -> Result<RawJob, ResponseError> {
        Ok(RawJob {
            name: row.required("name", string)?,
            status: row.required("status", string)?,
            conclusion: row.optional("conclusion", string)?,
            started_at: self.date(row, started)?,
            completed_at: self.date(row, completed)?,
        })
    }
}

impl SettingsCatalog {
    /// Decode a coordinator reply only while its scope and catalog page are
    /// pending. Transport errors stay typed and never enter the JSON decoder.
    pub fn complete_raw(
        &mut self,
        scope: ReadScope,
        id: CatalogRequestId,
        response: Result<&[u8], ReadError>,
        decoder: &ResponseDecoder<'_>,
        collation: &impl CatalogCollation,
    ) -> CatalogProgress {
        if !self.awaits(scope, id) {
            return CatalogProgress::Ignored;
        }
        let response = response.map_err(CatalogError::Read).and_then(|bytes| {
            decoder
                .catalog(id.step.page_kind(), bytes)
                .map_err(|_| CatalogError::InvalidResponse)
        });
        self.complete(scope, id, response, collation)
    }
}

#[derive(Clone, Copy)]
struct Fields<'a>(&'a BTreeMap<String, Value>);

impl<'a> Fields<'a> {
    fn required<T>(
        self,
        name: &'static str,
        decode: impl FnOnce(&'a Value) -> Option<T>,
    ) -> Result<T, ResponseError> {
        self.0
            .get(name)
            .and_then(decode)
            .ok_or(ResponseError::InvalidField(name))
    }

    fn optional<T>(
        self,
        name: &'static str,
        decode: impl FnOnce(&'a Value) -> Option<T>,
    ) -> Result<Option<T>, ResponseError> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => decode(value)
                .map(Some)
                .ok_or(ResponseError::InvalidField(name)),
        }
    }

    fn array(self, name: &'static str) -> Result<&'a [Value], ResponseError> {
        self.required(name, Value::as_array)
    }
}

fn object<'a>(value: &'a Value, name: &'static str) -> Result<Fields<'a>, ResponseError> {
    value
        .as_object()
        .map(Fields)
        .ok_or(ResponseError::InvalidField(name))
}

fn array<'a>(value: &'a Value, name: &'static str) -> Result<&'a [Value], ResponseError> {
    value.as_array().ok_or(ResponseError::InvalidField(name))
}

fn string(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}
