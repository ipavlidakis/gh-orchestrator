use super::*;
use crate::view::native_diff::tests::test_commands;
use crate::view::{State, Viewer};
use gh_backend::public_pictures::Picture;
use gh_presentation::Link;
use gpui::TestAppContext;
use std::{
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};

/// One transparent pixel, which takes four bytes when it is decoded.
fn pixel() -> Picture {
    Picture {
        png: b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0bIDATx\x9cc`\0\x02\0\0\x05\0\x01z^\xab?\0\0\0\0IEND\xaeB`\x82"
            .to_vec(),
        width: 1,
        height: 1,
    }
}

fn image(shots: &Shots, address: &str) -> Arc<Image> {
    match shots.get(address) {
        Shot::Loaded { image, .. } => image,
        Shot::Loading | Shot::Failed => panic!("{address} is not loaded"),
    }
}

static ASKED: AtomicUsize = AtomicUsize::new(0);

#[test]
fn more_than_the_limit_in_view_is_asked_once() {
    let shots = Shots {
        limit: 8,
        ..Shots::new(1, |_, _| {
            ASKED.fetch_add(1, Ordering::Relaxed);
        })
    };
    let addresses: Vec<_> = (0..18).map(|index| index.to_string()).collect();
    let mut loaded = 0;
    for _ in 0..4 {
        shots.next_frame();
        let waiting: Vec<_> = addresses
            .iter()
            .filter(|address| matches!(shots.get(address), Shot::Loading))
            .collect();
        for address in waiting {
            shots.set(address, Some(pixel()));
        }
        loaded = addresses
            .iter()
            .filter(|address| matches!(shots.get(address), Shot::Loaded { .. }))
            .count();
    }
    assert_eq!((loaded, ASKED.load(Ordering::Relaxed)), (2, 18));
}

#[test]
fn what_is_out_of_view_goes_first() {
    let shots = Shots {
        limit: 8,
        ..Default::default()
    };
    for address in ["a", "b"] {
        shots.next_frame();
        shots.get(address);
        shots.set(address, Some(pixel()));
    }
    shots.next_frame();
    shots.get("c");
    shots.set("c", Some(pixel()));
    let kept: Vec<_> = shots.shown.borrow().keys().cloned().collect();
    assert_eq!(kept, ["b", "c"]);
    assert_eq!(shots.gone.borrow().len(), 1);
}

#[gpui::test]
fn pushed_out_and_closed_pictures_are_freed(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(test_commands()));
    let window = cx.add_window(|window, cx| {
        let link = Link::parse("https://github.com/octo/repo/pull/1").expect("a link");
        let host = test_commands().native_host;
        let mut viewer = Viewer::new(
            1,
            State::new(link),
            cx.focus_handle(),
            cx.focus_handle().tab_stop(true),
            cx.focus_handle().tab_stop(true),
            host,
        );
        viewer.shots = Rc::new(Shots {
            limit: 4,
            ..Default::default()
        });
        viewer.install_focus(window, cx);
        viewer
    });
    // Loads a picture and decodes it, as a draw of it does.
    let show = |address: &'static str, cx: &mut TestAppContext| {
        let image = window
            .update(cx, |viewer, window, cx| {
                viewer.shots.get(address);
                // GPUI keys a decoded picture by its bytes. A decoder ignores
                // what follows the end of the image.
                let mut picture = pixel();
                picture.png.extend(address.bytes());
                viewer.shots.set(address, Some(picture));
                let image = image(&viewer.shots, address);
                image.clone().get_render_image(window, cx);
                image
            })
            .expect("an open window");
        cx.run_until_parked();
        assert!(cx.update(|cx| image.is_asset_cached(cx)), "{address}");
        let decoded = window.update(cx, |_, window, cx| {
            image.clone().get_render_image(window, cx).is_some()
        });
        assert!(decoded.expect("open"), "{address} decodes");
        image
    };
    let first = show("a", cx);
    // Two draws without the first picture, so it can go.
    for _ in 0..2 {
        window.update(cx, |_, _, cx| cx.notify()).expect("open");
        cx.run_until_parked();
    }
    let second = show("b", cx);
    window.update(cx, |_, _, cx| cx.notify()).expect("open");
    cx.run_until_parked();
    assert!(!cx.update(|cx| first.is_asset_cached(cx)), "pushed out");
    assert!(cx.update(|cx| second.is_asset_cached(cx)), "still shown");
    window
        .update(cx, |_, window, _| window.remove_window())
        .expect("open");
    cx.run_until_parked();
    assert!(!cx.update(|cx| second.is_asset_cached(cx)), "closed");
}
