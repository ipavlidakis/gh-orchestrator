#![cfg(target_os = "macos")]

use std::{path::PathBuf, sync::Arc};

gh_platform_macos::export_frontend_entry!(run);

fn run(host: u64, oauth_client_id: Option<String>, path: PathBuf) {
    gpui_platform::application().run(move |cx| {
        platform_composition_ui::start(
            cx,
            platform_composition_ui::Adapters {
                backend: Box::new(gh_backend_macos::MacBackend::new(host)),
                platform: Box::new(gh_platform_macos::MacPlatform),
                storage: Arc::new(gh_platform_macos::FileStorage),
            },
            oauth_client_id,
            path,
            host == 0,
        );
    });
}
