//! Settings JSON. Keep numbers as literals so passing an opaque setting through
//! the writer cannot round it or change its exponent.

use std::{collections::BTreeMap, fmt::Write, str::Chars};

pub(super) type Object = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Value {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(Object),
}

pub(super) fn decode(input: &[u8]) -> Option<Object> {
    let mut parser = Parser(std::str::from_utf8(input).ok()?.chars());
    let Value::Object(object) = parser.value(0)? else {
        return None;
    };
    parser.whitespace();
    parser.peek().is_none().then_some(object)
}

pub(super) fn encode(object: &Object) -> Vec<u8> {
    let mut output = String::new();
    write_object(object, &mut output);
    output.push('\n');
    output.into_bytes()
}

struct Parser<'a>(Chars<'a>);

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.0.clone().next()
    }

    fn take(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.0.next();
            true
        } else {
            false
        }
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\r' | '\n')) {
            self.0.next();
        }
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        // Bound recursion even when the file contains unrecognized settings.
        if depth > 128 {
            return None;
        }
        self.whitespace();
        match self.peek()? {
            '{' => self.object(depth + 1).map(Value::Object),
            '[' => self.array(depth + 1).map(Value::Array),
            '"' => self.string().map(Value::String),
            '-' | '0'..='9' => self.number().map(Value::Number),
            'n' => self.literal("null", Value::Null),
            't' => self.literal("true", Value::Bool(true)),
            'f' => self.literal("false", Value::Bool(false)),
            _ => None,
        }
    }

    fn literal(&mut self, literal: &str, value: Value) -> Option<Value> {
        literal.chars().all(|c| self.take(c)).then_some(value)
    }

    fn object(&mut self, depth: usize) -> Option<Object> {
        self.0.next();
        let mut object = Object::new();
        self.whitespace();
        if self.take('}') {
            return Some(object);
        }
        loop {
            self.whitespace();
            let key = self.string()?;
            self.whitespace();
            if !self.take(':') {
                return None;
            }
            // Stock JSONDecoder uses the first occurrence of a duplicate key.
            let value = self.value(depth)?;
            object.entry(key).or_insert(value);
            self.whitespace();
            if !self.take(',') {
                return self.take('}').then_some(object);
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<Vec<Value>> {
        self.0.next();
        let mut values = Vec::new();
        self.whitespace();
        if self.take(']') {
            return Some(values);
        }
        loop {
            values.push(self.value(depth)?);
            self.whitespace();
            if !self.take(',') {
                return self.take(']').then_some(values);
            }
        }
    }

    fn number(&mut self) -> Option<String> {
        let start = self.0.as_str();
        self.take('-');
        if !self.take('0') && self.digits() == 0 {
            return None;
        }
        if self.take('.') && self.digits() == 0 {
            return None;
        }
        if self.take('e') || self.take('E') {
            if !self.take('+') {
                self.take('-');
            }
            if self.digits() == 0 {
                return None;
            }
        }
        Some(start[..start.len() - self.0.as_str().len()].to_owned())
    }

    fn digits(&mut self) -> usize {
        let mut count = 0;
        while matches!(self.peek(), Some('0'..='9')) {
            self.0.next();
            count += 1;
        }
        count
    }

    fn string(&mut self) -> Option<String> {
        if !self.take('"') {
            return None;
        }
        let mut result = String::new();
        loop {
            match self.0.next()? {
                '"' => return Some(result),
                '\\' => result.push(match self.0.next()? {
                    '"' => '"',
                    '\\' => '\\',
                    '/' => '/',
                    'b' => '\u{0008}',
                    'f' => '\u{000c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => self.unicode_escape()?,
                    _ => return None,
                }),
                '\u{0000}'..='\u{001f}' => return None,
                character => result.push(character),
            }
        }
    }

    fn unicode_escape(&mut self) -> Option<char> {
        let high = self.hex_quad()?;
        if !(0xd800..=0xdbff).contains(&high) {
            return char::from_u32(high);
        }
        if !self.take('\\') || !self.take('u') {
            return None;
        }
        let low = self.hex_quad()?;
        if !(0xdc00..=0xdfff).contains(&low) {
            return None;
        }
        char::from_u32(0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00))
    }

    fn hex_quad(&mut self) -> Option<u32> {
        (0..4).try_fold(0, |value, _| {
            Some(value * 16 + self.0.next()?.to_digit(16)?)
        })
    }
}

fn write_object(object: &Object, output: &mut String) {
    output.push('{');
    for (index, (key, value)) in object.iter().enumerate() {
        if index != 0 {
            output.push(',');
        }
        write_string(key, output);
        output.push(':');
        write_value(value, output);
    }
    output.push('}');
}

fn write_value(value: &Value, output: &mut String) {
    match value {
        Value::Null => output.push_str("null"),
        Value::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
        Value::Number(value) => output.push_str(value),
        Value::String(value) => write_string(value, output),
        Value::Object(object) => write_object(object, output),
        Value::Array(values) => {
            output.push('[');
            for (index, value) in values.iter().enumerate() {
                if index != 0 {
                    output.push(',');
                }
                write_value(value, output);
            }
            output.push(']');
        }
    }
}

fn write_string(value: &str, output: &mut String) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\u{0000}'..='\u{001f}' => {
                write!(output, "\\u{:04x}", u32::from(character)).expect("write to string");
            }
            character => output.push(character),
        }
    }
    output.push('"');
}
