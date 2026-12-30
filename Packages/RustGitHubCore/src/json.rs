//! Bounded decoding for raw JSON responses. Errors contain no response text.

use std::collections::BTreeMap;
use std::fmt::Write;

const MAX_DEPTH: usize = 64;

#[derive(PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

impl Value {
    pub fn as_object(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Self::Object(object) => Some(object),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Self> {
        self.as_object()?.get(key)
    }

    pub fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(array) => Some(array),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Accept an integer JSON lexeme in the signed 64-bit range.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(value) => value.parse().ok(),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
}

// Swift JSONDecoder accepts JSON numbers with an integral decimal value,
// including 1.0 and 1e0. Keep significant digits from the exact decoded lexeme.
pub(crate) fn swift_integer(value: &Value) -> Option<i64> {
    if let Some(integer) = value.as_i64() {
        return Some(integer);
    }
    let Value::Number(raw) = value else {
        return None;
    };
    let approximation: f64 = raw.parse().ok()?;
    if approximation == 0.0 {
        return Some(0);
    }
    if approximation <= i64::MIN as f64 || approximation >= i64::MAX as f64 {
        return None;
    }

    let (mantissa, exponent) = match raw.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i64>().ok()?),
        None => (raw.as_str(), 0),
    };
    let (digits, negative) = mantissa
        .strip_prefix('-')
        .map_or((mantissa, false), |rest| (rest, true));
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let scale = exponent.checked_sub(i64::try_from(fraction.len()).ok()?)?;
    let mut digits = whole.bytes().chain(fraction.bytes());
    if scale < 0 {
        for _ in 0..scale.unsigned_abs() {
            if digits.next_back()? != b'0' {
                return None;
            }
        }
    }
    let magnitude = digits.try_fold(0i64, |integer, digit| {
        integer
            .checked_mul(10)?
            .checked_add(i64::from(digit - b'0'))
    })?;
    let scale = u32::try_from(scale.max(0)).ok()?;
    let magnitude = magnitude.checked_mul(10i64.checked_pow(scale)?)?;
    Some(if negative { -magnitude } else { magnitude })
}

// Match the Swift request representation, including its default solidus escaping.
pub(crate) fn append_json_string(output: &mut String, text: &str) {
    output.push('"');
    for character in text.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '/' => output.push_str("\\/"),
            '\u{08}' => output.push_str("\\b"),
            '\t' => output.push_str("\\t"),
            '\n' => output.push_str("\\n"),
            '\u{0c}' => output.push_str("\\f"),
            '\r' => output.push_str("\\r"),
            '\u{00}'..='\u{1f}' => write!(output, "\\u{:04x}", character as u32).unwrap(),
            _ => output.push(character),
        }
    }
    output.push('"');
}

/// Writes a parsed value as JSON. Object keys come out in sorted order.
pub(crate) fn append_value(output: &mut String, value: &Value) {
    match value {
        Value::Null => output.push_str("null"),
        Value::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
        Value::Number(value) => output.push_str(value),
        Value::String(value) => append_json_string(output, value),
        Value::Array(array) => {
            output.push('[');
            for (index, value) in array.iter().enumerate() {
                if index != 0 {
                    output.push(',');
                }
                append_value(output, value);
            }
            output.push(']');
        }
        Value::Object(object) => {
            output.push('{');
            for (index, (key, value)) in object.iter().enumerate() {
                if index != 0 {
                    output.push(',');
                }
                append_json_string(output, key);
                output.push(':');
                append_value(output, value);
            }
            output.push('}');
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Size,
    Depth,
    Utf8,
    Syntax,
    DuplicateKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub offset: usize,
}

/// Decode one complete JSON value with a caller-provided byte budget and a
/// 64-level container limit. Reject duplicate object keys to prevent ambiguous
/// field interpretation. Number lexemes remain exact until a caller selects one.
pub fn parse(input: &[u8], max_bytes: usize) -> Result<Value, Error> {
    if input.len() > max_bytes {
        return Err(Error {
            kind: ErrorKind::Size,
            offset: max_bytes,
        });
    }
    let text = std::str::from_utf8(input).map_err(|error| Error {
        kind: ErrorKind::Utf8,
        offset: error.valid_up_to(),
    })?;
    let mut parser = Parser { text, offset: 0 };
    let value = parser.value(0)?;
    parser.whitespace();
    if parser.peek().is_some() {
        return Err(parser.error(ErrorKind::Syntax));
    }
    Ok(value)
}

struct Parser<'a> {
    text: &'a str,
    offset: usize,
}

impl Parser<'_> {
    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        self.whitespace();
        match self.peek() {
            Some(b'n') => self.literal("null", Value::Null),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'"') => self.string().map(Value::String),
            Some(b'[' | b'{') if depth == MAX_DEPTH => Err(self.error(ErrorKind::Depth)),
            Some(b'[') => self.array(depth),
            Some(b'{') => self.object(depth),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(self.error(ErrorKind::Syntax)),
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, Error> {
        self.offset += 1;
        self.whitespace();
        let mut array = Vec::new();
        if !self.take(b']') {
            loop {
                array.push(self.value(depth + 1)?);
                if self.end_or_comma(b']')? {
                    break;
                }
            }
        }
        Ok(Value::Array(array))
    }

    fn object(&mut self, depth: usize) -> Result<Value, Error> {
        self.offset += 1;
        self.whitespace();
        let mut object = BTreeMap::new();
        if !self.take(b'}') {
            loop {
                self.whitespace();
                let key = self.string()?;
                self.whitespace();
                self.expect(b':')?;
                let value = self.value(depth + 1)?;
                if object.insert(key, value).is_some() {
                    return Err(self.error(ErrorKind::DuplicateKey));
                }
                if self.end_or_comma(b'}')? {
                    break;
                }
            }
        }
        Ok(Value::Object(object))
    }

    fn end_or_comma(&mut self, end: u8) -> Result<bool, Error> {
        self.whitespace();
        if self.take(end) {
            Ok(true)
        } else {
            self.expect(b',')?;
            Ok(false)
        }
    }

    fn string(&mut self) -> Result<String, Error> {
        self.expect(b'"')?;
        let mut value = String::new();
        let mut start = self.offset;
        loop {
            match self.peek() {
                Some(b'"') => {
                    value.push_str(&self.text[start..self.offset]);
                    self.offset += 1;
                    return Ok(value);
                }
                Some(b'\\') => {
                    value.push_str(&self.text[start..self.offset]);
                    self.offset += 1;
                    value.push(self.escaped()?);
                    start = self.offset;
                }
                Some(0..=31) | None => return Err(self.error(ErrorKind::Syntax)),
                _ => self.offset += 1,
            }
        }
    }

    fn escaped(&mut self) -> Result<char, Error> {
        let byte = self.peek().ok_or_else(|| self.error(ErrorKind::Syntax))?;
        self.offset += 1;
        Ok(match byte {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => return self.unicode_escape(),
            _ => return Err(self.error(ErrorKind::Syntax)),
        })
    }

    fn unicode_escape(&mut self) -> Result<char, Error> {
        let lead = self.hex_word()?;
        let scalar = if (0xd800..=0xdbff).contains(&lead) {
            self.expect(b'\\')?;
            self.expect(b'u')?;
            let trail = self.hex_word()?;
            if !(0xdc00..=0xdfff).contains(&trail) {
                return Err(self.error(ErrorKind::Syntax));
            }
            0x10000 + (lead - 0xd800) * 0x400 + trail - 0xdc00
        } else {
            lead
        };
        char::from_u32(scalar).ok_or_else(|| self.error(ErrorKind::Syntax))
    }

    fn hex_word(&mut self) -> Result<u32, Error> {
        let mut value = 0;
        for _ in 0..4 {
            let nibble = match self.peek() {
                Some(byte @ b'0'..=b'9') => byte - b'0',
                Some(byte @ b'a'..=b'f') => byte - b'a' + 10,
                Some(byte @ b'A'..=b'F') => byte - b'A' + 10,
                _ => return Err(self.error(ErrorKind::Syntax)),
            };
            value = value * 16 + u32::from(nibble);
            self.offset += 1;
        }
        Ok(value)
    }

    fn number(&mut self) -> Result<Value, Error> {
        let start = self.offset;
        self.take(b'-');
        if !self.take(b'0') {
            self.digits()?;
        }
        if self.take(b'.') {
            self.digits()?;
        }
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'+') {
                self.take(b'-');
            }
            self.digits()?;
        }
        Ok(Value::Number(self.text[start..self.offset].to_owned()))
    }

    fn digits(&mut self) -> Result<(), Error> {
        let start = self.offset;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.offset += 1;
        }
        if self.offset == start {
            return Err(self.error(ErrorKind::Syntax));
        }
        Ok(())
    }

    fn literal(&mut self, text: &str, value: Value) -> Result<Value, Error> {
        if self.text[self.offset..].starts_with(text) {
            self.offset += text.len();
            return Ok(value);
        }
        Err(self.error(ErrorKind::Syntax))
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.offset += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.offset).copied()
    }

    fn take(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.offset += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), Error> {
        if self.take(byte) {
            Ok(())
        } else {
            Err(self.error(ErrorKind::Syntax))
        }
    }

    fn error(&self, kind: ErrorKind) -> Error {
        Error {
            kind,
            offset: self.offset,
        }
    }
}
