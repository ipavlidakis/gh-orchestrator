//! Task list items in the description and comments.
use crate::wire::CommentTarget;
use serde::Serialize;

/// One Markdown task marker. `offset` counts UTF-16 units, as the backend does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Task {
    pub offset: usize,
    #[serde(skip)]
    byte: usize,
    pub checked: bool,
}

/// One checkbox change. `comment` is absent for the description.
#[derive(Clone, Debug)]
pub struct TaskEdit {
    pub comment: Option<CommentTarget>,
    pub last_edited_at: Option<f64>,
    pub task: Task,
    pub body: String,
}

impl TaskEdit {
    /// The row that shows this task in the conversation.
    pub fn row(&self) -> &str {
        self.comment
            .as_ref()
            .map_or("summary", |comment| comment.id.as_str())
    }

    pub(super) fn updated(&self) -> String {
        let mut body = self.body.clone();
        let mark = if self.task.checked { " " } else { "x" };
        body.replace_range(self.task.byte..=self.task.byte, mark);
        body
    }

    /// Whether GitHub's text has this task in the requested state.
    pub(super) fn applied(&self, body: &str) -> bool {
        tasks(body)
            .iter()
            .any(|task| task.offset == self.task.offset && task.checked != self.task.checked)
    }
}

/// Lists the task markers outside code fences and HTML comments.
// ponytail: this covers common Markdown. The page keeps its checkboxes read-only
// when their count or state differs from this list, so unusual text stays safe.
pub fn tasks(body: &str) -> Vec<Task> {
    let mut found = Vec::new();
    let (mut offset, mut start) = (0, 0);
    let mut fence: Option<(char, usize)> = None;
    let mut hidden = false;
    for line in body.split_inclusive('\n') {
        let was_hidden = hidden;
        if let Some(end) = line.rfind("-->") {
            hidden = line[end..].contains("<!--");
        }
        if let Some(begin) = line.rfind("<!--") {
            hidden = !line[begin..].contains("-->");
        }
        if !was_hidden && !line.contains("<!--") {
            let content = line.trim_start_matches([' ', '\t', '>']);
            let item = list_item(content);
            let text = item.unwrap_or(content);
            let mark = text.chars().next().unwrap_or(' ');
            let width = text.chars().take_while(|next| *next == mark).count();
            if matches!(mark, '`' | '~') && width >= 3 {
                match fence {
                    Some((open, length))
                        if open == mark && width >= length && text[width..].trim().is_empty() =>
                    {
                        fence = None;
                    }
                    None => fence = Some((mark, width)),
                    _ => {}
                }
            } else if fence.is_none()
                && let Some(checked) = item.and_then(marker)
            {
                // Everything before a task marker is ASCII, so bytes equal UTF-16 units.
                let column = line.len() - text.len() + 1;
                found.push(Task {
                    offset: offset + column,
                    byte: start + column,
                    checked,
                });
            }
        }
        offset += line.encode_utf16().count();
        start += line.len();
    }
    found
}

fn list_item(content: &str) -> Option<&str> {
    let rest = content.strip_prefix(['-', '*', '+']).or_else(|| {
        content
            .trim_start_matches(|next: char| next.is_ascii_digit())
            .strip_prefix(['.', ')'])
            .filter(|_| content.starts_with(|next: char| next.is_ascii_digit()))
    })?;
    rest.starts_with([' ', '\t'])
        .then(|| rest.trim_start_matches([' ', '\t']))
}

fn marker(item: &str) -> Option<bool> {
    let [b'[', state, b']', rest @ ..] = item.as_bytes() else {
        return None;
    };
    let closed = matches!(rest.first(), None | Some(b' ' | b'\t' | b'\r' | b'\n'));
    match state {
        b' ' if closed => Some(false),
        b'x' | b'X' if closed => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_skip_code_and_comments_and_edit_one_marker() {
        let body = "Größe 👩‍💻\r\n- [ ] one\r\n```\n- [ ] code\n```\n<!-- - [ ] hidden\n- [ ] hidden -->\n> 1. [x] two\n  * [X] three\n- [ ]four\n10) [ ] five";
        let found = tasks(body);
        let states: Vec<_> = found.iter().map(|task| task.checked).collect();
        assert_eq!(states, [false, true, true, false]);
        let units: Vec<u16> = body.encode_utf16().collect();
        for (task, expected) in found.iter().zip(" xX ".chars()) {
            assert_eq!(char::from_u32(units[task.offset].into()), Some(expected));
        }
        let edit = |index: usize| TaskEdit {
            comment: None,
            last_edited_at: None,
            task: found[index],
            body: body.into(),
        };
        let updated = edit(0).updated();
        assert_eq!(updated, body.replacen("- [ ] one", "- [x] one", 1));
        assert!(edit(0).applied(&updated) && !edit(0).applied(body));
        assert_eq!(edit(1).updated(), body.replacen("[x] two", "[ ] two", 1));
    }
}
