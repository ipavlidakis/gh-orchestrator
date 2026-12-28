//! The searchable multiple-choice picker behind each sidebar gear.
use crate::review::Field;
use gh_presentation::Paging;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
    pub avatar: Option<String>,
    /// A choice that this window cannot change.
    pub locked: bool,
}

impl Choice {
    fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        self.title.to_lowercase().contains(&query)
            || self
                .detail
                .as_ref()
                .is_some_and(|detail| detail.to_lowercase().contains(&query))
    }
}

/// The changes between the saved choices and the current selection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Difference {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

pub struct Picker {
    pub field: Field,
    /// A sent selection stays here, closed, until GitHub confirms it.
    pub open: bool,
    query: String,
    /// Saved and selected choices. They stay listed when the search changes.
    kept: Vec<Choice>,
    found: Vec<Choice>,
    pub(crate) paging: Paging,
    saved: BTreeSet<String>,
    selected: BTreeSet<String>,
    highlighted: usize,
}

impl Picker {
    pub fn new(field: Field, saved: Vec<Choice>) -> Self {
        let ids: BTreeSet<_> = saved.iter().map(|choice| choice.id.clone()).collect();
        Self {
            field,
            open: true,
            query: String::new(),
            kept: saved,
            found: Vec::new(),
            paging: Paging::default(),
            selected: ids.clone(),
            saved: ids,
            highlighted: 0,
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn highlighted(&self) -> usize {
        self.highlighted
    }

    pub fn has_more(&self) -> bool {
        self.paging.next.is_some()
    }

    pub fn rows(&self) -> Vec<&Choice> {
        self.kept
            .iter()
            .filter(|choice| choice.matches(&self.query))
            .chain(
                self.found
                    .iter()
                    .filter(|choice| self.kept.iter().all(|kept| kept.id != choice.id)),
            )
            .collect()
    }

    pub fn is_selected(&self, id: &str) -> bool {
        self.selected.contains(id)
    }

    pub fn toggle(&mut self, index: usize) {
        let Some(choice) = self.rows().get(index).map(|choice| (*choice).clone()) else {
            return;
        };
        self.highlighted = index;
        if !choice.locked && !self.selected.remove(&choice.id) {
            self.selected.insert(choice.id);
        }
    }

    pub fn highlight_next(&mut self, backwards: bool) {
        let last = self.rows().len().saturating_sub(1);
        self.highlighted = if backwards {
            self.highlighted.saturating_sub(1)
        } else {
            (self.highlighted + 1).min(last)
        };
    }

    pub fn difference(&self) -> Difference {
        Difference {
            added: self.selected.difference(&self.saved).cloned().collect(),
            removed: self.saved.difference(&self.selected).cloned().collect(),
        }
    }

    pub(crate) fn search(&mut self, query: String) -> bool {
        if self.query == query {
            return false;
        }
        self.query = query;
        self.highlighted = 0;
        self.paging = Paging::default();
        for choice in std::mem::take(&mut self.found) {
            if self.selected.contains(&choice.id)
                && self.kept.iter().all(|kept| kept.id != choice.id)
            {
                self.kept.push(choice);
            }
        }
        true
    }

    pub(crate) fn add(&mut self, choices: impl IntoIterator<Item = Choice>, first: bool) {
        if first {
            self.found.clear();
        }
        for choice in choices {
            if self.found.iter().all(|found| found.id != choice.id) {
                self.found.push(choice);
            }
        }
        self.highlighted = self.highlighted.min(self.rows().len().saturating_sub(1));
    }
}
