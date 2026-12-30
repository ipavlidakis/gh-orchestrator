//! Quit in the tray menu, with a draft in a viewer window.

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
        open_review: |_, _| {},
        resume_review: Rc::new(|_, _| {}),
        change_lifecycle: Rc::new(|_, _, _| {}),
        resolve_thread: Rc::new(|_, _, _| {}),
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

#[gpui::test]
fn quit_in_the_tray_menu_asks_about_a_draft(cx: &mut TestAppContext) {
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
    state.writes.edit_body("Keep me".into());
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
        let entries = BTreeMap::from([("draft".to_owned(), entry)]);
        cx.set_global(Windows {
            entries,
            ..Default::default()
        });
    });
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_accessibility_activation();
    assert!(cx.update(|cx| quits(&WindowEvent::Quit, cx)));
    cx.run_until_parked();
    let tree = visual.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Quit and discard your comment draft?"));
}
