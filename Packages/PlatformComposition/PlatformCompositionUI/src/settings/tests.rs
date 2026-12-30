//! The Settings view as Linux and Windows show it, with the keys of the app.

use super::*;
use crate::{AppWindow, CompositionState, shell::ShellHost, updater};
use gh_backend::{Backend, Completion, Scope, ScopeId, Ticket};
use gh_design_system::{GpuiMenus, IconSource, MenuPort, octicons::Octicons};
use gh_platform::{Appearance, Platform, Storage, WebUrl};
use gpui::{TestAppContext, VisualTestContext};
use platform_composition_core::dashboard::Authority;
use platform_composition_core::frontend::Frontend;
use platform_composition_core::settings::OpenDestination;
use std::{
    cell::{Cell, RefCell},
    io,
    path::Path,
    rc::Rc,
    sync::Arc,
};

/// A system without native features, such as Linux.
struct Shell;

impl ShellHost for Shell {
    fn icons(&self) -> &'static dyn IconSource {
        &Octicons
    }
    fn menu_port(&self) -> &'static dyn MenuPort {
        &GpuiMenus
    }
    fn install_menus(&self, _: Vec<gpui::Menu>, _: &mut App) {}
    fn install(&self, _: Box<dyn Fn(crate::WindowEvent)>) {}
    fn watch(&self, _: &Window, _: &AppWindow, _: &mut App) {}
    fn visible(&self, _: &Window) -> bool {
        true
    }
    fn show_dashboard(&self, _: &Window, show: bool, _: f32, _: bool) -> bool {
        show
    }
    fn resize_dashboard(&self, _: &mut Window, _: f32) {}
    fn show_settings(&self, _: &Window) {}
    fn activate_settings(&self, _: &Window) {}
}

struct Login {
    enabled: Rc<Cell<bool>>,
    changes: Rc<Cell<usize>>,
}

impl Platform for Login {
    fn open_url(&self, _: &WebUrl) {}
    fn appearance(&self) -> Appearance {
        Appearance {
            dark: false,
            solid: true,
        }
    }
    fn set_dock_visible(&self, _: bool) {}
    fn set_login_enabled(&self, enabled: bool) {
        self.enabled.set(enabled);
        self.changes.set(self.changes.get() + 1);
    }
    fn login_state(&self) -> Option<io::Result<bool>> {
        Some(Ok(self.enabled.get()))
    }
    fn compare_names(&self, left: &str, right: &str) -> std::cmp::Ordering {
        left.cmp(right)
    }
}

struct Idle;

impl Backend for Idle {
    fn open(&self, _: Scope) -> Option<ScopeId> {
        None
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

struct Discard;

impl Storage for Discard {
    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::NotFound.into())
    }
    fn replace(&self, _: &Path, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
}

fn open(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<Settings>,
    Rc<Cell<usize>>,
    &mut VisualTestContext,
) {
    let changes = Rc::new(Cell::new(0));
    let login = Login {
        enabled: Rc::default(),
        changes: changes.clone(),
    };
    let composition = Rc::new_cyclic(|weak| {
        RefCell::new(CompositionState {
            frontend: Frontend::new(Default::default()),
            backend: backend::Backend::new(weak.clone(), Box::new(Idle)),
            account: None,
            cli_failure: None,
            diagnostics: Vec::new(),
            app_timeline: Default::default(),
            settings_path: "settings.json".into(),
            settings_storage: Arc::new(Discard),
            settings_read_error: None,
            dashboard: None,
            opening_dashboard: false,
            settings: None,
            opening_settings: false,
            notification_permission: Default::default(),
            dashboard_height: 152.,
            #[cfg(feature = "render-fixture")]
            synthetic: false,
        })
    });
    cx.update(|cx| {
        platform::install_shell(&Shell);
        platform::install_services(Box::new(login));
        gh_design_system::set_icon_source(&Octicons);
        crate::keys::bind(true, cx);
        updater::start_idle(cx);
    });
    let (view, cx) = cx.add_window_view(|window, cx| {
        let settings = Settings::new(window, cx, composition);
        settings.focus(window, cx);
        settings
    });
    // The first pane takes the focus on the frame after the window opens.
    cx.run_until_parked();
    cx.update(|window, cx| window.focus_next(cx));
    cx.run_until_parked();
    (view, changes, cx)
}

#[gpui::test]
fn the_sidebar_is_one_tab_stop(cx: &mut TestAppContext) {
    let (view, changes, cx) = open(cx);
    let mut after = |keys: &str| {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        let pane = cx.read(|cx| view.read(cx).navigation.selected().title());
        let tab = cx.update(|window, cx| {
            view.read(cx)
                .tabs
                .iter()
                .position(|tab| tab.is_focused(window))
        });
        (pane, tab)
    };
    assert_eq!(after("up"), ("General", Some(0)));
    assert_eq!(after("down down down down"), ("Diagnostics", Some(3)));
    assert_eq!(after("up up"), ("GitHub", Some(1)));
    assert_eq!(after("up"), ("General", Some(0)));
    // Tab leaves the sidebar, and Shift-Tab returns to the selected tab.
    assert_eq!(after("tab"), ("General", None));
    assert_eq!(after("shift-tab"), ("General", Some(0)));
    // The first control of the pane is Start at login.
    assert_eq!(after("tab"), ("General", None));
    assert_eq!(changes.get(), 0);
    after("space");
    assert_eq!(changes.get(), 1, "one change of the system for one press");
}

#[gpui::test]
fn a_person_can_choose_the_view_of_the_app(cx: &mut TestAppContext) {
    let (view, _, cx) = open(cx);
    let mut after = |keys: &str| {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        cx.read(|cx| {
            let composition = view.read(cx).composition.borrow();
            composition.frontend.settings().open_destination
        })
    };
    // The browser, until a person chooses. The control follows Start at login.
    assert_eq!(after("tab tab"), OpenDestination::Browser);
    assert_eq!(after("right"), OpenDestination::InApp);
    assert_eq!(after("left"), OpenDestination::Browser);
}
