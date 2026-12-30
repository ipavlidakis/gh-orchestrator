//! The line that a Comments row shows. A body is parsed once, not at each render.
use pull_request_feature_core::html;
use std::{cell::RefCell, collections::HashMap};

#[derive(Default)]
pub(super) struct Excerpts(RefCell<HashMap<String, (String, Option<String>)>>);

impl Excerpts {
    /// The first line of text in the `bodyHTML` of this comment.
    pub(super) fn line(&self, comment: &str, body_html: &str) -> Option<String> {
        if let Some((body, line)) = self.0.borrow().get(comment)
            && body == body_html
        {
            return line.clone();
        }
        let line = html::first_line(body_html);
        let entry = (body_html.to_owned(), line.clone());
        self.0.borrow_mut().insert(comment.to_owned(), entry);
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_body_gives_a_new_line() {
        let excerpts = Excerpts::default();
        for (body, line) in [
            ("<p>Old</p>", "Old"),
            ("<p>Old</p>", "Old"),
            ("<p>New</p>", "New"),
        ] {
            assert_eq!(excerpts.line("comment", body).as_deref(), Some(line));
        }
    }
}
