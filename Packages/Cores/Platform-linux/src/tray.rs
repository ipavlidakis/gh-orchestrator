//! The StatusNotifierItem of the app: the icon in the panel of a Linux desktop.

use crate::instance::{block_on, block_on_for};
use gh_platform::TrayCommand;
use std::{
    future::poll_fn,
    pin::{Pin, pin},
    sync::Arc,
    task::Poll,
    time::Duration,
};
mod menu;
use menu::Menu;
use zbus::{
    Connection, MatchRule, MessageStream, ObjectPath, OwnedVariant, export::futures_core::Stream,
    interface, message::Type,
};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/Menu";
const TITLE: &str = "GHOrchestrator";
/// How long after a watcher did not answer to ask it once more.
const RETRY: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// Whether a panel now shows the icon.
    Present(bool),
    Click,
    /// A choice in the menu of the icon.
    Menu(TrayCommand),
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

/// A panel that reads `Menu` shows that menu itself. Each click that it passes to
/// the app, also `ContextMenu` of a panel that does not, toggles the dashboard.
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
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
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
        if let Err(error) = run(connection, &report) {
            eprintln!("no tray icon: {error}");
        }
        report(TrayEvent::Present(false));
    });
}

/// Returns when the connection is dead.
fn run(connection: Connection, report: &Report) -> zbus::Result<()> {
    let (mut owners, mut hosts) = block_on(listen(&connection, report))?;
    let (mut registered, mut reported, mut retried) = (None, None, false);
    loop {
        let (present, unanswered) = block_on(update(&connection, &mut registered));
        if reported != Some(present) {
            reported = Some(present);
            report(TrayEvent::Present(present));
        }
        // Any of these signals means: read the state again.
        let signal = pin!(poll_fn(|context| {
            for stream in [&mut owners, &mut hosts] {
                if let Poll::Ready(message) = Pin::new(stream).poll_next(context) {
                    // An error or the end of a stream: the connection is gone.
                    return Poll::Ready(matches!(message, Some(Ok(_))));
                }
            }
            Poll::Pending
        }));
        // A slow panel may send no signal, so ask it once more by ourselves.
        match block_on_for(signal, (unanswered && !retried).then_some(RETRY)) {
            Some(true) => retried = false,
            Some(false) => return Ok(()),
            None => retried = true,
        }
    }
}

/// Serves the item, and returns the signals about watchers and panels.
async fn listen(
    connection: &Connection,
    report: &Report,
) -> zbus::Result<(MessageStream, MessageStream)> {
    // The menu first: a panel reads it as soon as it has the item.
    connection
        .object_server()
        .at(MENU_PATH, Menu(report.clone()))
        .await?;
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
    let hosts = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(WATCHER)
        .build()?;
    Ok((
        MessageStream::for_match_rule(owners, connection, None).await?,
        MessageStream::for_match_rule(hosts, connection, None).await?,
    ))
}

/// Registers with a new watcher. Returns whether a panel shows the icon, and
/// whether a watcher is there that did not take the item or answer.
async fn update(connection: &Connection, registered: &mut Option<String>) -> (bool, bool) {
    let Some(owner) = owner(connection).await else {
        // The next watcher knows nothing about the item, whoever owns it.
        *registered = None;
        return (false, false);
    };
    if registered.as_ref() != Some(&owner) && register(connection).await {
        *registered = Some(owner.clone());
    }
    let taken = registered.as_ref() == Some(&owner);
    let host = host(connection).await;
    (taken && host == Some(true), !taken || host.is_none())
}

async fn owner(connection: &Connection) -> Option<String> {
    let bus = "org.freedesktop.DBus";
    let reply = connection
        .call_method(
            Some(bus),
            "/org/freedesktop/DBus",
            Some(bus),
            "GetNameOwner",
            &WATCHER,
        )
        .await
        .ok()?;
    reply.body().deserialize().ok()
}

/// Whether the watcher has a panel. `None` when it does not answer.
async fn host(connection: &Connection) -> Option<bool> {
    let reply = connection
        .call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(WATCHER, "IsStatusNotifierHostRegistered"),
        )
        .await
        .ok()?;
    bool::try_from(reply.body().deserialize::<OwnedVariant>().ok()?).ok()
}

/// Whether the watcher took the item. A refusal, a timeout and a watcher that
/// leaves during the call all mean: not yet.
async fn register(connection: &Connection) -> bool {
    let name = connection
        .unique_name()
        .map(ToString::to_string)
        .unwrap_or_default();
    connection
        .call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some(WATCHER),
            "RegisterStatusNotifierItem",
            &name,
        )
        .await
        .is_ok()
}

#[cfg(test)]
mod tests;
