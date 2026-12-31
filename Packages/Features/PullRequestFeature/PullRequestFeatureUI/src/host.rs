use gpui::{AnyElement, Bounds, Pixels, SharedString, Window};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

/// 2001-01-01 in seconds from 1970.
const REFERENCE_DATE: f64 = 978_307_200.;

pub type MountCard = fn(
    (u64, &str, bool),
    f32,
    &mut Option<gpui::NativeView>,
    &mut Window,
    &mut gpui::App,
) -> Option<f32>;

pub type DrawCard = fn(u64, &str, [f32; 2], f32) -> Option<std::sync::Arc<gpui::RenderImage>>;

/// Native presentation services for the viewer. The host receives documents
/// and layout coordinates, and the app routes its validated callbacks.
/// The changes to a pull request that a system has the controls for.
#[derive(Clone, Copy, PartialEq)]
pub struct Writes {
    /// The Viewed checkbox of a file.
    pub viewed: bool,
    /// Resolve and Unresolve of a thread.
    pub resolve: bool,
    /// A reaction on a comment.
    pub react: bool,
    /// Delete of a comment.
    pub delete: bool,
    /// A new comment on the pull request, and a reply to a review thread.
    pub discuss: bool,
    /// Every other change that writes text or answers: edits of comments, comments on
    /// lines, reviews, the title and the description.
    pub comment: bool,
    /// The task boxes of the description and the comments.
    pub tasks: bool,
    /// A comment on a line or a range of Files changed, also into the review.
    pub lines: bool,
    /// The review that finishes with "Review…".
    pub review: bool,
    /// Reviewers, assignees, labels, projects and the milestone.
    pub metadata: bool,
    /// Draft, ready, close, reopen, lock and archive.
    pub lifecycle: bool,
    /// Merge and auto-merge.
    pub merge: bool,
    /// The title, for a viewer that offers it without the other comment changes.
    pub title: bool,
}

impl Writes {
    pub const ALL: Self = Self {
        viewed: true,
        resolve: true,
        react: true,
        delete: true,
        discuss: true,
        comment: true,
        tasks: true,
        lines: true,
        review: true,
        metadata: true,
        lifecycle: true,
        merge: true,
        title: true,
    };

    /// Whether the viewer may send the operation of this name.
    pub fn allows(self, operation: &str) -> bool {
        match operation {
            "setFileViewed" => self.viewed,
            "setResolved" => self.resolve,
            "setReaction" => self.react,
            "deleteComment" => self.delete,
            "addComment" | "reply" => self.discuss,
            "updateComment" | "addFileComment" => self.comment,
            "addLineComment" => self.lines,
            "submitReview" => self.review,
            "updateText" => self.comment || self.title,
            "setDescriptionTask" => self.tasks,
            "requestReviewers" | "updateReviewers" | "setAssignees" | "setLabels"
            | "setMilestone" | "addProjectItem" | "removeProjectItem" | "setProjectStatus" => {
                self.metadata
            }
            "updateLifecycle" => self.lifecycle,
            "merge" => self.merge,
            _ => false,
        }
    }
}

/// Look Up, Share and Speech of a system. A place is in points from the top left corner
/// of the window.
#[derive(Clone, Copy)]
pub struct TextServices {
    pub look_up: fn(&Window, &str, [f32; 2]),
    pub share: fn(&Window, &str, [f32; 2]),
    pub speak: fn(&str),
    pub stop_speaking: fn(),
    pub speaking: fn() -> bool,
}

#[derive(Clone, Copy)]
pub struct NativeHost {
    /// The system has no native controls for the viewer. It draws its sheets, its
    /// toolbar row, its text fields, the thread comments and the footer of the file
    /// tree itself, and shows no inline cards.
    pub drawn: bool,
    /// The viewer draws the Conversation itself, with no document renderer.
    pub pages: bool,
    /// The changes that the viewer offers.
    pub writes: Writes,
    pub supports_toolbar_glass: fn(u64) -> bool,
    pub layout_toolbar_glass: fn(u64, bool, Option<Bounds<Pixels>>, u8),
    pub draw_toolbar_outline: fn(u64, bool, u8, u32),
    pub layout: fn(&Window, u64, i32, Bounds<Pixels>),
    pub document: fn(&Window, u64, i32, u64, &Value),
    pub review_sheet: fn(u64, &Value),
    /// Asks with the alert of the system before a comment of a viewer is deleted, and
    /// reports the yes as a `delete-comment` event. A drawn system asks itself.
    pub ask_delete: fn(u64, &str),
    pub layout_file_footer: fn(u64, Bounds<Pixels>, &Value),
    pub focus: fn(&Window, u64, i32, bool) -> bool,
    pub focus_footer: fn(u64, bool),
    pub focus_native: fn(&Window),
    pub hide_file_footer: fn(u64),
    pub digest: fn(&str) -> Option<String>,
    pub relative_time: fn(f64) -> String,
    pub thread_title: fn(&str) -> String,
    /// Speaks a message with the active assistive technology.
    pub announce: fn(&str),
    /// Takes the comment cards of a file document.
    pub cards: fn(u64, u64, &Value),
    /// Fills in the view of a card and measures it. The card is a viewer, an identifier, and
    /// whether it belongs to the whole file.
    pub card: MountCard,
    /// Draws a card of a size in points for a display scale.
    pub draw_card: DrawCard,
    pub drop_card: fn(u64, &str),
    /// Loads one public profile image and reports it as an `avatar` event.
    pub load_avatar: fn(u64, &str),
    /// Loads one picture of a body, and answers with `Viewer::set_image`.
    pub load_image: fn(u64, &str),
    /// Puts plain text and its HTML on the clipboard. Without it, a copy is
    /// plain text.
    pub copy_rich: Option<fn(&str, &str)>,
    /// What the system can do with selected text, beside copying it.
    pub text_services: Option<TextServices>,
    /// Puts the window of a system that draws no title bar around the viewer.
    pub frame: fn(AnyElement, SharedString, &mut Window) -> AnyElement,
    /// The height that native window tabs take from the content.
    pub tab_bar_height: fn(&Window) -> f32,
}

/// The host of a system without native presentation services. It offers the changes
/// that need no native piece.
pub const fn drawn_host() -> NativeHost {
    NativeHost {
        drawn: true,
        pages: true,
        writes: Writes {
            viewed: true,
            resolve: true,
            react: true,
            delete: true,
            discuss: true,
            comment: false,
            tasks: true,
            lines: true,
            review: true,
            metadata: true,
            lifecycle: true,
            merge: true,
            title: true,
        },
        supports_toolbar_glass: |_| false,
        layout_toolbar_glass: |_, _, _, _| {},
        draw_toolbar_outline: |_, _, _, _| {},
        layout: |_, _, _, _| {},
        document: |_, _, _, _, _| {},
        review_sheet: |_, _| {},
        ask_delete: |_, _| {},
        layout_file_footer: |_, _, _| {},
        focus: |_, _, _, _| false,
        focus_footer: |_, _| {},
        focus_native: |_| {},
        hide_file_footer: |_| {},
        // The composition supplies it: this crate has no hash of its own.
        digest: |_| None,
        relative_time,
        thread_title: str::to_owned,
        announce: |_| {},
        cards: |_, _, _| {},
        card: |_, _, _, _, _| None,
        draw_card: |_, _, _, _| None,
        drop_card: |_, _| {},
        // ponytail: faces stay as initials. A portable image read is a later step.
        load_avatar: |_, _| {},
        load_image: |_, _| {},
        copy_rich: None,
        text_services: None,
        frame: |content, _, _| content,
        tab_bar_height: |_| 0.,
    }
}

/// How long ago a time was, in seconds from 2001, as the backend sends it.
fn relative_time(seconds: f64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0., |since| since.as_secs_f64());
    ago(now - REFERENCE_DATE - seconds)
}

fn ago(seconds: f64) -> String {
    let (count, unit) = match seconds.max(0.) as u64 {
        0..60 => return "just now".into(),
        s @ 60..3_600 => (s / 60, "min"),
        s @ 3_600..86_400 => (s / 3_600, "hr"),
        s @ 86_400..604_800 => (s / 86_400, "day"),
        s @ 604_800..2_592_000 => (s / 604_800, "wk"),
        s @ 2_592_000..31_536_000 => (s / 2_592_000, "mo"),
        s => (s / 31_536_000, "yr"),
    };
    // Only the day is a whole word, as on the page of macOS.
    let plural = if unit == "day" && count != 1 { "s" } else { "" };
    format!("{count} {unit}{plural} ago")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_time_reads_as_an_age() {
        assert_eq!(super::ago(-5.), "just now");
        assert_eq!(super::ago(60.), "1 min ago");
        assert_eq!(super::ago(7_300.), "2 hr ago");
        assert_eq!(super::ago(3. * 86_400.), "3 days ago");
        assert_eq!(super::ago(13. * 86_400.), "1 wk ago");
        assert_eq!(super::ago(40. * 86_400.), "1 mo ago");
        assert_eq!(super::ago(800. * 86_400.), "2 yr ago");
    }
}
