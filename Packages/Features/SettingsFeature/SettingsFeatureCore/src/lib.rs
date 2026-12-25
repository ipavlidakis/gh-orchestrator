#![forbid(unsafe_code)]

//! Settings navigation shared by the feature view and its host.

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    General,
    Account,
    Notifications,
    Diagnostics,
}

impl Pane {
    pub const ALL: [Self; 4] = [
        Self::General,
        Self::Account,
        Self::Notifications,
        Self::Diagnostics,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Account => "GitHub",
            Self::Notifications => "Notifications",
            Self::Diagnostics => "Diagnostics",
        }
    }
}

#[derive(Default)]
pub struct Navigation {
    selected: Pane,
}

impl Navigation {
    pub fn selected(&self) -> Pane {
        self.selected
    }

    pub fn select(&mut self, pane: Pane) -> bool {
        std::mem::replace(&mut self.selected, pane) != pane
    }
}
