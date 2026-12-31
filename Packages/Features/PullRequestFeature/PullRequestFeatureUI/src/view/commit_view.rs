//! One commit in Files changed: its menu, its own tree and diff, and its states.
use super::*;
use gh_design_system::{control, icon, label, typography};
use gh_presentation::menu::{Menu, MenuEntry};
use gpui::{AnyElement, Bounds, Entity, Pixels};
use pull_request_feature_core::state::COMMIT_LIMIT;
use std::{cell::Cell, rc::Rc};

/// The characters of a commit message in the menu.
const MESSAGE: usize = 60;

#[derive(Default)]
pub(super) struct CommitView {
    /// The commit whose tree and diff are in the view.
    shown: Option<String>,
    /// The tree and the diff of the pull request, while a commit is shown.
    parked: Option<(Sidebar, Option<Entity<native_diff::NativeDiff>>)>,
    /// The menu opens when the list is here.
    wanted: bool,
    /// The diff of the pull request came back, and takes its files again.
    restored: bool,
    anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
}

fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

impl Viewer {
    /// Gives each commit a tree and a diff of its own, and brings back those of the pull request.
    pub(super) fn sync_commit_view(&mut self) {
        let chosen = self.state.commits.choice.as_ref().map(|choice| &choice.sha);
        if self.commits.shown.as_ref() == chosen {
            return;
        }
        self.commits.shown = chosen.cloned();
        let hide_tests = self.sidebar.hides_tests();
        if let Some((sidebar, diff)) = self.commits.parked.take() {
            (self.sidebar, self.native_diff) = (sidebar, diff);
            self.sidebar.set_hide_tests(hide_tests);
        }
        if self.commits.shown.is_some() {
            let mut sidebar = Sidebar::default();
            sidebar.set_hide_tests(hide_tests);
            let parked = std::mem::replace(&mut self.sidebar, sidebar);
            self.commits.parked = Some((parked, self.native_diff.take()));
        }
        self.commits.restored = self.commits.shown.is_none();
    }

    /// The button that chooses a commit. The list is read when it is first pressed.
    pub(super) fn commit_button(&self, p: Palette) -> Div {
        let id = self.id;
        let text = match &self.state.commits.choice {
            Some(choice) => format!("Commit {}", short(&choice.sha)),
            None => "All commits".into(),
        };
        let loading = self.commits.wanted && self.state.loading(&Resource::Commits);
        let text = if loading {
            "Loading commits…".into()
        } else {
            text
        };
        let layout = self.commits.anchor.clone();
        div()
            .relative()
            .flex_none()
            .child(
                control("viewer-commits", text, p, move |cx| {
                    update(id, cx, |view| {
                        view.commits.wanted = true;
                        view.state.load_commits();
                    });
                })
                .min_h(px(24.))
                .gap(px(6.))
                .child(icon("chevron.down", p.secondary).points(12)),
            )
            .child(
                canvas(
                    move |bounds, _, _| layout.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }

    fn open_commit_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.errors.contains_key(&Resource::Commits) {
            self.commits.wanted = false;
        }
        let Some(anchor) = self.commits.anchor.get() else {
            return;
        };
        if !self.commits.wanted || !self.state.commits.loaded {
            return;
        }
        self.commits.wanted = false;
        let current = self.commits.shown.as_deref();
        let mut entries = vec![
            menus::item("all", "All commits", current.is_none()),
            MenuEntry::Separator,
        ];
        let rows = &self.state.commits.rows;
        if rows.len() >= COMMIT_LIMIT {
            let limit = format!("GitHub lists at most {COMMIT_LIMIT} commits");
            entries.push(MenuEntry::Section(limit));
        }
        entries.extend(rows.iter().map(|commit| {
            let mut message: String = commit.message.chars().take(MESSAGE).collect();
            if message.len() < commit.message.len() {
                message.push('…');
            }
            let title = format!("{message}  {}", short(&commit.sha));
            menus::item(commit.sha.clone(), title, current == Some(&commit.sha))
        }));
        let model = Menu {
            title: "Commits".into(),
            entries,
        };
        let id = self.id;
        window.defer(cx, move |window, cx| {
            let complete = move |choice: Option<String>, cx: &mut App| {
                if let Some(choice) = choice {
                    update(id, cx, |view| {
                        let sha = (choice != "all").then_some(choice.as_str());
                        view.state.choose_commit(sha);
                    });
                }
            };
            (commands(cx).show_menu)(&model, anchor, window, Box::new(complete), cx);
        });
    }

    /// The bar, the notes of a single commit, and the diff or what stands in its place.
    pub(super) fn diff_column(
        &mut self,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.open_commit_menu(window, cx);
        let column = gh_design_system::column()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap_0()
            .child(self.diff_bar(p))
            .children(self.commit_notes(p));
        match self.commit_placeholder(p) {
            Some(placeholder) => column.child(placeholder),
            None => {
                let diff = self.native_document(cx);
                if std::mem::take(&mut self.commits.restored) {
                    diff.update(cx, |diff, _| diff.resync());
                }
                column.child(div().flex_1().min_h_0().child(diff))
            }
        }
    }

    /// Why a list could not be read, and what one commit does not offer.
    fn commit_notes(&self, p: Palette) -> Option<Div> {
        let error = self.state.errors.get(&Resource::Commits);
        let choice = self.state.commits.choice.as_ref();
        if error.is_none() && choice.is_none() {
            return None;
        }
        let note = |text: String, color| label(text, typography::METADATA, color);
        let merge = choice.is_some_and(|choice| {
            let mut rows = self.state.commits.rows.iter();
            rows.any(|commit| commit.sha == choice.sha && commit.parents > 1)
        });
        Some(
            gh_design_system::column()
                .px(px(12.))
                .py(px(4.))
                .gap_1()
                .flex_none()
                .bg(p.content)
                .border_b_1()
                .border_color(p.border)
                .children(error.map(|error| note(error.clone(), p.danger)))
                .children(choice.map(|_| {
                    let text =
                        "One commit: comments and Viewed are off. Choose All commits to write.";
                    note(text.into(), p.secondary)
                }))
                .children(merge.then(|| {
                    note(
                        "A merge commit, compared with its first parent.".into(),
                        p.secondary,
                    )
                })),
        )
    }

    fn commit_placeholder(&self, p: Palette) -> Option<AnyElement> {
        let choice = self.state.commits.choice.as_ref()?;
        let error = self.state.errors.get(&Resource::CommitFiles);
        let text = match error {
            Some(error) => error.clone(),
            None if !choice.loaded => "Loading the commit…".into(),
            None if choice.diff.files.rows.is_empty() => "This commit changes no files.".into(),
            None => return None,
        };
        let id = self.id;
        Some(
            gh_design_system::column()
                .flex_1()
                .min_h_0()
                .items_center()
                .bg(p.content)
                .pt(px(40.))
                .gap_2()
                .child(label(text, typography::BODY, p.secondary))
                .children(error.map(|_| {
                    control("viewer-commit-retry", "Try again", p, move |cx| {
                        update(id, cx, |view| view.state.load_commit());
                    })
                }))
                .into_any_element(),
        )
    }
}
