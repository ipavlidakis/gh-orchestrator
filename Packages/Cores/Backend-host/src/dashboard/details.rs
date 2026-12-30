//! `RustBackendDashboardDetailsCodec`, in both directions.

use super::date;
use serde_json::{Map, Value, json};
use uuid::Uuid;

const INVALID: &str = "invalidMessage";
/// `GH_BRIDGE_MAX_DASHBOARD_INPUT`.
const MAX_INPUT: usize = 4 * 1024;

/// The bytes of one checks read of the issued `reference`, on the session's `generation`.
pub(crate) fn checks(
    generation: (Uuid, u64),
    reference: &Value,
    rollup: &str,
    limit: i64,
) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    bytes.extend(generation.0.as_bytes());
    bytes.extend(generation.1.to_be_bytes());
    bytes.extend(issued(reference)?);
    let rollups = ["missing", "withheld", "pending", "successful", "failed"];
    let verdict = rollups.iter().position(|name| *name == rollup);
    bytes.push(verdict.ok_or(INVALID)? as u8);
    bytes.push(limit.clamp(1, 100) as u8);
    match bytes.len() <= MAX_INPUT {
        true => Ok(bytes),
        false => Err("capacityExceeded"),
    }
}

/// A reference that a dashboard listing issued, as the bridge reads it.
pub(crate) fn issued(reference: &Value) -> Result<Vec<u8>, &'static str> {
    let text = |value: &Value| value.as_str().map(str::to_owned).ok_or(INVALID);
    let id = |value: &Value| Uuid::parse_str(&text(value)?).map_err(|_| INVALID);
    let mut bytes = Vec::new();
    let issued = &reference["generation"];
    bytes.extend(id(&reference["incarnation"])?.as_bytes());
    bytes.extend(id(&issued["account"])?.as_bytes());
    bytes.extend(id(&issued["configuration"])?.as_bytes());
    bytes.extend(issued["epoch"].as_u64().ok_or(INVALID)?.to_be_bytes());
    let category = ["authored", "reviewRequested", "observed"];
    let scope = reference["scope"]["dashboard"]["_0"].as_str();
    let scope = category.iter().position(|name| Some(*name) == scope);
    bytes.push(scope.ok_or(INVALID)? as u8);
    bytes.extend(id(&reference["id"])?.as_bytes());
    let append = |bytes: &mut Vec<u8>, value: String| {
        let count = u16::try_from(value.len()).map_err(|_| "capacityExceeded")?;
        bytes.extend(count.to_be_bytes());
        bytes.extend(value.as_bytes());
        Ok::<_, &str>(())
    };
    let address = &reference["address"];
    append(&mut bytes, text(&address["owner"])?)?;
    append(&mut bytes, text(&address["repository"])?)?;
    bytes.extend(address["number"].as_i64().ok_or(INVALID)?.to_be_bytes());
    append(&mut bytes, text(&reference["head"])?)?;
    Ok(bytes)
}

/// The `BackendXPCReadResult` of the checks that the bridge loaded.
pub(crate) fn checks_reply(bytes: &[u8]) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let runs = input.rows(run)?;
    let external = input.rows(check)?;
    let mut details = json!({"workflowRuns": runs, "externalChecks": external});
    if !input.0.is_empty() {
        details["isComplete"] = input.flag()?.into();
    }
    if !input.0.is_empty() {
        return Err(INVALID);
    }
    Ok(json!({"read": {"_0": {"dashboard": {"_0": {"checks": {"_0": details}}}}}}))
}

/// The `BackendXPCFailure` of a failed read.
pub(crate) fn checks_failure(reason: u64, bytes: &[u8]) -> Value {
    let detail = |name: &str| json!({"detail": {"_0": name}});
    let status = |status: u16| (300..=599).contains(&status).then_some(status);
    let failure = match (reason, bytes) {
        (0, []) => Some(detail("changedHead")),
        (1, []) => Some(detail("missingHead")),
        (2, []) => Some(detail("changedSession")),
        (3, &[a, b]) => status(u16::from_be_bytes([a, b]))
            .map(|status| json!({"requestStatus": {"_0": status}})),
        (4, _) if bytes.len() == 10 => {
            let mut input = Input(bytes);
            let run = input.i64().ok().filter(|run| *run > 0);
            let code = input.take().ok().map(u16::from_be_bytes);
            let code = code.filter(|code| *code == 0 || status(*code).is_some());
            run.zip(code).map(|(run, code)| {
                let mut jobs = json!({"runID": run});
                if code != 0 {
                    jobs["status"] = code.into();
                }
                json!({"workflowJobs": jobs})
            })
        }
        _ => None,
    };
    match failure {
        Some(failure) => json!({"backend": {"_0": {"dashboard": {"_0": failure}}}}),
        None => json!({"backend": {"_0": {INVALID: {}}}}),
    }
}

fn run(input: &mut Input<'_>) -> Result<Value, &'static str> {
    let mut run = Map::new();
    run.insert("id".into(), input.i64()?.into());
    input.text(&mut run, "name")?;
    input.text(&mut run, "status")?;
    input.optional_text(&mut run, "conclusion")?;
    input.link(&mut run)?;
    run.insert("jobs".into(), input.rows(job)?.into());
    Ok(run.into())
}

fn job(input: &mut Input<'_>) -> Result<Value, &'static str> {
    let mut job = Map::new();
    job.insert("id".into(), input.i64()?.into());
    input.text(&mut job, "name")?;
    input.text(&mut job, "status")?;
    input.optional_text(&mut job, "conclusion")?;
    input.optional_date(&mut job, "createdAt")?;
    input.optional_date(&mut job, "startedAt")?;
    input.optional_date(&mut job, "completedAt")?;
    input.link(&mut job)?;
    job.insert("steps".into(), input.rows(step)?.into());
    Ok(job.into())
}

fn step(input: &mut Input<'_>) -> Result<Value, &'static str> {
    let mut step = Map::new();
    step.insert("number".into(), input.i64()?.into());
    input.text(&mut step, "name")?;
    input.text(&mut step, "status")?;
    input.optional_text(&mut step, "conclusion")?;
    input.optional_date(&mut step, "startedAt")?;
    input.optional_date(&mut step, "completedAt")?;
    input.link(&mut step)?;
    Ok(step.into())
}

fn check(input: &mut Input<'_>) -> Result<Value, &'static str> {
    let mut check = Map::new();
    input.text(&mut check, "name")?;
    input.text(&mut check, "status")?;
    input.optional_text(&mut check, "conclusion")?;
    input.link(&mut check)?;
    input.optional_text(&mut check, "summary")?;
    if input.flag()? {
        let mut target = json!({"id": input.i64()?});
        if input.flag()? {
            target["runID"] = input.i64()?.into();
        }
        check.insert("actionsTarget".into(), json!({"job": target}));
    }
    Ok(check.into())
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn bytes(&mut self, count: usize) -> Result<&'a [u8], &'static str> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or(INVALID)?;
        self.0 = rest;
        Ok(taken)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], &'static str> {
        self.bytes(N)?.try_into().map_err(|_| INVALID)
    }

    fn i64(&mut self) -> Result<i64, &'static str> {
        self.take().map(i64::from_be_bytes)
    }

    fn flag(&mut self) -> Result<bool, &'static str> {
        match self.take()? {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(INVALID),
        }
    }

    fn string(&mut self) -> Result<&'a str, &'static str> {
        let count = u16::from_be_bytes(self.take()?);
        std::str::from_utf8(self.bytes(count.into())?).map_err(|_| INVALID)
    }

    fn text(&mut self, row: &mut Map<String, Value>, name: &str) -> Result<(), &'static str> {
        row.insert(name.into(), self.string()?.into());
        Ok(())
    }

    fn optional_text(
        &mut self,
        row: &mut Map<String, Value>,
        name: &str,
    ) -> Result<(), &'static str> {
        if self.flag()? {
            self.text(row, name)?;
        }
        Ok(())
    }

    /// The `detailsURL`, unless the host refused it. A step link is built from its job's.
    fn link(&mut self, row: &mut Map<String, Value>) -> Result<(), &'static str> {
        if self.flag()? {
            let url = self.string()?;
            if !url.is_empty() && !url.starts_with("#step:") {
                row.insert("detailsURL".into(), url.into());
            }
        }
        Ok(())
    }

    fn optional_date(
        &mut self,
        row: &mut Map<String, Value>,
        name: &str,
    ) -> Result<(), &'static str> {
        if self.flag()? {
            let seconds = self.i64()?;
            let nanos = u32::from_be_bytes(self.take()?);
            let unix = seconds as f64 + f64::from(nanos) / 1e9;
            row.insert(name.into(), date(unix));
        }
        Ok(())
    }

    fn rows(
        &mut self,
        row: fn(&mut Input<'a>) -> Result<Value, &'static str>,
    ) -> Result<Vec<Value>, &'static str> {
        let count = u32::from_be_bytes(self.take()?);
        (0..count).map(|_| row(self)).collect()
    }
}
