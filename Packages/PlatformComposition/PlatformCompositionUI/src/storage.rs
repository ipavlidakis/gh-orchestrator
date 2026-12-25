use crate::dispatch;
use gh_platform::Storage;
use gpui::App;
use platform_composition_core::{
    dashboard::RequestId, frontend::Event, settings::SettingsDocument,
};
use std::io;
use std::path::Path;

pub fn load(storage: &dyn Storage, path: &Path) -> (SettingsDocument, Option<String>) {
    match storage.read(path) {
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

pub fn save(composition: &crate::Composition, id: RequestId, bytes: Vec<u8>, cx: &mut App) {
    let shell = composition.borrow();
    let completion_state = composition.clone();
    if let Some(error) = &shell.settings_read_error {
        let error = error.clone();
        cx.defer(move |cx| {
            dispatch(
                &completion_state,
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
    let storage = shell.settings_storage.clone();
    let task = cx.background_executor().spawn(async move {
        storage
            .replace(&path, &bytes)
            .map_err(|_| "Could not save settings. Check access and retry.".into())
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| dispatch(&completion_state, Event::SettingsSaved { id, result }, cx));
    })
    .detach();
}
