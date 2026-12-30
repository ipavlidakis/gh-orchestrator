//! A fake watcher, as a panel provides it. These need a session bus of their own:
//! `dbus-run-session -- cargo test -p gh_platform_linux`.

use super::*;
use std::{
    sync::{
        Mutex,
        mpsc::{Receiver, channel},
    },
    time::Duration,
};
use zbus::{connection::Builder, object_server::SignalEmitter};

struct Watcher {
    host: bool,
    items: Arc<Mutex<Vec<String>>>,
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: String) {
        self.items.lock().unwrap().push(service);
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        self.host
    }
    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

fn watcher(host: bool) -> (Connection, Arc<Mutex<Vec<String>>>) {
    let items = Arc::<Mutex<Vec<String>>>::default();
    let watcher = Watcher {
        host,
        items: items.clone(),
    };
    let connection = block_on(async {
        Builder::session()
            .serve_at(WATCHER_PATH, watcher)
            .name(WATCHER)
            .build()
            .await
            .expect("a private session bus")
    });
    (connection, items)
}

fn next(events: &Receiver<TrayEvent>) -> TrayEvent {
    events
        .recv_timeout(Duration::from_secs(10))
        .expect("a tray event")
}

#[test]
fn the_item_follows_the_watcher_and_its_clicks_arrive() {
    let (sender, events) = channel();
    let app = block_on(async { Builder::session().build().await }).expect("a session bus");
    let name = app.unique_name().unwrap().to_string();
    serve(
        app,
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    );
    // No watcher yet.
    assert_eq!(next(&events), TrayEvent::Present(false));

    // A watcher without a panel takes the item, then a panel appears.
    let (first, items) = watcher(false);
    block_on(async {
        let watcher = first
            .object_server()
            .interface::<_, Watcher>(WATCHER_PATH)
            .await
            .unwrap();
        while items.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
        watcher.get_mut().await.host = true;
        Watcher::status_notifier_host_registered(watcher.signal_emitter())
            .await
            .unwrap();
    });
    assert_eq!(next(&events), TrayEvent::Present(true));
    assert_eq!(*items.lock().unwrap(), std::slice::from_ref(&name));

    for method in ["Activate", "SecondaryActivate", "ContextMenu"] {
        block_on(first.call_method(
            Some(name.as_str()),
            ITEM_PATH,
            Some("org.kde.StatusNotifierItem"),
            method,
            &(1, 2),
        ))
        .unwrap();
        assert_eq!(next(&events), TrayEvent::Click, "{method}");
    }

    // The watcher ends and another one starts: the item registers again.
    block_on(first.release_name(WATCHER)).unwrap();
    assert_eq!(next(&events), TrayEvent::Present(false));
    let (_second, items) = watcher(true);
    assert_eq!(next(&events), TrayEvent::Present(true));
    assert_eq!(*items.lock().unwrap(), [name]);
}

#[test]
fn each_pixmap_has_four_bytes_for_each_pixel() {
    for (width, height, pixels) in pixmaps() {
        assert_eq!(pixels.len(), (width * height * 4) as usize);
    }
}
