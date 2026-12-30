//! The task boxes of a body. A box that the viewer may change is a button.

use super::ConversationView;
use gpui::Context;

impl ConversationView {
    /// Asks for the other state of the task whose item starts with `text`.
    pub(super) fn press_task(&mut self, card: usize, text: usize, cx: &mut Context<Self>) {
        let body = &self.bodies[card];
        let Some(&(number, checked)) = body.tasks.get(&text).filter(|_| body.editable) else {
            return;
        };
        let id = self.keys[card].name();
        let url = format!("{TASK}{number}:{}:{id}", !checked);
        let open = self.open.clone();
        cx.defer(move |cx| open(&url, cx));
    }
}

/// An address that changes a task: its number, its new state and the comment.
pub(in super::super) const TASK: &str = "task:";
