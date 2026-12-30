//! What the Linux and Windows apps share. Each binary supplies its platform.

#![forbid(unsafe_code)]

mod backend;
mod config;
#[cfg(all(feature = "loopback-fixture", windows))]
mod opener;
mod shell;
mod signal;
mod title_bar;
mod tray;

use gh_platform::{Platform, Storage};
use gpui::{App, KeyBinding};
use platform_composition_ui::{Adapters, end_on_panic, start_with};
use std::{path::PathBuf, sync::Arc};

/// What differs between the systems.
pub struct System {
    pub platform: Box<dyn Platform>,
    pub storage: Arc<dyn Storage>,
    /// The directory that holds the settings of all apps.
    pub config_home: PathBuf,
}

/// Starts the app. Run GPUI with `QuitMode::LastWindowClosed`.
pub fn start(cx: &mut App, system: System) {
    end_on_panic();
    let backend = backend::HostPump::start(config::load(), cx);
    let path = system.config_home.join("GHOrchestrator/settings.json");
    #[cfg(all(feature = "loopback-fixture", windows))]
    let system = opener::record(system);
    start_with(
        cx,
        Adapters {
            backend: Box::new(backend),
            platform: system.platform,
            storage: system.storage,
        },
        Box::leak(Box::<shell::DesktopShell>::default()),
        path,
        false,
    );
    cx.bind_keys([KeyBinding::new("ctrl-w", title_bar::CloseWindow, None)]);
    cx.activate(true);
}
