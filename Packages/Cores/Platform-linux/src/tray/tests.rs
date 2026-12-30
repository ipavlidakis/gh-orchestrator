//! A fake watcher, as a panel provides it. These need a session bus of their own:
//! `dbus-run-session -- cargo test -p gh_platform_linux`.

use super::*;
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        mpsc::{Receiver, channel},
    },
    time::Duration,
};
use zbus::{OwnedVariant, Structure, Variant, connection::Builder, object_server::SignalEmitter};

/// The tests share the bus and the watcher name, so they run one at a time.
static BUS: Mutex<()> = Mutex::new(());

/// How a slow or broken watcher answers the first registration.
#[derive(Clone, Copy, Debug)]
enum Answer {
    Fails,
    TooLate,
}

struct Watcher {
    first: Mutex<Option<Answer>>,
    host: bool,
    items: Arc<Mutex<Vec<String>>>,
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(&self, service: String) -> zbus::fdo::Result<()> {
        let answer = self.first.lock().unwrap().take();
        match answer {
            Some(Answer::Fails) => return Err(zbus::fdo::Error::Failed("not ready".into())),
            // No reply, so the caller gives up. To block a thread here would
            // also stop the timer of the caller.
            Some(Answer::TooLate) => std::future::pending().await,
            None => self.items.lock().unwrap().push(service),
        }
        Ok(())
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        self.host
    }
    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

fn watcher(host: bool, first: Option<Answer>) -> (Connection, Arc<Mutex<Vec<String>>>) {
    let items = Arc::<Mutex<Vec<String>>>::default();
    let watcher = Watcher {
        first: Mutex::new(first),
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

/// An app that serves its item, with a short limit for each call.
fn item() -> (Connection, String, Receiver<TrayEvent>) {
    let (sender, events) = channel();
    let app = block_on(async {
        Builder::session()
            .method_timeout(Duration::from_millis(500))
            .build()
            .await
    })
    .expect("a session bus");
    let name = app.unique_name().unwrap().to_string();
    serve(
        app.clone(),
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    );
    (app, name, events)
}

/// A dead connection ends the loop, and the next test starts without this item.
fn close(app: Connection, events: &Receiver<TrayEvent>) {
    block_on(app.close()).unwrap();
    assert_eq!(next(events), TrayEvent::Present(false));
}

#[test]
fn a_watcher_that_does_not_take_the_item_at_once_gets_it_later() {
    let _bus = BUS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    for answer in [Answer::Fails, Answer::TooLate] {
        // It is there before the app, as at login, and sends no signal.
        let (watcher, items) = watcher(true, Some(answer));
        let (app, name, events) = item();
        assert_eq!(next(&events), TrayEvent::Present(false), "{answer:?}");
        assert_eq!(next(&events), TrayEvent::Present(true), "{answer:?}");
        assert_eq!(*items.lock().unwrap(), [name], "{answer:?}");
        close(app, &events);
        block_on(watcher.release_name(WATCHER)).unwrap();
    }
}

#[test]
fn the_item_follows_the_watcher_and_its_clicks_arrive() {
    let _bus = BUS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let (app, name, events) = item();
    // No watcher yet.
    assert_eq!(next(&events), TrayEvent::Present(false));

    // A watcher without a panel takes the item, then a panel appears.
    let (first, items) = watcher(false, None);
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
    let (second, items) = watcher(true, None);
    assert_eq!(next(&events), TrayEvent::Present(true));
    assert_eq!(*items.lock().unwrap(), [name]);
    close(app, &events);
    block_on(second.release_name(WATCHER)).unwrap();
}

#[test]
fn each_pixmap_has_four_bytes_for_each_pixel() {
    for (width, height, pixels) in pixmaps() {
        assert_eq!(pixels.len(), (width * height * 4) as usize);
    }
}

#[test]
fn the_menu_lists_three_entries_and_reports_the_chosen_one() {
    let _bus = BUS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let (app, name, events) = item();
    assert_eq!(next(&events), TrayEvent::Present(false));
    let (panel, _) = watcher(true, None);
    assert_eq!(next(&events), TrayEvent::Present(true));
    let call = |method: &str, body: &(i32, &str, Variant<'_>, u32)| {
        block_on(panel.call_method(
            Some(name.as_str()),
            MENU_PATH,
            Some("com.canonical.dbusmenu"),
            method,
            body,
        ))
    };

    let reply = block_on(panel.call_method(
        Some(name.as_str()),
        MENU_PATH,
        Some("com.canonical.dbusmenu"),
        "GetLayout",
        &(0, -1, Vec::<String>::new()),
    ))
    .unwrap();
    type Entry = (i32, HashMap<String, OwnedVariant>, Vec<OwnedVariant>);
    let (_, (_, _, children)): (u32, Entry) = reply.body().deserialize().unwrap();
    let labels: Vec<String> = children
        .into_iter()
        .map(|child| {
            let (_, mut own, _) = Entry::try_from(Structure::try_from(child).unwrap()).unwrap();
            String::try_from(own.remove("label").unwrap()).unwrap()
        })
        .collect();
    assert_eq!(labels, TrayCommand::MENU.map(TrayCommand::label));

    for (id, command) in (1..).zip(TrayCommand::MENU) {
        call("Event", &(id, "clicked", Variant::from(0), 0)).unwrap();
        assert_eq!(next(&events), TrayEvent::Menu(command));
    }
    // Opening and closing choose nothing, and an unknown id is an error.
    call("Event", &(1, "opened", Variant::from(0), 0)).unwrap();
    assert!(call("Event", &(9, "clicked", Variant::from(0), 0)).is_err());
    assert!(events.try_recv().is_err());
    close(app, &events);
    block_on(panel.release_name(WATCHER)).unwrap();
}
