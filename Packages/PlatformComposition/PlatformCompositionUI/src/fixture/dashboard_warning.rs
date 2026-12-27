use super::{Event, RECOVER_NEXT_REFRESH, dispatch};
use crate::Composition;
use gpui::{AnyWindowHandle, App, MouseMoveEvent, PlatformInput, point, px};
use platform_composition_core::dashboard::DashboardWarning;
use std::sync::atomic::{AtomicBool, Ordering};

static PARTIAL_ACCESS: AtomicBool = AtomicBool::new(false);

pub(super) fn command(composition: &Composition, command: &str, cx: &mut App) -> bool {
    if let ["hover", x, y] = command.split_whitespace().collect::<Vec<_>>().as_slice()
        && let (Ok(x), Ok(y)) = (x.parse(), y.parse())
    {
        let dashboard = composition.borrow().dashboard;
        if let Some(window) = dashboard {
            AnyWindowHandle::from(window)
                .update(cx, |_, window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: point(px(x), px(y)),
                            ..Default::default()
                        }),
                        cx,
                    );
                })
                .ok();
        }
        return true;
    }

    match command {
        "dashboard-partial" => {
            PARTIAL_ACCESS.store(true, Ordering::Relaxed);
            RECOVER_NEXT_REFRESH.store(true, Ordering::Relaxed);
            dispatch(composition, Event::Refresh, cx);
        }
        "dashboard-a11y" => {
            let dashboard = composition.borrow().dashboard;
            if let Some(window) = dashboard {
                window
                    .update(cx, |_, window, _| {
                        if let Some(tree) = window.debug_a11y_tree_json() {
                            eprintln!("dashboard a11y {tree}");
                        }
                    })
                    .ok();
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn warnings() -> Vec<DashboardWarning> {
    if PARTIAL_ACCESS.load(Ordering::Relaxed) {
        vec![DashboardWarning {
            address: None,
            message: "The example organization restricts access to this repository through its IP allow list. Your current IP address is not permitted.".into(),
        }]
    } else {
        vec![]
    }
}
