//! The searchable picker behind each sidebar gear.
use crate::review::Field;
use crate::wire::metadata::{MetadataRead, ProjectSource};
use gh_presentation::Paging;
use std::collections::{BTreeMap, BTreeSet};

/// One list on GitHub that supplies choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Users,
    Teams,
    Labels,
    Milestones,
    RepositoryProjects,
    OwnerProjects,
}

impl Source {
    pub fn read<'a>(self, query: &'a str, after: Option<&'a str>) -> MetadataRead<'a> {
        let projects = |source| MetadataRead::Projects {
            source,
            query,
            after,
        };
        match self {
            Self::Users => MetadataRead::AssignableUsers { query, after },
            Self::Teams => MetadataRead::Teams { query, after },
            Self::Labels => MetadataRead::Labels { query, after },
            Self::Milestones => MetadataRead::Milestones { query, after },
            Self::RepositoryProjects => projects(ProjectSource::Repository),
            Self::OwnerProjects => projects(ProjectSource::Owner),
        }
    }
}

/// The picture at the start of a choice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    None,
    /// An avatar address.
    Person(Option<String>),
    Team(Option<String>),
    /// 24-bit RGB.
    Color(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
    pub mark: Mark,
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
    /// The project item whose Status this picker sets.
    pub item: Option<String>,
    /// A sent selection stays here, closed, until GitHub confirms it.
    pub open: bool,
    query: String,
    /// Saved and selected choices. They stay listed when the search changes.
    kept: Vec<Choice>,
    found: Vec<(Source, Choice)>,
    paging: BTreeMap<Source, Paging>,
    saved: BTreeSet<String>,
    selected: BTreeSet<String>,
    highlighted: usize,
}

impl Picker {
    /// `saved` lists the IDs among `kept` that GitHub has now.
    pub fn new(field: Field, item: Option<String>, kept: Vec<Choice>, saved: Vec<String>) -> Self {
        let saved: BTreeSet<_> = saved.into_iter().collect();
        Self {
            field,
            item,
            open: true,
            query: String::new(),
            kept,
            found: Vec::new(),
            paging: BTreeMap::new(),
            selected: saved.clone(),
            saved,
            highlighted: 0,
        }
    }

    /// Applies the unsent changes to the values that GitHub has now.
    pub(crate) fn rebase(&mut self, kept: Vec<Choice>, saved: Vec<String>) {
        let unsent = self.difference();
        self.restart(String::new());
        let selected: Vec<_> = std::mem::take(&mut self.kept)
            .into_iter()
            .filter(|choice| unsent.added.contains(&choice.id))
            .filter(|choice| kept.iter().all(|kept| kept.id != choice.id))
            .collect();
        self.kept = kept;
        self.kept.extend(selected);
        self.saved = saved.into_iter().collect();
        if self.is_single() && !unsent.added.is_empty() {
            self.selected = unsent.added.into_iter().collect();
        } else {
            self.selected = self.saved.clone();
            self.selected.extend(unsent.added);
            self.selected.retain(|id| !unsent.removed.contains(id));
        }
        self.open = true;
    }

    /// Whether a new choice replaces the previous one.
    pub fn is_single(&self) -> bool {
        matches!(self.field, Field::Milestone | Field::Status)
    }

    /// GitHub allows ten assignees.
    pub fn is_full(&self) -> bool {
        self.field == Field::Assignees && self.selected.len() >= 10
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn highlighted(&self) -> usize {
        self.highlighted
    }

    pub fn has_more(&self) -> bool {
        self.paging.values().any(|paging| paging.next.is_some())
    }

    pub fn rows(&self) -> Vec<&Choice> {
        self.kept
            .iter()
            .filter(|choice| choice.matches(&self.query))
            .chain(
                self.found
                    .iter()
                    .map(|(_, choice)| choice)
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
        if choice.locked || self.selected.remove(&choice.id) || self.is_full() {
            return;
        }
        if self.is_single() {
            self.selected.clear();
        }
        self.selected.insert(choice.id);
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

    pub(crate) fn saved(&self) -> Vec<String> {
        self.saved.iter().cloned().collect()
    }

    pub(crate) fn selected(&self) -> Vec<String> {
        self.selected.iter().cloned().collect()
    }

    pub(crate) fn is_team(&self, id: &str) -> bool {
        self.kept
            .iter()
            .chain(self.found.iter().map(|(_, choice)| choice))
            .any(|choice| choice.id == id && matches!(choice.mark, Mark::Team(_)))
    }

    /// Records that GitHub now has, or no longer has, one choice.
    pub(crate) fn settle(&mut self, id: &str, present: bool) {
        if present {
            self.saved.insert(id.to_owned());
        } else {
            self.saved.remove(id);
        }
    }

    pub(crate) fn next(&self, source: Source) -> Option<String> {
        self.paging.get(&source)?.next.clone()
    }

    pub(crate) fn is_loaded(&self, source: Source) -> bool {
        self.paging
            .get(&source)
            .is_some_and(|paging| paging.loaded && paging.next.is_none())
    }

    pub(crate) fn search(&mut self, query: String) -> bool {
        if self.query == query {
            return false;
        }
        self.restart(query);
        true
    }

    fn restart(&mut self, query: String) {
        self.query = query;
        self.highlighted = 0;
        self.paging.clear();
        for (_, choice) in std::mem::take(&mut self.found) {
            if self.selected.contains(&choice.id)
                && self.kept.iter().all(|kept| kept.id != choice.id)
            {
                self.kept.push(choice);
            }
        }
    }

    /// Adds one page. Returns whether its continuation is valid.
    pub(crate) fn add(
        &mut self,
        source: Source,
        choices: Vec<Choice>,
        first: bool,
        info: crate::wire::PageInfo,
        limit: usize,
    ) -> bool {
        let paging = self.paging.entry(source).or_default();
        if !paging.accept(first, info.has_next_page, info.end_cursor, limit) {
            return false;
        }
        if first {
            self.found.retain(|(other, _)| *other != source);
        }
        for choice in choices {
            if self.found.iter().all(|(_, found)| found.id != choice.id) {
                self.found.push((source, choice));
            }
        }
        // Replies arrive in any order. The list keeps one.
        self.found.sort_by_key(|(source, _)| *source);
        self.highlighted = self.highlighted.min(self.rows().len().saturating_sub(1));
        true
    }
}
