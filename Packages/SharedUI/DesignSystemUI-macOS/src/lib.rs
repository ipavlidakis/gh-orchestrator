//! AppKit implementations of the shared design-system ports.
#![cfg(target_os = "macos")]

mod edit_menu;
mod icon;
mod menu;
mod text_field;

pub use edit_menu::install_edit_menu;
pub use icon::Symbols;

pub struct NativeControls;
