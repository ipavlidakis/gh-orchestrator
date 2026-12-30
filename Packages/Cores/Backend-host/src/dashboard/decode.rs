//! `RustBackendSchedulerCodec` and `RustBackendDashboardCodec`, the bridge-to-host direction.

use serde_json::{Map, Value, json};
use uuid::Uuid;

/// Seconds from 1970 to Foundation's reference date.
const REFERENCE: f64 = 978_307_200.;
const INVALID: &str = "invalidMessage";
const BUCKETS: [&str; 3] = ["rest", "graphQL", "secondary"];

/// What the references and the relative instants of one checkpoint depend on.
pub(crate) struct Context<'a> {
    pub incarnation: Uuid,
    /// The `BackendXPCGeneration` of the checkpoint.
    pub generation: &'a Value,
    pub category: &'a str,
    pub monotonic_ms: u64,
    pub unix_ms: u64,
}

pub(crate) struct Listing {
    /// A `BackendXPCDashboardSnapshot`.
    pub snapshot: Value,
    pub refreshed_at: Option<Value>,
}

/// The revision, and the listing when it is not the one that the host asked about.
pub(crate) fn decode(
    bytes: &[u8],
    context: &Context<'_>,
) -> Result<(u64, Option<Listing>), &'static str> {
    let mut input = Input(bytes);
    let revision = input.u64()?;
    if input.0.is_empty() {
        return Ok((revision, None));
    }
    let status = input.byte()?;
    let denied = status == 2 && input.u16()? == 403;
    let throttle = if status == 3 {
        let bucket = *BUCKETS.get(usize::from(input.byte()?)).ok_or(INVALID)?;
        let remaining = input.u64()?.saturating_sub(context.monotonic_ms);
        let retry_at = date(context.unix_ms.saturating_add(remaining) as f64 / 1_000.);
        Some(json!({"bucket": bucket, "retryAt": retry_at}))
    } else {
        None
    };
    let completed = input.u64()?;
    let refreshed_at = context
        .monotonic_ms
        .checked_sub(completed)
        .map(|age| date(context.unix_ms.saturating_sub(age) as f64 / 1_000.));
    let (rows, warnings) = listing(&mut input, context)?;
    let snapshot = match (status, throttle) {
        (0, _) => json!({"loading": {"lastGood": rows}}),
        (1, _) if !warnings.is_empty() => json!({"partial": {"_0": rows, "warnings": warnings}}),
        (1, _) if rows.is_empty() => json!({"empty": {}}),
        (1, _) => json!({"ready": {"_0": rows}}),
        (2, _) => {
            let reason = if denied { "denied" } else { "unavailable" };
            json!({"stale": {"lastGood": rows, "reason": {reason: {}}}})
        }
        (3, Some(throttle)) => json!({"throttled": {"lastGood": rows, "throttle": throttle}}),
        _ => return Err(INVALID),
    };
    Ok((
        revision,
        Some(Listing {
            snapshot,
            refreshed_at,
        }),
    ))
}

/// The bridge cursor of one delivery: incarnation, account, configuration, epoch and revision.
const CURSOR: usize = 64;
const TRIGGERS: [&str; 6] = [
    "approval",
    "changesRequested",
    "pullRequestCreated",
    "newUnresolvedReviewComment",
    "workflowRunCompleted",
    "workflowJobCompleted",
];

/// The cursor to ask after next, and the notices of one delivery. A batch holds only some of
/// them, so the cursor is that of the last one and not of the newest.
pub(crate) fn notices(bytes: &[u8]) -> Result<(Vec<u8>, Vec<Value>), &'static str> {
    let mut input = Input(bytes);
    let mut after = input.bytes(CURSOR)?;
    let mut notices = Vec::new();
    match input.byte()? {
        0 => after = input.bytes(CURSOR)?,
        1 => {
            for _ in 0..input.byte()? {
                after = input.bytes(CURSOR)?;
                notices.push(notice(&mut input, &after[CURSOR - 8..])?);
            }
        }
        _ => return Err(INVALID),
    }
    if !input.0.is_empty() {
        return Err(INVALID);
    }
    Ok((after.to_vec(), notices))
}

fn notice(input: &mut Input<'_>, revision: &[u8]) -> Result<Value, &'static str> {
    let revision = u64::from_be_bytes(revision.try_into().map_err(|_| INVALID)?);
    input.u64()?; // When it was seen.
    let code = usize::from(input.byte()?);
    let mut notice = Map::new();
    notice.insert("revision".into(), revision.into());
    notice.insert(
        "trigger".into(),
        (*TRIGGERS.get(code).ok_or(INVALID)?).into(),
    );
    notice.insert("repository".into(), input.text()?.into());
    notice.insert("number".into(), (input.u64()? as i64).into());
    notice.insert("title".into(), input.text()?.into());
    input.text()?; // The pull request, which the target is part of or replaces.
    notice.insert("url".into(), input.text()?.into());
    insert(&mut notice, "author", input.optional()?.map(Value::from));
    if code == 3 {
        notice.insert("commentAuthor".into(), input.text()?.into());
        let count = u32::from_be_bytes(input.take()?);
        let count = usize::try_from(count).map_err(|_| INVALID)?;
        let body = std::str::from_utf8(input.bytes(count)?).map_err(|_| INVALID)?;
        notice.insert("commentBody".into(), body.into());
        input.text()?; // The file.
    } else if code >= 4 {
        input.u64()?; // The run.
        input.u64()?; // The attempt.
        input.text()?; // The workflow.
        insert(
            &mut notice,
            "conclusion",
            input.optional()?.map(Value::from),
        );
        if code == 5 {
            input.u64()?; // The job.
            notice.insert("job".into(), input.text()?.into());
            insert(
                &mut notice,
                "jobConclusion",
                input.optional()?.map(Value::from),
            );
        }
    }
    Ok(notice.into())
}

fn listing(
    input: &mut Input<'_>,
    context: &Context<'_>,
) -> Result<(Vec<Value>, Vec<Value>), &'static str> {
    let rows = input.u16()?;
    let warnings = input.u16()?;
    if rows > 1_000 {
        return Err(INVALID);
    }
    let rows = (0..rows)
        .map(|_| row(input, context))
        .collect::<Result<_, _>>()?;
    let warnings = (0..warnings)
        .map(|_| {
            let mut warning = Map::new();
            warning.insert("page".into(), input.u16()?.into());
            warning.insert("index".into(), (input.u64()? as i64).into());
            let field = input.choice(&[None, Some("head"), Some("checks")])?;
            insert(&mut warning, "field", field.map(Value::from));
            let address = input.flag()?.then(|| input.address()).transpose()?;
            insert(&mut warning, "address", address);
            warning.insert("message".into(), input.text()?.into());
            Ok(warning.into())
        })
        .collect::<Result<_, &str>>()?;
    if !input.0.is_empty() {
        return Err(INVALID);
    }
    Ok((rows, warnings))
}

fn row(input: &mut Input<'_>, context: &Context<'_>) -> Result<Value, &'static str> {
    let mut row = Map::new();
    let address = input.address()?;
    row.insert("address".into(), address.clone());
    row.insert("title".into(), input.text()?.into());
    let author = input.optional()?.map(Value::from);
    insert(&mut row, "author", author);
    let url = crate::platform::url(input.text()?).ok_or(INVALID)?;
    row.insert("url".into(), url.into());
    row.insert("isDraft".into(), input.flag()?.into());
    let created = input.optional()?.map(timestamp).transpose()?;
    insert(&mut row, "createdAt", created);
    row.insert("updatedAt".into(), timestamp(input.text()?)?);
    let review = input.choice(&["none", "required", "approved", "changesRequested"])?;
    row.insert("review".into(), review.into());
    let mergeability = input.choice(&["unknown", "mergeable", "conflicting"])?;
    row.insert("mergeability".into(), mergeability.into());
    let checks = input.choice(&["missing", "withheld", "pending", "successful", "failed"])?;
    row.insert("checks".into(), checks.into());
    if input.flag()? {
        let tally = json!({"passed": input.u64()?, "total": input.u64()?});
        row.insert("tally".into(), tally);
    }
    row.insert("comments".into(), input.u64()?.into());
    let labels = (0..input.byte()?)
        .map(|_| {
            let name = input.text()?;
            let color = u32::from_be_bytes(input.take()?);
            Ok(json!({"name": name, "color": color}))
        })
        .collect::<Result<Vec<Value>, &str>>()?;
    row.insert("labels".into(), labels.into());
    if input.flag()? {
        let id = Uuid::from_bytes(input.take()?);
        let reference = json!({
            "incarnation": context.incarnation, "generation": context.generation,
            "scope": {"dashboard": {"_0": context.category}},
            "id": id, "address": address, "head": input.text()?,
        });
        row.insert("reference".into(), reference);
    }
    Ok(row.into())
}

/// Swift leaves out an absent optional.
fn insert(object: &mut Map<String, Value>, name: &str, value: Option<Value>) {
    if let Some(value) = value {
        object.insert(name.into(), value);
    }
}

/// Foundation's default `Date`: seconds from its reference date, whole numbers without a fraction.
pub(crate) fn date(unix_seconds: f64) -> Value {
    let seconds = unix_seconds - REFERENCE;
    if seconds.fract() == 0. {
        Value::from(seconds as i64)
    } else {
        Value::from(seconds)
    }
}

/// An RFC 3339 instant, as `ISO8601DateFormatter` reads GitHub's.
fn timestamp(text: &str) -> Result<Value, &'static str> {
    parse(text).map(date).ok_or(INVALID)
}

pub(crate) fn parse(text: &str) -> Option<f64> {
    let number = |range: std::ops::Range<usize>| {
        let digits = text.get(range)?;
        let all = digits.bytes().all(|byte| byte.is_ascii_digit());
        all.then(|| digits.parse::<i64>().ok())?
    };
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if separators
        .iter()
        .any(|&(at, byte)| text.as_bytes().get(at) != Some(&byte))
    {
        return None;
    }
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    // Foundation counts the years before 1583 in the Julian calendar.
    if year < 1583
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 24
        || minute > 59
    {
        return None;
    }
    // `ISO8601DateFormatter` rolls a day past the end of the month, and hour 24, into the next.
    if second > 59 {
        return None;
    }
    let mut rest = text.get(19..)?;
    let mut fraction = 0.;
    if let Some(after) = rest.strip_prefix('.') {
        let end = after
            .find(|c: char| !c.is_ascii_digit())
            .filter(|&end| end > 0)?;
        fraction = format!("0.{}", &after[..end]).parse().ok()?;
        rest = &after[end..];
    }
    let offset = match rest.as_bytes() {
        [b'Z'] => 0,
        [sign @ (b'+' | b'-'), ..] if rest.len() == 6 && rest.as_bytes()[3] == b':' => {
            let hours: i64 = rest.get(1..3)?.parse().ok()?;
            let minutes: i64 = rest.get(4..6)?.parse().ok()?;
            // Past these, `ISO8601DateFormatter` does not subtract what is written.
            if hours > 23 || minutes > 59 {
                return None;
            }
            (hours * 3_600 + minutes * 60) * if *sign == b'+' { 1 } else { -1 }
        }
        _ => return None,
    };
    // Days from 1970-01-01, with years that start in March.
    let year = if month <= 2 { year - 1 } else { year };
    let of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = year.div_euclid(400) * 146_097 + of_era * 365 + of_era / 4 - of_era / 100
        + day_of_year
        - 719_468;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset;
    Some(seconds as f64 + fraction)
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

    fn byte(&mut self) -> Result<u8, &'static str> {
        Ok(self.take::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, &'static str> {
        self.take().map(u16::from_be_bytes)
    }

    fn u64(&mut self) -> Result<u64, &'static str> {
        self.take().map(u64::from_be_bytes)
    }

    fn choice<T: Copy>(&mut self, values: &[T]) -> Result<T, &'static str> {
        let index = usize::from(self.byte()?);
        values.get(index).copied().ok_or(INVALID)
    }

    fn flag(&mut self) -> Result<bool, &'static str> {
        self.choice(&[false, true])
    }

    fn text(&mut self) -> Result<&'a str, &'static str> {
        let count = self.u16()?;
        std::str::from_utf8(self.bytes(count.into())?).map_err(|_| INVALID)
    }

    fn optional(&mut self) -> Result<Option<&'a str>, &'static str> {
        self.flag()?.then(|| self.text()).transpose()
    }

    fn address(&mut self) -> Result<Value, &'static str> {
        let owner = self.text()?;
        let repository = self.text()?;
        let number = self.u64()? as i64;
        if number <= 0 {
            return Err(INVALID);
        }
        Ok(json!({"owner": owner, "repository": repository, "number": number}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_instants_become_foundation_dates() {
        let unix = |text| parse(text).unwrap();
        assert_eq!(unix("1970-01-01T00:00:00Z"), 0.);
        assert_eq!(unix("2001-01-01T00:00:00Z"), REFERENCE);
        assert_eq!(unix("2024-02-29T23:59:59Z"), 1_709_251_199.);
        assert_eq!(unix("2024-03-01T00:00:00.250+01:30"), 1_709_245_800.25);
        assert_eq!(timestamp("2001-01-01T00:00:07Z"), Ok(json!(7)));
        for bad in [
            "",
            "2024-03-01",
            "2024-13-01T00:00:00Z",
            "2024-03-01T00:00:00",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
