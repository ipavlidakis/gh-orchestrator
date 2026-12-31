//! The text of one notice, as the macOS app words it.

use serde_json::Value;

/// A notice of the app's own host, ready to show.
#[derive(Debug, PartialEq, Eq)]
pub struct Notice {
    /// Counts the notices of one notification scope.
    pub revision: u64,
    pub title: String,
    pub body: String,
    /// What a click opens.
    pub url: String,
}

impl Notice {
    pub fn read(value: &Value) -> Option<Self> {
        let text = |name: &str| value[name].as_str();
        let trimmed = |name| {
            text(name)
                .map(str::trim)
                .filter(|value: &&str| !value.is_empty())
        };
        let repository = text("repository")?;
        let number = value["number"].as_i64()?;
        let title = text("title")?;
        let trigger = text("trigger")?;
        let body = match trigger {
            "pullRequestCreated" => {
                let first = format!("New PR #{number}: {title}");
                match trimmed("author") {
                    Some(author) => format!("{first}\nOpened by {author}"),
                    None => first,
                }
            }
            "approval" => format!("PR #{number} approved 👍\n{title}"),
            "changesRequested" => format!("PR #{number} changes requested 🔄\n{title}"),
            "newUnresolvedReviewComment" => {
                let by = text("commentAuthor")
                    .map(|author| format!(" by {author}"))
                    .unwrap_or_default();
                let comment = text("commentBody")
                    .filter(|body| !body.is_empty())
                    .map(|body| format!("\n→ {body}"))
                    .unwrap_or_default();
                format!("PR #{number} new comment{by}\n{title}{comment}")
            }
            "workflowRunCompleted" => {
                let end = trimmed("conclusion").unwrap_or(title);
                format!("{repository} #{number}: {end}")
            }
            "workflowJobCompleted" => {
                let job = trimmed("job").unwrap_or("Workflow job");
                let conclusion = trimmed("jobConclusion").map(str::to_ascii_lowercase);
                let (mark, end) = match conclusion.as_deref() {
                    Some("success") => ("✅", "succeed"),
                    Some("skipped") => ("⏭️", "skipped"),
                    Some("cancelled") => ("🚫", "cancelled"),
                    Some("neutral") => ("⚪", "neutral"),
                    _ => ("❌", "fail"),
                };
                let title = title.trim();
                let dash = if title.is_empty() { "" } else { " - " };
                format!("{mark} {job} {end}{dash}{title}")
            }
            _ => return None,
        };
        let title = match trigger {
            "workflowJobCompleted" => repository.rsplit('/').next()?,
            _ => repository,
        };
        Some(Self {
            revision: value["revision"].as_u64()?,
            title: title.to_owned(),
            body,
            url: text("url")?.to_owned(),
        })
    }
}

/// For a notification service that reads the body as markup.
pub fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn body(mut extra: Value) -> (String, String) {
        let fields = extra.as_object_mut().unwrap();
        for (name, value) in [
            ("revision", json!(1)),
            ("repository", json!("owner/name")),
            ("number", json!(7)),
            ("title", json!("A title")),
            ("url", json!("https://github.com/owner/name/pull/7")),
        ] {
            fields.entry(name).or_insert(value);
        }
        let notice = Notice::read(&extra).unwrap();
        (notice.title, notice.body)
    }

    #[test]
    fn each_trigger_reads_as_on_macos() {
        let cases = [
            (
                json!({"trigger": "pullRequestCreated", "author": "ann"}),
                "New PR #7: A title\nOpened by ann",
            ),
            (json!({"trigger": "approval"}), "PR #7 approved 👍\nA title"),
            (
                json!({"trigger": "changesRequested"}),
                "PR #7 changes requested 🔄\nA title",
            ),
            (
                json!({"trigger": "newUnresolvedReviewComment", "commentAuthor": "ann", "commentBody": "Why?"}),
                "PR #7 new comment by ann\nA title\n→ Why?",
            ),
            (
                json!({"trigger": "workflowRunCompleted", "conclusion": "failure"}),
                "owner/name #7: failure",
            ),
        ];
        for (value, expected) in cases {
            assert_eq!(body(value), ("owner/name".into(), expected.into()));
        }
        for (conclusion, expected) in [
            ("success", "✅ test succeed - A title"),
            ("SKIPPED", "⏭️ test skipped - A title"),
            ("cancelled", "🚫 test cancelled - A title"),
            ("neutral", "⚪ test neutral - A title"),
            ("failure", "❌ test fail - A title"),
            ("timed_out", "❌ test fail - A title"),
        ] {
            let job = json!({"trigger": "workflowJobCompleted", "job": "test", "jobConclusion": conclusion});
            assert_eq!(body(job), ("name".into(), expected.into()));
        }
    }

    #[test]
    fn markup_is_shown_as_it_is_written() {
        assert_eq!(escape_markup("<b>&amp;"), "&lt;b&gt;&amp;amp;");
    }
}
