/// Formats an elapsed age from Unix millisecond timestamps.
pub fn relative_age(now_ms: i64, updated_at_ms: i64) -> String {
    let seconds = now_ms.saturating_sub(updated_at_ms).max(0) / 1_000;
    match seconds {
        0..=4 => "just now".into(),
        5..=59 => format!("{seconds}s ago"),
        60..=3_599 => format!("{}m ago", seconds / 60),
        3_600..=86_399 => format!("{}h ago", seconds / 3_600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::relative_age;

    #[test]
    fn uses_compact_units_at_boundaries_and_clamps_future_dates() {
        for (elapsed, label) in [
            (-1_000, "just now"),
            (12_000, "12s ago"),
            (60_000, "1m ago"),
            (3_600_000, "1h ago"),
            (86_400_000, "1d ago"),
        ] {
            assert_eq!(relative_age(elapsed, 0), label);
        }
    }
}
