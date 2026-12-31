//! The bar above the diff: what Files changed shows of the pull request.
use super::*;
use gh_design_system::{label, row, row_control, typography};

fn counted(count: usize, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{plural}")
}

impl Viewer {
    pub(super) fn diff_bar(&self, p: Palette) -> Div {
        let id = self.id;
        let text = |text: String| label(text, typography::METADATA, p.secondary).flex_none();
        let dot = || text("·".into());
        let bar = row()
            .h(px(34.))
            .px(px(12.))
            .gap(px(8.))
            .flex_none()
            .overflow_hidden()
            .whitespace_nowrap()
            .bg(p.content)
            .border_b_1()
            .border_color(p.border);
        let bar = bar.child(self.commit_button(p));
        // Before the files arrive, only the summary knows their number.
        let loaded = self.state.files.paging.loaded;
        let summary = self.state.summary.as_ref();
        let counted_files = summary.and_then(|summary| summary.changed_files);
        let Some(total) = (if loaded {
            Some(self.state.changed_files)
        } else {
            counted_files.map(|count| count as usize)
        }) else {
            return bar;
        };
        let files = match &self.state.commits.choice {
            Some(choice) => choice.loaded.then_some(choice.diff.changed_files),
            None => Some(total),
        };
        let hidden = self.sidebar.tests_hidden;
        let show_tests = (hidden > 0).then(|| {
            let shown = format!("{} hidden", counted(hidden, "test file"));
            let name = format!("{shown}. Show test files");
            row_control("viewer-show-tests", name, p, move |cx| {
                update(id, cx, |view| view.sidebar.set_hide_tests(false));
            })
            .flex_none()
            .px(px(4.))
            .child(label(shown, typography::METADATA, p.foreground).underline())
        });
        bar.children(files.map(|files| text(counted(files, "file"))))
            .children(
                show_tests.map(|button| row().flex_none().gap(px(8.)).child(dot()).child(button)),
            )
            .children(loaded.then(|| {
                // The tree can be the one of a commit, which has no viewed files.
                let rows = self.state.files.rows.iter();
                let viewed = rows.filter(|file| file.viewer_viewed_state == "VIEWED");
                let viewed = format!("{} / {total} viewed", viewed.count());
                row()
                    .flex_none()
                    .gap(px(8.))
                    .child(dot())
                    .child(text(viewed))
            }))
    }
}
