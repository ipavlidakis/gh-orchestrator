#![cfg(target_os = "macos")]

use std::{path::PathBuf, sync::Arc};

gh_platform_macos::export_frontend_entry!(run);

fn run(host: u64, configured: bool, path: PathBuf) {
    gpui_platform::application().run(move |cx| {
        platform_composition_ui::start(
            cx,
            platform_composition_ui::Adapters {
                backend: Box::new(gh_backend_macos::MacBackend::new(host)),
                platform: Box::new(gh_platform_macos::MacPlatform),
                storage: Arc::new(gh_platform_macos::FileStorage),
            },
            configured,
            path,
            host == 0,
        );
    });
}
