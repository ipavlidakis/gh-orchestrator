use gh_rust_github_core::settings_catalog::driver::{SettingsOperation, SettingsResult};
use gh_rust_github_core::settings_catalog::{CatalogOperation, CatalogResult, Repository};
use gh_rust_github_core::settings_insights::{DateInterval, Metrics};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const VERSION: u8 = 1;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum InputError {
    Malformed,
    Repository,
}

pub(super) fn decode(bytes: &[u8]) -> Result<SettingsOperation, InputError> {
    let mut input = Input(bytes);
    if input.byte()? != VERSION {
        return Err(InputError::Malformed);
    }
    let operation = match input.byte()? {
        0 => SettingsOperation::Catalog(CatalogOperation::Repositories),
        1 => SettingsOperation::Catalog(CatalogOperation::Workflows(input.repository()?)),
        2 => SettingsOperation::Catalog(CatalogOperation::JobNames {
            repository: input.repository()?,
            workflow_id: i64::from_be_bytes(input.read()?),
        }),
        3 => SettingsOperation::Insights {
            repository: input.repository()?,
            workflow_id: i64::from_be_bytes(input.read()?),
            job_name: match input.byte()? {
                0 => None,
                1 => Some(input.text()?.to_owned()),
                _ => return Err(InputError::Malformed),
            },
            interval: DateInterval {
                start: input.instant()?,
                end: input.instant()?,
            },
        },
        4 => {
            SettingsOperation::Catalog(CatalogOperation::CompatibilityRepositories { after: None })
        }
        5 => SettingsOperation::Catalog(CatalogOperation::CompatibilityRepositories {
            after: Some(String::new()),
        }),
        6 => SettingsOperation::Catalog(CatalogOperation::Repository(input.repository()?)),
        _ => return Err(InputError::Malformed),
    };
    if !input.0.is_empty() {
        return Err(InputError::Malformed);
    }
    Ok(operation)
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn read<const N: usize>(&mut self) -> Result<[u8; N], InputError> {
        let (bytes, rest) = self.0.split_at_checked(N).ok_or(InputError::Malformed)?;
        self.0 = rest;
        Ok(bytes.try_into().unwrap())
    }

    fn byte(&mut self) -> Result<u8, InputError> {
        Ok(self.read::<1>()?[0])
    }

    fn text(&mut self) -> Result<&'a str, InputError> {
        let length = usize::from(u16::from_be_bytes(self.read()?));
        let (bytes, rest) = self
            .0
            .split_at_checked(length)
            .ok_or(InputError::Malformed)?;
        self.0 = rest;
        std::str::from_utf8(bytes).map_err(|_| InputError::Malformed)
    }

    fn repository(&mut self) -> Result<Repository, InputError> {
        Repository::parse(self.text()?).map_err(|_| InputError::Repository)
    }

    fn instant(&mut self) -> Result<SystemTime, InputError> {
        let seconds = i64::from_be_bytes(self.read()?);
        let nanos = u32::from_be_bytes(self.read()?);
        instant(seconds, nanos).ok_or(InputError::Malformed)
    }
}

pub(super) fn instant(seconds: i64, nanos: u32) -> Option<SystemTime> {
    if nanos >= 1_000_000_000 {
        return None;
    }
    let whole = Duration::from_secs(seconds.unsigned_abs());
    let time = if seconds < 0 {
        UNIX_EPOCH.checked_sub(whole)?
    } else {
        UNIX_EPOCH.checked_add(whole)?
    };
    time.checked_add(Duration::from_nanos(u64::from(nanos)))
}

fn time_parts(time: SystemTime) -> Option<(i64, u32)> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => Some((
            i64::try_from(duration.as_secs()).ok()?,
            duration.subsec_nanos(),
        )),
        Err(error) => {
            let duration = error.duration();
            let nanos = duration.subsec_nanos();
            let seconds = -i128::from(duration.as_secs()) - i128::from(nanos != 0);
            Some((
                i64::try_from(seconds).ok()?,
                if nanos == 0 { 0 } else { 1_000_000_000 - nanos },
            ))
        }
    }
}

pub(super) fn time_bytes(time: SystemTime) -> Option<[u8; 12]> {
    let (seconds, nanos) = time_parts(time)?;
    let mut bytes = [0; 12];
    bytes[..8].copy_from_slice(&seconds.to_be_bytes());
    bytes[8..].copy_from_slice(&nanos.to_be_bytes());
    Some(bytes)
}

pub(super) fn encode(result: SettingsResult, maximum: usize) -> Option<Vec<u8>> {
    let mut output = Output {
        bytes: Vec::new(),
        maximum,
    };
    output.append(&[VERSION])?;
    match result {
        SettingsResult::Catalog(CatalogResult::Repositories(rows)) => {
            output.collection(0, rows.len())?;
            for row in rows {
                output.text(row.full_name())?;
            }
        }
        SettingsResult::Catalog(CatalogResult::Repository(repository)) => {
            output.collection(4, 1)?;
            output.text(repository.full_name())?;
        }
        SettingsResult::Catalog(CatalogResult::Workflows(rows)) => {
            output.collection(1, rows.len())?;
            for row in rows {
                output.append(&row.id.to_be_bytes())?;
                output.text(&row.name)?;
                output.text(&row.path)?;
                output.text(&row.state)?;
                output.optional_text(row.html_url.as_deref())?;
                output.optional_text(row.badge_url.as_deref())?;
            }
        }
        SettingsResult::Catalog(CatalogResult::JobNames(rows)) => {
            output.collection(2, rows.len())?;
            for row in rows {
                output.text(&row)?;
            }
        }
        SettingsResult::Insights(report) => {
            output.collection(3, report.data_points.len())?;
            output.append(&time_bytes(report.date_interval.start)?)?;
            output.append(&time_bytes(report.date_interval.end)?)?;
            output.append(&[
                u8::from(report.result_caps.workflow_runs),
                u8::from(report.result_caps.jobs),
            ])?;
            output.metrics(report.summary)?;
            for point in report.data_points {
                output.append(&time_bytes(point.day_start)?)?;
                output.metrics(point.metrics)?;
            }
        }
    }
    Some(output.bytes)
}

struct Output {
    bytes: Vec<u8>,
    maximum: usize,
}

impl Output {
    fn append(&mut self, bytes: &[u8]) -> Option<()> {
        if bytes.len() > self.maximum - self.bytes.len() {
            return None;
        }
        self.bytes.extend_from_slice(bytes);
        Some(())
    }

    fn number(&mut self, value: usize) -> Option<()> {
        self.append(&u32::try_from(value).ok()?.to_be_bytes())
    }

    fn collection(&mut self, kind: u8, count: usize) -> Option<()> {
        self.append(&[kind])?;
        self.number(count)
    }

    fn text(&mut self, value: &str) -> Option<()> {
        self.append(&u16::try_from(value.len()).ok()?.to_be_bytes())?;
        self.append(value.as_bytes())
    }

    fn optional_text(&mut self, value: Option<&str>) -> Option<()> {
        self.append(&[u8::from(value.is_some())])?;
        if let Some(value) = value {
            self.text(value)?;
        }
        Some(())
    }

    fn metrics(&mut self, value: Metrics) -> Option<()> {
        self.number(value.success_count)?;
        self.number(value.failure_count)?;
        self.append(&[u8::from(value.average_duration_seconds.is_some())])?;
        if let Some(seconds) = value.average_duration_seconds {
            self.append(&seconds.to_be_bytes())?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_versions_shapes_and_trailing_bytes() {
        for bytes in [
            &[][..],
            &[2, 0],
            &[1, 0, 0],
            &[1, 42],
            &[1, 1, 0, 1, 0xff],
            &[1, 2, 0, 3, b'a', b'/', b'b'],
        ] {
            assert!(matches!(decode(bytes), Err(InputError::Malformed)));
        }
        assert!(matches!(
            decode(&[1, 1, 0, 1, b'a']),
            Err(InputError::Repository)
        ));
        assert!(matches!(
            decode(&[1, 4]),
            Ok(SettingsOperation::Catalog(
                CatalogOperation::CompatibilityRepositories { after: None }
            ))
        ));
    }

    #[test]
    fn timestamps_keep_signed_seconds_and_normalized_fraction() {
        // Windows `SystemTime` counts in 100 ns steps, so each fraction is a multiple of 100.
        for (seconds, nanos) in [(0, 0), (-1, 750_000_000), (1_776_254_400, 123_456_700)] {
            let original = instant(seconds, nanos).unwrap();
            let bytes = time_bytes(original).unwrap();
            assert_eq!(Input(&bytes).instant().unwrap(), original);
            assert_eq!(time_parts(original), Some((seconds, nanos)));
        }
        assert_eq!(instant(0, 1_000_000_000), None);
    }

    #[test]
    fn output_is_typed_and_bounded_before_publication() {
        let result =
            || SettingsResult::Catalog(CatalogResult::JobNames(vec!["CI".into(), "É".into()]));
        let bytes = [1, 2, 0, 0, 0, 2, 0, 2, b'C', b'I', 0, 2, 0xc3, 0x89];
        assert_eq!(encode(result(), bytes.len()).unwrap(), bytes);
        assert_eq!(encode(result(), bytes.len() - 1), None);
    }
}
