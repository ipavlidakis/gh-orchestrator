//! Loads the profile pictures of the drawn viewer and hands them to its windows.

use gh_backend::public_pictures::PictureCache;
use gpui::{App, Global};
use pull_request_feature_ui::commands::update;

#[derive(Default)]
struct Pictures(PictureCache);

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

#[cfg(test)]
mod tests;
