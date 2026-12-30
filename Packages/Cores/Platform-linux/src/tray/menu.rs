//! The menu of the icon, as `com.canonical.dbusmenu`. It never changes, so there
//! is one revision and no signal. Its root is 0, and the entries count from 1.

use super::{Report, TrayEvent};
use gh_platform::TrayCommand;
use std::collections::HashMap;
use zbus::{OwnedVariant, Structure, Variant, fdo, interface};

type Properties = HashMap<String, Variant<'static>>;
/// An id, its properties and its children.
type Layout = (i32, Properties, Vec<Variant<'static>>);

fn command(id: i32) -> Option<TrayCommand> {
    let index = usize::try_from(id).ok()?.checked_sub(1)?;
    TrayCommand::MENU.get(index).copied()
}

fn ids() -> impl Iterator<Item = i32> {
    (1..).take(TrayCommand::MENU.len())
}

/// The properties of an entry. `None` for an id that the menu does not have.
fn properties(id: i32) -> Option<Properties> {
    let (name, value) = match command(id) {
        Some(command) => ("label", command.label()),
        None if id == 0 => ("children-display", "submenu"),
        None => return None,
    };
    Some(Properties::from([(name.into(), Variant::from(value))]))
}

fn layout(id: i32, depth: i32) -> Option<Layout> {
    let own = properties(id)?;
    let children = if id == 0 && depth != 0 {
        ids()
            .filter_map(|child| layout(child, 0))
            .map(|child| Variant::from(Structure::from(child)))
            .collect()
    } else {
        Vec::new()
    };
    Some((id, own, children))
}

pub(super) struct Menu(pub(super) Report);

impl Menu {
    /// Returns whether the menu has the id.
    fn handle(&self, id: i32, event: &str) -> bool {
        if event == "clicked"
            && let Some(command) = command(id)
        {
            (self.0)(TrayEvent::Menu(command));
        }
        properties(id).is_some()
    }
}

fn unknown() -> fdo::Error {
    fdo::Error::InvalidArgs("no such menu entry".into())
}

#[interface(name = "com.canonical.dbusmenu")]
impl Menu {
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> fdo::Result<(u32, Layout)> {
        layout(parent_id, recursion_depth)
            .map(|layout| (1, layout))
            .ok_or_else(unknown)
    }
    fn get_group_properties(
        &self,
        ids_asked: Vec<i32>,
        _property_names: Vec<String>,
    ) -> Vec<(i32, Properties)> {
        // No id means every one.
        let asked = if ids_asked.is_empty() {
            std::iter::once(0).chain(ids()).collect()
        } else {
            ids_asked
        };
        asked
            .into_iter()
            .filter_map(|id| Some((id, properties(id)?)))
            .collect()
    }
    fn get_property(&self, id: i32, name: &str) -> fdo::Result<Variant<'static>> {
        properties(id)
            .and_then(|mut own| own.remove(name))
            .ok_or_else(unknown)
    }
    fn event(
        &self,
        id: i32,
        event_id: &str,
        _data: OwnedVariant,
        _timestamp: u32,
    ) -> fdo::Result<()> {
        if self.handle(id, event_id) {
            Ok(())
        } else {
            Err(unknown())
        }
    }
    /// Returns the ids that the menu does not have.
    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        events
            .into_iter()
            .filter(|(id, event, ..)| !self.handle(*id, event))
            .map(|(id, ..)| id)
            .collect()
    }
    /// Nothing to update before the menu shows.
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }
    fn about_to_show_group(&self, ids_asked: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        let unknown = ids_asked
            .into_iter()
            .filter(|id| properties(*id).is_none())
            .collect();
        (Vec::new(), unknown)
    }
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }
    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}
