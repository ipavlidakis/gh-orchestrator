//! Where the actions of a comment and of a thread go. Both slots are empty until
//! the writes of the drawn viewer fill them.

use super::render::Painter;
use gpui::AnyElement;

/// Below the body of one comment or reply: its reactions. `comment` is the id
/// of GitHub.
pub(super) fn under_comment(_painter: &mut Painter<'_, '_>, _comment: &str) -> Option<AnyElement> {
    None
}

/// The footer of a thread, after "Load more replies": Reply and Resolve.
/// `thread` is the id of GitHub.
pub(super) fn thread_end(_painter: &mut Painter<'_, '_>, _thread: &str) -> Vec<AnyElement> {
    Vec::new()
}
