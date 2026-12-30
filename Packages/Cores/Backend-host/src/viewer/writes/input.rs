//! The bytes of the bridge input.
use super::{INPUT_LIMIT, INVALID, REFERENCE};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Output(pub(super) Vec<u8>);

impl Output {
    pub(super) fn text(&mut self, value: &Value) -> Result<(), &'static str> {
        let text = value.as_str().ok_or(INVALID)?;
        let length = u32::try_from(text.len()).map_err(|_| "capacityExceeded")?;
        self.0.extend(length.to_be_bytes());
        self.0.extend(text.as_bytes());
        Ok(())
    }

    pub(super) fn texts(&mut self, values: &Value) -> Result<(), &'static str> {
        let values = values.as_array().ok_or(INVALID)?;
        self.count(values.len())?;
        values.iter().try_for_each(|value| self.text(value))
    }

    /// A flag, then the text if there is one.
    pub(super) fn optional(&mut self, value: &Value) -> Result<(), &'static str> {
        self.0.push(u8::from(!value.is_null()));
        match value.is_null() {
            true => Ok(()),
            false => self.text(value),
        }
    }

    /// The place of a name in the bridge's order, as one byte.
    pub(super) fn position(&mut self, names: &[&str], value: &Value) -> Result<(), &'static str> {
        let index = names.iter().position(|name| value == name);
        self.0.push(index.ok_or(INVALID)? as u8);
        Ok(())
    }

    pub(super) fn flag(&mut self, value: &Value) -> Result<(), &'static str> {
        self.0.push(u8::from(value.as_bool().ok_or(INVALID)?));
        Ok(())
    }

    pub(super) fn count(&mut self, count: usize) -> Result<(), &'static str> {
        let count = u32::try_from(count).map_err(|_| "capacityExceeded")?;
        self.0.extend(count.to_be_bytes());
        Ok(())
    }

    pub(super) fn selection(&mut self, selection: &Value) -> Result<(), &'static str> {
        self.text(&selection["path"])?;
        for name in ["start", "end"] {
            self.0
                .extend(selection[name].as_i64().ok_or(INVALID)?.to_be_bytes());
        }
        for name in ["startSide", "endSide"] {
            self.0.push(match selection[name].as_str() {
                Some("LEFT") => 0,
                Some("RIGHT") => 1,
                _ => return Err(INVALID),
            });
        }
        Ok(())
    }

    pub(super) fn revision(&mut self, revision: &Value) -> Result<(), &'static str> {
        for name in ["id", "baseRefOid", "headRefOid"] {
            self.text(&revision[name])?;
        }
        Ok(())
    }

    /// A Foundation date, as Unix seconds and nanoseconds.
    pub(super) fn date(&mut self, value: &Value) -> Result<(), &'static str> {
        let time = value.as_f64().ok_or(INVALID)? + REFERENCE;
        let mut seconds = time.floor();
        let mut nanos = ((time - seconds) * 1e9).round();
        if nanos >= 1e9 {
            (seconds, nanos) = (seconds + 1., 0.);
        }
        if !(i64::MIN as f64..i64::MAX as f64).contains(&seconds) {
            return Err(INVALID);
        }
        self.0.extend((seconds as i64).to_be_bytes());
        self.0.extend((nanos as u32).to_be_bytes());
        Ok(())
    }

    pub(super) fn bounded(self) -> Result<Vec<u8>, &'static str> {
        (self.0.len() <= INPUT_LIMIT)
            .then_some(self.0)
            .ok_or("capacityExceeded")
    }
}
