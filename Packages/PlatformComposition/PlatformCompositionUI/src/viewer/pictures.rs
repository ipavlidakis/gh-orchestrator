//! Loads the profile pictures of the drawn viewer, a few at a time, and keeps
//! them in memory for its windows.

use super::super::update;
use gpui::{App, Global};
use std::collections::{HashMap, VecDeque};

/// The requests that run at one time.
const PARALLEL: usize = 4;
/// ponytail: the whole cache is dropped when it is full. An entry is a few
/// kilobytes, so use a least recently used order only if the limit is met.
const KEPT: usize = 512;

enum Entry {
    /// The windows that wait.
    Loading(Vec<u64>),
    /// `None` leaves the initial. It is not asked again.
    Done(Option<Vec<u8>>),
}

#[derive(Default)]
struct Pictures {
    entries: HashMap<String, Entry>,
    queue: VecDeque<String>,
    running: usize,
}

impl Global for Pictures {}

/// Asks for one picture. The viewer learns of it as of an `avatar` event.
pub(super) fn load(id: u64, address: &str) {
    let address = address.to_owned();
    // The viewer asks while it draws itself, so the answer waits.
    crate::platform::update(move |cx| {
        let pictures = cx.default_global::<Pictures>();
        match pictures.entries.get_mut(&address) {
            Some(Entry::Loading(waiting)) => waiting.push(id),
            Some(Entry::Done(png)) => {
                if let Some(png) = png.clone() {
                    deliver(id, address, png, cx);
                }
            }
            None => {
                pictures
                    .entries
                    .insert(address.clone(), Entry::Loading(vec![id]));
                pictures.queue.push_back(address);
                start(cx);
            }
        }
    });
}

fn deliver(id: u64, address: String, png: Vec<u8>, cx: &mut App) {
    update(id, cx, |viewer| viewer.set_avatar(address, png));
}

fn start(cx: &mut App) {
    let Some(source) = crate::platform::shell().pictures() else {
        return;
    };
    loop {
        let pictures = cx.default_global::<Pictures>();
        if pictures.running >= PARALLEL {
            return;
        }
        let Some(address) = pictures.queue.pop_front() else {
            return;
        };
        pictures.running += 1;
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
    let pictures = cx.default_global::<Pictures>();
    pictures.running -= 1;
    if pictures.entries.len() > KEPT {
        pictures
            .entries
            .retain(|_, entry| matches!(entry, Entry::Loading(_)));
    }
    let done = Entry::Done(png.clone());
    if let Some(Entry::Loading(waiting)) = pictures.entries.insert(address.clone(), done)
        && let Some(png) = png
    {
        for id in waiting {
            deliver(id, address.clone(), png.clone(), cx);
        }
    }
    start(cx);
}
