//! AppKit implementations of the shared design-system ports.
#![cfg(target_os = "macos")]

mod edit_menu;
mod icon;
mod menu;
mod settings_sidebar;
mod text_field;

pub use edit_menu::install_edit_menu;
pub use icon::Symbols;
pub use settings_sidebar::MountedSettingsSidebar;

pub struct NativeControls;
