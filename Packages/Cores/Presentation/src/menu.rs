//! Portable menu values. Keep identifiers stable for the lifetime of a presentation.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub title: String,
    pub entries: Vec<MenuEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Section(String),
    Separator,
    Item(MenuItem),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub id: String,
    pub title: String,
    pub enabled: bool,
    pub checked: bool,
    pub shortcut: Option<MenuShortcut>,
}

/// AppKit key equivalent and its modifiers. A lowercase character with
/// `command` set represents an ordinary Command shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuShortcut {
    pub key: String,
    pub command: bool,
    pub shift: bool,
    pub option: bool,
    pub control: bool,
}
