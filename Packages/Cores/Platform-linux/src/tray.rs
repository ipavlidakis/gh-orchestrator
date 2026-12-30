//! The StatusNotifierItem of the app: the icon in the panel of a Linux desktop.

use crate::instance::block_on;
use std::{future::poll_fn, pin::Pin, sync::Arc, task::Poll};
use zbus::{
    Connection, MatchRule, MessageStream, OwnedVariant, export::futures_core::Stream, interface,
    message::Type,
};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const TITLE: &str = "GHOrchestrator";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// Whether a panel now shows the icon.
    Present(bool),
    Click,
}

type Report = Arc<dyn Fn(TrayEvent) + Send + Sync>;
/// Width, height and ARGB pixels.
type Pixmap = (i32, i32, Vec<u8>);

fn pixmaps() -> Vec<Pixmap> {
    // `icons/generate.py` writes these from the app icon.
    [
        (16, include_bytes!("../icons/icon-16.argb").as_slice()),
        (32, include_bytes!("../icons/icon-32.argb").as_slice()),
        (64, include_bytes!("../icons/icon-64.argb").as_slice()),
    ]
    .into_iter()
    .map(|(size, pixels)| (size, size, pixels.to_vec()))
    .collect()
}

struct Item(Report);

/// Every kind of click does the same. The first version has no menu.
#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    fn activate(&self, _x: i32, _y: i32) {
        (self.0)(TrayEvent::Click);
    }
    fn secondary_activate(&self, _x: i32, _y: i32) {
        (self.0)(TrayEvent::Click);
    }
    fn context_menu(&self, _x: i32, _y: i32) {
        (self.0)(TrayEvent::Click);
    }
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        "gh-orchestrator"
    }
    #[zbus(property)]
    fn title(&self) -> &str {
        TITLE
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        pixmaps()
    }
    /// An icon name, pixmaps, a title and a text.
    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        (String::new(), Vec::new(), TITLE.into(), String::new())
    }
}

/// Serves the item and registers it with each watcher that appears. It reports
/// every change on a thread of its own, starting with whether a panel shows the icon.
pub(crate) fn serve(connection: Connection, report: Report) {
    std::thread::spawn(move || {
        if let Err(error) = block_on(run(connection, &report)) {
            eprintln!("no tray icon: {error}");
        }
        report(TrayEvent::Present(false));
    });
}

async fn run(connection: Connection, report: &Report) -> zbus::Result<()> {
    connection
        .object_server()
        .at(ITEM_PATH, Item(report.clone()))
        .await?;
    // Listen before the first read, so that no change falls between them.
    let owners = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, WATCHER)
        .build()?;
    let mut owners = MessageStream::for_match_rule(owners, &connection, None).await?;
    let hosts = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(WATCHER)
        .build()?;
    let mut hosts = MessageStream::for_match_rule(hosts, &connection, None).await?;
    let (mut registered, mut reported) = (None, None);
    loop {
        let watcher = watcher(&connection).await;
        let owner = watcher.as_ref().map(|(owner, _)| owner.clone());
        if owner.is_some() && owner != registered && register(&connection).await? {
            registered = owner.clone();
        }
        if owner.is_none() {
            // The next watcher knows nothing about the item, whoever owns it.
            registered = None;
        }
        let present = owner.is_some() && owner == registered && watcher.is_some_and(|w| w.1);
        if reported != Some(present) {
            reported = Some(present);
            report(TrayEvent::Present(present));
        }
        // Any of these signals means: read the state again.
        let changed = poll_fn(|context| {
            for stream in [&mut owners, &mut hosts] {
                if let Poll::Ready(message) = Pin::new(stream).poll_next(context) {
                    return Poll::Ready(message.is_some());
                }
            }
            Poll::Pending
        })
        .await;
        if !changed {
            return Ok(());
        }
    }
}

/// The owner of the watcher name and whether it has a panel.
async fn watcher(connection: &Connection) -> Option<(String, bool)> {
    let bus = "org.freedesktop.DBus";
    let owner = connection
        .call_method(
            Some(bus),
            "/org/freedesktop/DBus",
            Some(bus),
            "GetNameOwner",
            &WATCHER,
        )
        .await
        .ok()?
        .body()
        .deserialize::<String>()
        .ok()?;
    let host = connection
        .call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(WATCHER, "IsStatusNotifierHostRegistered"),
        )
        .await
        .ok()?
        .body()
        .deserialize::<OwnedVariant>()
        .ok()?;
    Some((owner, bool::try_from(host).ok()?))
}

/// Whether the watcher took the item. A watcher that refuses is asked again at the
/// next change.
async fn register(connection: &Connection) -> zbus::Result<bool> {
    let name = connection
        .unique_name()
        .map(ToString::to_string)
        .unwrap_or_default();
    let reply = connection
        .call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some(WATCHER),
            "RegisterStatusNotifierItem",
            &name,
        )
        .await;
    match reply {
        Ok(_) => Ok(true),
        Err(zbus::Error::MethodError(..)) => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
