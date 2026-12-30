//! A drawn viewer that holds a draft, when the app quits or its session ends.

use super::*;
use crate::{CompositionState, WindowEvent, platform::quits};
use gh_backend::{Completion, Scope, ScopeId, Ticket};
use gpui::{TestAppContext, VisualTestContext};
use platform_composition_core::dashboard::Authority;
use pull_request_feature_ui::host::drawn_host;
use std::{cell::RefCell, io, path::Path, rc::Rc, sync::Arc};

struct Idle;

impl gh_backend::Backend for Idle {
    fn open(&self, _: Scope) -> Option<ScopeId> {
        Some(ScopeId(1))
    }
    fn submit(
        &mut self,
        _: ScopeId,
        _: Option<Authority>,
        _: serde_json::Value,
        _: Completion,
    ) -> Option<Ticket> {
        None
    }
    fn cancel(&self, _: Ticket) {}
    fn close(&self, _: ScopeId) {}
    fn shutdown(&self) {}
}

struct NoFiles;

impl gh_platform::Storage for NoFiles {
    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::NotFound.into())
    }
    fn replace(&self, _: &Path, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
}

/// The commands of a drawn viewer, none of which does anything here.
fn commands() -> Commands {
    Commands {
        handle: |_, _| None,
        sheet_action: Rc::new(|_, _, _, _| {}),
        drive: Rc::new(|_, _| {}),
        open_browser: Rc::new(|_, _| {}),
        open_link: Rc::new(|_, _| {}),
        set_task: Rc::new(|_, _, _| {}),
        open_review: |_, _| {},
        resume_review: Rc::new(|_, _| {}),
        change_lifecycle: Rc::new(|_, _, _| {}),
        resolve_thread: Rc::new(|_, _, _| {}),
        react: Rc::new(|_, _, _, _| {}),
        delete_comment: Rc::new(|_, _, _| {}),
        rename: Rc::new(|_, _, _, _| {}),
        read_actions: Rc::new(|_, _, _| {}),
        appearance: || (false, true),
        compare_names: str::cmp,
        show_menu: |_, _, _, _, _| {},
        mount_text_field: |_, _, _, _| None,
        set_viewed: Rc::new(|_, _, _| {}),
        line_comment: |_, _, _, _| {},
        submit_picker: Rc::new(|_, _| {}),
        failure: |_| String::new(),
        native_host: drawn_host(),
    }
}

type Composition = crate::Composition;

/// A composition and one viewer window with `draft`, as the only entry of the app.
fn open_drafting(draft: &str, cx: &mut TestAppContext) -> (Composition, WindowHandle<Viewer>) {
    let composition = Rc::new_cyclic(|weak| {
        RefCell::new(CompositionState::test(
            Default::default(),
            backend::Backend::new(weak.clone(), Box::new(Idle)),
            Arc::new(NoFiles),
        ))
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let scope = cx.update(|cx| backend::open_viewer(&composition, &link.address, cx));
    let mut state = State::new(link);
    state.open_comment();
    state.writes.edit_body(draft.into());
    state.writes.dismiss();
    cx.update(|cx| cx.set_global(commands()));
    let window = cx.add_window(|_, cx| {
        let [focus, document, footer] = [(); 3].map(|()| cx.focus_handle());
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.update(|cx| {
        let entry = Entry {
            id: 1,
            transport: Transport::Scoped(scope.unwrap()),
            handle: Some(window),
            pending: Vec::new(),
        };
        let entries = BTreeMap::from([("open".to_owned(), entry)]);
        cx.set_global(Windows {
            entries,
            ..Default::default()
        });
    });
    (composition, window)
}

#[gpui::test]
fn quit_in_the_tray_menu_asks_about_a_draft(cx: &mut TestAppContext) {
    let (_composition, window) = open_drafting("Keep me", cx);
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_accessibility_activation();
    assert!(cx.update(|cx| quits(&WindowEvent::Quit, cx)));
    cx.run_until_parked();
    let tree = visual.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Quit and discard your comment draft?"));
}

#[gpui::test]
fn a_viewer_with_a_draft_outlives_its_session_without_a_scope(cx: &mut TestAppContext) {
    for draft in ["Keep me", " "] {
        let (composition, window) = open_drafting(draft, cx);
        let written = !draft.trim().is_empty();
        cx.update(|cx| {
            let entry = cx.global_mut::<Windows>().entries.remove("open").unwrap();
            let left = keep_drafting(&composition, "open".into(), entry, cx);
            assert_eq!(left.is_none(), written);
            let kept = cx.global::<Windows>().entries.get("ended:1");
            assert_eq!(kept.is_some(), written);
            assert!(kept.is_none_or(|entry| matches!(entry.transport, Transport::Ended)));
        });
        let ended = window.read_with(cx, |viewer, _| viewer.state.ended);
        assert_eq!(ended.unwrap(), written);
    }
}
