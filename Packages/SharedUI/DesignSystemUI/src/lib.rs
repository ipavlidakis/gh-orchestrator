//! The GPUI components every GHOrchestrator screen shares.
#![forbid(unsafe_code)]

mod controls;
mod focus;
mod icon;
mod layout;
mod live;
#[path = "menu/mod.rs"]
mod menu_view;
mod native_controls;
pub mod octicons;
mod palette;
mod standard;
mod text_field;
mod tokens;
mod window_chrome;

pub use accesskit;
pub use controls::*;
pub use focus::*;
pub use gh_presentation::menu;
pub use icon::*;
pub use layout::*;
pub use live::{live_alert, live_status, quiet_status};
pub use menu_view::{GpuiMenus, bind_menu_keys, menu_is_open, menu_layer};
pub use native_controls::{
    MenuPort, TextFieldHandle, TextFieldKind, TextFieldModel, TextFieldPort,
};
pub use palette::*;

pub use standard::{
    ButtonStyle, IconButtonKind, Pill, Radio, Segment, SegmentSelection, SegmentSize, StatusTone,
    Step, TOOLBAR_LEADING_TARGET, badge, button, button_with_accessible_name, checkbox, disclosure,
    icon_button, icon_button_with_kind, pill_button, pop_up_button, primary_fill, progress_bar,
    radio_group, segmented_control, spinner, status_chip, stepper_arrows, toggle_switch,
    toolbar_icon_button, toolbar_pop_up_button, toolbar_status_button, tooltip,
    unavailable_toolbar_toggle,
};
pub use text_field::{GpuiControls, TextField, bind_text_field_keys};
pub use tokens::{family, radius, spacing, typography};
pub use window_chrome::{Sidebar, Toolbar, WindowChrome};
mod grouped_form;
mod scroll_indicator;
mod section_table;
mod selection_list;

pub use grouped_form::*;
pub use scroll_indicator::*;
pub use section_table::*;
pub use selection_list::*;
