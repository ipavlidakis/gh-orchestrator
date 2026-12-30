//! StatusNotifierItem, single instance and a fake watcher, over zbus.
//! All D-Bus work runs off GPUI's thread. Events reach GPUI through a channel.

use std::{sync::mpsc::Sender, time::Duration};
use zbus::{Connection, connection, interface};

const APP_NAME: &str = "io.github.ipavlidakis.GHOrchestrator.TrayProof";
const APP_PATH: &str = "/io/github/ipavlidakis/GHOrchestrator/TrayProof";
const ITEM_PATH: &str = "/StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

pub enum Event {
    /// A click on the tray icon, or a second launch, at a screen position when known.
    Toggle(Option<(i32, i32)>),
    Show,
    /// A tray host shows our item, or no host does.
    Host(bool),
}

struct Item {
    events: Sender<Event>,
}

impl Item {
    fn toggle(&self, x: i32, y: i32) {
        let _ = self.events.send(Event::Toggle(Some((x, y))));
    }
}

/// One 22 pixel square, as the ARGB32 big-endian pixmap that the specification asks for.
fn pixmap() -> Vec<(i32, i32, Vec<u8>)> {
    vec![(22, 22, [0xFF, 0x3B, 0x2F, 0x88].repeat(22 * 22))]
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    fn activate(&self, x: i32, y: i32) {
        self.toggle(x, y);
    }
    fn secondary_activate(&self, x: i32, y: i32) {
        self.toggle(x, y);
    }
    fn context_menu(&self, x: i32, y: i32) {
        self.toggle(x, y);
    }
    fn scroll(&self, _delta: i32, _orientation: &str) {}
    /// KDE sends this before a click. GPUI cannot use the token, so only report it.
    fn provide_xdg_activation_token(&self, _token: &str) {
        println!("activation token received");
    }
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        "gho-tray-proof"
    }
    #[zbus(property)]
    fn title(&self) -> &str {
        "GHOrchestrator tray proof"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        pixmap()
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
}

/// The primary instance serves this, so a second launch can show its window.
struct Instance {
    events: Sender<Event>,
}

#[interface(name = "io.github.ipavlidakis.GHOrchestrator.TrayProof")]
impl Instance {
    fn show(&self) {
        let _ = self.events.send(Event::Show);
    }
}

/// Returns `false` after it told the running instance to show its window.
pub fn start(events: Sender<Event>) -> zbus::Result<bool> {
    let connection = gpui::block_on(async {
        let item = Item {
            events: events.clone(),
        };
        let instance = Instance {
            events: events.clone(),
        };
        let connection = connection::Builder::session()
            .serve_at(ITEM_PATH, item)
            .serve_at(APP_PATH, instance)
            .build()
            .await?;
        use zbus::fdo::{RequestNameFlags, RequestNameReply};
        let reply = connection
            .request_name_with_flags(APP_NAME, RequestNameFlags::DO_NOT_QUEUE)
            .await;
        match reply {
            Ok(RequestNameReply::PrimaryOwner) => Ok(Some(connection)),
            Ok(_) | Err(zbus::Error::NameTaken) => {
                connection
                    .call_method(Some(APP_NAME), APP_PATH, Some(APP_NAME), "Show", &())
                    .await?;
                Ok(None)
            }
            Err(error) => Err::<_, zbus::Error>(error),
        }
    })?;
    let Some(connection) = connection else {
        return Ok(false);
    };
    std::thread::spawn(move || watch_host(&connection, &events));
    Ok(true)
}

/// The current owner of the watcher name, when that watcher has a host.
async fn host(connection: &Connection) -> Option<String> {
    let bus = Some("org.freedesktop.DBus");
    let owner: String = connection
        .call_method(
            bus,
            "/org/freedesktop/DBus",
            bus,
            "GetNameOwner",
            &(WATCHER,),
        )
        .await
        .ok()?
        .body()
        .deserialize()
        .ok()?;
    let registered: zbus::OwnedVariant = connection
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
        .deserialize()
        .ok()?;
    bool::try_from(registered).ok()?.then_some(owner)
}

/// ponytail: polls twice a second. The feature should react to `NameOwnerChanged` and
/// `StatusNotifierHostRegistered` instead.
fn watch_host(connection: &Connection, events: &Sender<Event>) {
    let mut registered: Option<String> = None;
    let mut reported = None;
    loop {
        gpui::block_on(async {
            let current = host(connection).await;
            if current.is_some() && current != registered {
                let name = connection.unique_name().map(ToString::to_string);
                let result = connection
                    .call_method(
                        Some(WATCHER),
                        WATCHER_PATH,
                        Some(WATCHER),
                        "RegisterStatusNotifierItem",
                        &(name.unwrap_or_default(),),
                    )
                    .await;
                match result {
                    Ok(_) => println!("registered"),
                    Err(error) => {
                        println!("registration failed: {error}");
                        return;
                    }
                }
            }
            registered = current;
        });
        let present = registered.is_some();
        if reported != Some(present) {
            reported = Some(present);
            println!("host {}", if present { "present" } else { "absent" });
            if events.send(Event::Host(present)).is_err() {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// A test double for the desktop's tray watcher.
struct Watcher {
    host: bool,
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: &str) {
        println!("item {service}");
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        self.host
    }
}

pub fn watcher(host: bool) {
    let connection = gpui::block_on(async {
        connection::Builder::session()
            .serve_at(WATCHER_PATH, Watcher { host })
            .name(WATCHER)
            .build()
            .await
    });
    match connection {
        Ok(_connection) => {
            println!("watcher ready");
            std::thread::sleep(crate::LIFETIME);
        }
        Err(error) => {
            eprintln!("the watcher did not start: {error}");
            std::process::exit(1);
        }
    }
}
