//! The entry of the app on Linux.

#![forbid(unsafe_code)]

#[cfg(target_os = "linux")]
fn main() {
    use gh_desktop_app::{System, start};
    use gh_platform_linux::{FileStorage, LinuxPlatform, config_home};
    use gpui::QuitMode;
    use std::sync::Arc;

    // TEMPORARY, removed before the merge: show what the libraries log.
    struct Print;
    impl log::Log for Print {
        fn enabled(&self, metadata: &log::Metadata) -> bool {
            metadata.level() <= log::Level::Info
        }
        fn log(&self, record: &log::Record) {
            if self.enabled(record.metadata()) {
                eprintln!("{} {}: {}", record.level(), record.target(), record.args());
            }
        }
        fn flush(&self) {}
    }
    log::set_logger(&Print).expect("one logger");
    log::set_max_level(log::LevelFilter::Info);

    let config_home = config_home().expect("a directory for settings");
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            start(
                cx,
                System {
                    platform: Box::new(LinuxPlatform::new()),
                    storage: Arc::new(FileStorage),
                    config_home,
                },
            );
        });
}

#[cfg(not(target_os = "linux"))]
fn main() {}
