use crate::{Shell, dispatch};
use gh_rust_frontend::{dashboard::RequestId, frontend::Event, settings::SettingsDocument};
use gpui::App;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub fn load(path: &Path) -> (SettingsDocument, Option<String>) {
    match fs::read(path) {
        Ok(bytes) => match SettingsDocument::decode(&bytes) {
            Ok(document) => (document, None),
            Err(_) => (
                SettingsDocument::new(),
                Some("Settings could not be decoded. The original file is preserved.".into()),
            ),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => (SettingsDocument::new(), None),
        Err(_) => (
            SettingsDocument::new(),
            Some(
                "Settings could not be read. Check access to the settings file and reopen the app."
                    .into(),
            ),
        ),
    }
}

pub fn save(id: RequestId, bytes: Vec<u8>, cx: &mut App) {
    let shell = cx.global::<Shell>();
    if let Some(error) = &shell.settings_read_error {
        let error = error.clone();
        cx.defer(move |cx| {
            dispatch(
                Event::SettingsSaved {
                    id,
                    result: Err(error),
                },
                cx,
            )
        });
        return;
    }
    let path = shell.settings_path.clone();
    let task = cx.background_executor().spawn(async move {
        replace(&path, &bytes)
            .map_err(|_| "Could not save settings. Check access and retry.".into())
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| dispatch(Event::SettingsSaved { id, result }, cx));
    })
    .detach();
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let Some(parent) = path.parent() else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(".settings-{}.tmp", uuid::Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}
