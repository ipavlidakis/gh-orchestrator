use super::*;
use crate::{AppWindow, CompositionState, ShellHost, WindowEvent};
use gh_backend::{Completion, Success, Ticket};
use gh_design_system::{GpuiMenus, IconSource, MenuPort, octicons::Octicons};
use gh_platform::{Appearance, Platform, WebUrl};
use gpui::{SystemNotificationResponse, TestAppContext, Window};
use platform_composition_core::dashboard::Authority;
use std::{io, path::Path, sync::Arc};

/// Reads the body of a notification as markup, as most Linux services do.
struct Shell;

impl ShellHost for Shell {
    fn icons(&self) -> &'static dyn IconSource {
        &Octicons
    }
    fn menu_port(&self) -> &'static dyn MenuPort {
        &GpuiMenus
    }
    fn install_menus(&self, _: Vec<gpui::Menu>, _: &mut App) {}
    fn install(&self, _: Box<dyn Fn(WindowEvent)>) {}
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
    fn markup_probe(&self) -> fn() -> bool {
        || true
    }
}

type Opened = Rc<RefCell<Vec<String>>>;

struct Browser(Opened);

impl Platform for Browser {
    fn open_url(&self, url: &WebUrl) {
        self.0.borrow_mut().push(url.argument().to_owned());
    }
    fn appearance(&self) -> Appearance {
        Appearance {
            dark: false,
            solid: true,
        }
    }
    fn set_dock_visible(&self, _: bool) {}
    fn set_login_enabled(&self, _: bool) {}
    fn compare_names(&self, left: &str, right: &str) -> std::cmp::Ordering {
        left.cmp(right)
    }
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

/// The `synchronize` request that waits.
type Waiting = Rc<RefCell<Option<Completion>>>;

struct Host(Waiting);

impl gh_backend::Backend for Host {
    fn open(&self, _: Scope) -> Option<ScopeId> {
        Some(ScopeId(9))
    }
    fn submit(
        &mut self,
        _: ScopeId,
        _: Option<Authority>,
        _: Value,
        completion: Completion,
    ) -> Option<Ticket> {
        *self.0.borrow_mut() = Some(completion);
        Some(Ticket(1))
    }
    fn cancel(&self, _: Ticket) {}
    fn close(&self, _: ScopeId) {}
    fn shutdown(&self) {}
}

fn start(cx: &mut TestAppContext) -> (Composition, Waiting, Opened) {
    let (waiting, opened) = (Waiting::default(), Opened::default());
    let host = Host(waiting.clone());
    let composition = Rc::new_cyclic(|weak| {
        RefCell::new(CompositionState::test(
            Default::default(),
            crate::backend::Backend::new(weak.clone(), Box::new(host)),
            Arc::new(NoFiles),
        ))
    });
    platform::install_shell(&Shell);
    platform::install_services(Box::new(Browser(opened.clone())));
    cx.update(|cx| {
        platform::keep(cx);
        // Without one GPUI shows nothing.
        cx.set_app_identity("fixture", "Fixture");
        install(&composition, cx);
    });
    (composition, waiting, opened)
}

fn sign_in(composition: &Composition) {
    let status = BackendStatus::Ready(Authority([1; 16]));
    // Its effects load the dashboard, which this test does not run.
    let _effects = composition
        .borrow_mut()
        .frontend
        .dispatch(Event::BackendChanged(status));
}

/// Answers the waiting request with these notices.
fn deliver(waiting: &Waiting, notices: Vec<Value>) {
    let completion = waiting.borrow_mut().take().expect("a waiting request");
    let reply = json!({"feed": {"_0": {"notifications": notices, "changed": true}}});
    let success = Success {
        authority: None,
        reply,
    };
    completion(Ticket(1), Message::Success(success), None);
}

fn approval(revision: u64, url: &str) -> Value {
    json!({
        "revision": revision, "trigger": "approval", "repository": "owner/name",
        "number": 7, "title": "<b>& title", "url": url,
    })
}

const PAGE: &str = "https://github.com/owner/name/pull/7";

fn click(tag: &str, cx: &mut TestAppContext) {
    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: tag.to_owned().into(),
        action_id: None,
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_notice_is_shown_and_its_click_opens_the_page(cx: &mut TestAppContext) {
    let (composition, waiting, opened) = start(cx);
    sign_in(&composition);
    let scope = Uuid::new_v4();
    cx.update(|_| activate(&composition, Some(scope)));
    deliver(
        &waiting,
        vec![approval(1, PAGE), approval(2, "file:///etc/hosts")],
    );
    cx.run_until_parked();
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0].title, "owner/name");
    assert_eq!(shown[0].body, "PR #7 approved 👍\n&lt;b&gt;&amp; title");
    click(&shown[1].tag, cx);
    assert!(opened.borrow().is_empty(), "only a web address opens");
    click(&shown[0].tag, cx);
    assert_eq!(*opened.borrow(), [PAGE]);
}

#[gpui::test]
fn only_the_last_notices_stay_openable(cx: &mut TestAppContext) {
    let (composition, waiting, opened) = start(cx);
    sign_in(&composition);
    cx.update(|_| activate(&composition, Some(Uuid::new_v4())));
    let notices = (0..=OPENABLE as u64).map(|revision| approval(revision, PAGE));
    deliver(&waiting, notices.collect());
    cx.run_until_parked();
    let shown = cx.shown_system_notifications();
    click(&shown[0].tag, cx);
    assert!(opened.borrow().is_empty());
    click(&shown[OPENABLE].tag, cx);
    assert_eq!(opened.borrow().len(), 1);
}

#[gpui::test]
fn nothing_is_shown_when_signed_out_or_for_an_old_scope(cx: &mut TestAppContext) {
    let (composition, waiting, _) = start(cx);
    cx.update(|_| activate(&composition, Some(Uuid::new_v4())));
    deliver(&waiting, vec![approval(1, PAGE)]);
    cx.run_until_parked();
    assert!(cx.shown_system_notifications().is_empty());

    sign_in(&composition);
    let old = waiting.borrow_mut().take().expect("it asks again");
    cx.update(|_| activate(&composition, None));
    *waiting.borrow_mut() = Some(old);
    deliver(&waiting, vec![approval(2, PAGE)]);
    cx.run_until_parked();
    assert!(cx.shown_system_notifications().is_empty());
    assert!(waiting.borrow().is_none(), "it asks no more");
}
