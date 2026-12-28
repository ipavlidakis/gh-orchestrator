#![forbid(unsafe_code)]

use gh_models::checks::CheckEntry;

pub fn status_text(check: &CheckEntry) -> String {
    match check.elapsed_seconds() {
        Some(seconds) if seconds >= 60 => {
            format!(
                "{} · {}m {}s",
                check.status.label(),
                seconds / 60,
                seconds % 60
            )
        }
        Some(seconds) => format!("{} · {seconds}s", check.status.label()),
        None => check.status.label().into(),
    }
}
