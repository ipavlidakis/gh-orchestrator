use crate::json::Value;

// Swift JSONDecoder accepts JSON numbers with an integral decimal value,
// including 1.0 and 1e0. Keep significant digits from the exact decoded lexeme.
pub(super) fn integer(value: &Value) -> Option<i64> {
    if let Some(integer) = value.as_i64() {
        return Some(integer);
    }
    let Value::Number(raw) = value else { return None };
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
    let (digits, negative) = mantissa.strip_prefix('-').map_or((mantissa, false), |rest| (rest, true));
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
        integer.checked_mul(10)?.checked_add(i64::from(digit - b'0'))
    })?;
    let scale = u32::try_from(scale.max(0)).ok()?;
    let magnitude = magnitude.checked_mul(10i64.checked_pow(scale)?)?;
    Some(if negative { -magnitude } else { magnitude })
}

// Keep the ISO-8601 wire spelling for the Date conversion at the v2 boundary.
// The component limits and lenient day rollover mirror ISO8601DateFormatter.
pub(super) fn valid_date(value: &str) -> bool {
    let Some((date, rest)) = value.split_once('T') else { return false };
    let date = date.trim_start();
    let mut date = date.strip_prefix('-').unwrap_or(date).split('-');
    let (Some(_year), Some(month), Some(day)) =
        (date.next().and_then(decimal), date.next().and_then(decimal), date.next().and_then(decimal))
    else {
        return false;
    };
    if date.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return false;
    }

    let mut time = rest.splitn(3, ':');
    let (Some(hour), Some(minute), Some(second_zone)) =
        (time.next().and_then(decimal), time.next().and_then(decimal), time.next())
    else {
        return false;
    };
    let (second, mut zone) = digit_prefix(second_zone.trim_start());
    if !(0..=24).contains(&hour) || !(0..=59).contains(&minute)
        || !decimal(second).is_some_and(|second| (0..=59).contains(&second))
    {
        return false;
    }
    if let Some(fraction) = zone.strip_prefix('.') {
        let (digits, rest) = digit_prefix(fraction);
        if digits.is_empty() {
            return false;
        }
        zone = rest;
    }
    let zone = zone.trim_start().as_bytes();
    match zone {
        [b'Z' | b'z', ..] => true,
        [b'+' | b'-', first, ..] => first.is_ascii_digit(),
        [b'G' | b'g', b'M' | b'm', b'T' | b't', ..] => true,
        [b'U' | b'u', b'T' | b't', b'C' | b'c', ..] => true,
        _ => false,
    }
}

fn digit_prefix(text: &str) -> (&str, &str) {
    let end = text.bytes().take_while(u8::is_ascii_digit).count();
    text.split_at(end)
}

fn decimal(text: &str) -> Option<i32> {
    let text = text.trim();
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

// Foundation URL admits relative references and path characters that it later
// percent-encodes. Check the URL's scheme and authority without applying action
// target restrictions to display URLs. The v2 conversion retains URL escaping.
pub(super) fn valid_url(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    let prefix = value.split(['/', '?', '#']).next().unwrap_or_default();
    let hierarchical = if let Some((scheme, _)) = prefix.split_once(':').filter(|(scheme, _)| !scheme.is_empty()) {
        if !scheme.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            || !scheme.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        {
            return false;
        }
        &value[scheme.len() + 1..]
    } else {
        value
    };
    let Some(authority) = hierarchical.strip_prefix("//") else { return true };
    let authority = authority.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let port = if let Some(bracketed) = host_port.strip_prefix('[') {
        let Some((host, rest)) = bracketed.split_once(']') else { return false };
        if !host.bytes().all(|byte| host_byte(byte) || matches!(byte, b':' | b'%')) {
            return false;
        }
        if rest.is_empty() {
            return true;
        }
        rest.strip_prefix(':')
    } else {
        let (host, port) = host_port.split_once(':').unwrap_or((host_port, ""));
        if !valid_host(host) {
            return false;
        }
        Some(port)
    };
    port.is_some_and(|port| port.bytes().all(|byte| byte.is_ascii_digit()))
}

fn valid_host(host: &str) -> bool {
    let mut chars = host.chars();
    while let Some(character) = chars.next() {
        if character == '%' {
            if !(0..2).all(|_| chars.next().is_some_and(|digit| digit.is_ascii_hexdigit())) {
                return false;
            }
        } else if character.is_ascii() {
            if !host_byte(character as u8) {
                return false;
            }
        } else if character.is_whitespace() || character.is_control() {
            return false;
        }
    }
    true
}

fn host_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'-' | b'.' | b'_' | b'~' | b'!' | b'$' | b'&' | b'\'' | b'(' | b')'
                | b'*' | b'+' | b',' | b';' | b'='
        )
}
