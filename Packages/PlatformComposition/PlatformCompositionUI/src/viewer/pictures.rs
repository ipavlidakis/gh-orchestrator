//! Loads the profile pictures of the drawn viewer and hands them to its windows.

use gh_backend::public_pictures::PictureCache;
use gpui::{App, Global};
use pull_request_feature_ui::commands::{handle, update};
use std::collections::VecDeque;

#[derive(Default)]
struct Pictures(PictureCache);

/// The pictures of bodies that wait, and how many are being read. They are
/// kept by their viewer only.
#[derive(Default)]
struct Bodies {
    queue: VecDeque<(u64, String)>,
    running: usize,
}

impl Global for Bodies {}

/// The requests that run at one time.
const PARALLEL: usize = 4;

impl Global for Pictures {}

/// Asks for one picture. The viewer learns of it as of an `avatar` event.
pub(super) fn load(id: u64, address: &str) {
    let address = address.to_owned();
    // The viewer asks while it draws itself, so the answer waits.
    crate::platform::later(
        move |cx| match cx.default_global::<Pictures>().0.want(id, &address) {
            Some(png) => deliver(id, address, png, cx),
            None => start(cx),
        },
    );
}

fn deliver(id: u64, address: String, png: Vec<u8>, cx: &mut App) {
    update(id, cx, |viewer| viewer.set_avatar(address, png));
}

fn start(cx: &mut App) {
    let Some(source) = crate::platform::shell().pictures() else {
        return;
    };
    while let Some(address) = cx.default_global::<Pictures>().0.start() {
        let (source, wanted) = (source.clone(), address.clone());
        let read = cx
            .background_executor()
            .spawn(async move { source.avatar(&wanted) });
        cx.spawn(async move |cx| {
            let png = read.await;
            cx.update(|cx| finish(address, png, cx));
        })
        .detach();
    }
}

fn finish(address: String, png: Option<Vec<u8>>, cx: &mut App) {
    let waiting = cx
        .default_global::<Pictures>()
        .0
        .finish(&address, png.as_deref());
    if let Some(png) = png {
        for id in waiting {
            deliver(id, address.clone(), png.clone(), cx);
        }
    }
    start(cx);
}

pub(super) fn load_image(id: u64, address: &str) {
    let address = address.to_owned();
    crate::platform::later(move |cx| {
        cx.default_global::<Bodies>().queue.push_back((id, address));
        start_images(cx);
    });
}

fn start_images(cx: &mut App) {
    let Some(source) = crate::platform::shell().pictures() else {
        return;
    };
    loop {
        let bodies = cx.default_global::<Bodies>();
        if bodies.running >= PARALLEL {
            return;
        }
        let Some((id, address)) = bodies.queue.pop_front() else {
            return;
        };
        // A closed window wants nothing.
        if handle(id, cx).is_none() {
            continue;
        }
        cx.default_global::<Bodies>().running += 1;
        let (source, wanted) = (source.clone(), address.clone());
        let read = cx
            .background_executor()
            .spawn(async move { source.image(&wanted) });
        cx.spawn(async move |cx| {
            let picture = read.await;
            cx.update(|cx| {
                cx.default_global::<Bodies>().running -= 1;
                let (mut dropped, mut reread) = (Vec::new(), false);
                update(id, cx, |viewer| {
                    (dropped, reread) = viewer.set_image(&address, picture);
                });
                for image in dropped {
                    image.remove_asset(cx);
                }
                if reread {
                    update(id, cx, pull_request_feature_ui::Viewer::refresh);
                }
                start_images(cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
