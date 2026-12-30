use super::listing::{ListingCategory, ListingError};
use super::results::{DashboardAddress, DashboardRefresh, DashboardSnapshot};
use crate::reads::{Origin, SessionIdentity};
use std::collections::BTreeMap;

/// Dashboard category used to scope published snapshots and references.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DashboardCategory {
    Authored,
    ReviewRequested,
    Observed,
}

impl From<ListingCategory<'_>> for DashboardCategory {
    fn from(category: ListingCategory<'_>) -> Self {
        match category {
            ListingCategory::Authored => Self::Authored,
            ListingCategory::ReviewRequested => Self::ReviewRequested,
            ListingCategory::Observed(_) => Self::Observed,
        }
    }
}

/// Logical account and configuration generation supplied by the backend state owner.
/// Epochs increase across configuration and account changes within an incarnation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DashboardGeneration {
    pub account: SessionIdentity,
    pub configuration: u128,
    pub epoch: u64,
}

/// Reference fields carried by the private wire. Treat the ID as opaque and
/// resolve the entire reference through its issuing catalog before using it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DashboardReference {
    pub incarnation: u128,
    pub generation: DashboardGeneration,
    pub category: DashboardCategory,
    pub id: u128,
    pub address: DashboardAddress,
    pub head: String,
}

/// Failure to begin, publish or resolve a dashboard operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatalogError {
    StaleGeneration,
    Superseded,
    IncompleteListing,
    Capacity,
    InvalidListing(ListingError),
    ExpiredReference,
    StaleReference,
}

pub(super) struct RefreshScope {
    pub incarnation: u128,
    pub generation: DashboardGeneration,
    pub category: DashboardCategory,
    pub operation: u64,
}

/// In-memory state owned by one Rust backend incarnation. The runtime
/// serializes catalog access and checks the admitted read scope before publishing.
pub struct DashboardCatalog {
    incarnation: u128,
    generation: Option<DashboardGeneration>,
    active: bool,
    last_operation: u64,
    last_id: u128,
    latest: BTreeMap<DashboardCategory, u64>,
    snapshots: BTreeMap<DashboardCategory, DashboardSnapshot>,
}

impl DashboardCatalog {
    /// Creates an empty catalog. Supply a fresh runtime incarnation on helper replacement.
    pub fn new(incarnation: u128) -> Self {
        Self {
            incarnation,
            generation: None,
            active: false,
            last_operation: 0,
            last_id: 0,
            latest: BTreeMap::new(),
            snapshots: BTreeMap::new(),
        }
    }

    /// Admits the runtime's current logical generation ahead of any read
    /// admission. Reinstalling the same active generation preserves snapshots on
    /// healthy reconnect.
    pub fn install(&mut self, generation: DashboardGeneration) -> Result<(), CatalogError> {
        if self.active && self.generation == Some(generation) {
            return Ok(());
        }
        if self
            .generation
            .is_some_and(|previous| previous.epoch >= generation.epoch)
        {
            return Err(CatalogError::StaleGeneration);
        }
        self.clear();
        self.generation = Some(generation);
        self.active = true;
        Ok(())
    }

    /// Retires a matching account immediately. A late retirement for an older account is ignored.
    pub fn retire_account(&mut self, account: SessionIdentity) {
        if self
            .generation
            .is_some_and(|generation| generation.account == account)
        {
            self.clear();
        }
    }

    /// Retires a matching generation and fences its in-flight refreshes.
    pub fn retire_configuration(&mut self, generation: DashboardGeneration) {
        if self.generation == Some(generation) {
            self.clear();
        }
    }

    /// Starts a staged listing for the current generation. Starting a newer
    /// refresh in the same category supersedes the older refresh, preserving
    /// the last committed snapshot until a replacement is ready.
    pub fn begin(
        &mut self,
        generation: DashboardGeneration,
        category: ListingCategory<'_>,
        origin: Origin,
        target: impl Into<String>,
        page_size: i64,
    ) -> Result<DashboardRefresh, CatalogError> {
        if !self.is_current(generation) {
            return Err(CatalogError::StaleGeneration);
        }
        let operation = self
            .last_operation
            .checked_add(1)
            .ok_or(CatalogError::Capacity)?;
        let scope = RefreshScope {
            incarnation: self.incarnation,
            generation,
            category: category.into(),
            operation,
        };
        let refresh = DashboardRefresh::new(scope, category, origin, target, page_size)
            .map_err(CatalogError::InvalidListing)?;
        self.last_operation = operation;
        self.latest.insert(category.into(), operation);
        Ok(refresh)
    }

    /// Atomically commits a completed listing and its references. For a listing
    /// that sent requests, the runtime first rechecks its pinned read scope.
    pub fn publish(
        &mut self,
        refresh: DashboardRefresh,
    ) -> Result<&DashboardSnapshot, CatalogError> {
        self.publish_checked(refresh, |_| Ok(()))
    }

    /// Commits only after the caller has accepted the staged result. A bounded
    /// bridge can encode the snapshot here and preserve last good on overflow.
    pub fn publish_checked(
        &mut self,
        refresh: DashboardRefresh,
        check: impl FnOnce(&DashboardSnapshot) -> Result<(), CatalogError>,
    ) -> Result<&DashboardSnapshot, CatalogError> {
        self.check_refresh(&refresh.scope)?;
        let category = refresh.scope.category;
        let generation = refresh.scope.generation;
        let mut snapshot = refresh.finish().ok_or(CatalogError::IncompleteListing)?;
        let previous: BTreeMap<_, _> = self
            .snapshots
            .get(&category)
            .into_iter()
            .flat_map(|snapshot| &snapshot.rows)
            .filter_map(|row| {
                row.reference
                    .as_ref()
                    .map(|reference| (&row.address, reference))
            })
            .collect();
        let mut last_id = self.last_id;
        for row in &mut snapshot.rows {
            let Some(head) = &row.head else { continue };
            let id = match previous
                .get(&row.address)
                .filter(|reference| reference.head == *head)
            {
                Some(reference) => reference.id,
                None => {
                    last_id = last_id.checked_add(1).ok_or(CatalogError::Capacity)?;
                    last_id
                }
            };
            row.reference = Some(DashboardReference {
                incarnation: self.incarnation,
                generation,
                category,
                id,
                address: row.address.clone(),
                head: head.clone(),
            });
        }
        check(&snapshot)?;
        self.last_id = last_id;
        self.snapshots.insert(category, snapshot);
        Ok(&self.snapshots[&category])
    }

    /// Returns the last committed result for the active category, if any.
    pub fn last_good(&self, category: DashboardCategory) -> Option<&DashboardSnapshot> {
        self.snapshots.get(&category)
    }

    /// Resolves a lazy detail or write target locally. The caller still enforces
    /// live credential and operation-specific authorization at dispatch.
    pub fn resolve(
        &self,
        generation: DashboardGeneration,
        reference: &DashboardReference,
    ) -> Result<&DashboardReference, CatalogError> {
        if reference.incarnation != self.incarnation
            || reference.generation != generation
            || !self.is_current(generation)
        {
            return Err(CatalogError::ExpiredReference);
        }
        self.snapshots
            .get(&reference.category)
            .into_iter()
            .flat_map(|snapshot| &snapshot.rows)
            .filter_map(|row| row.reference.as_ref())
            .find(|current| *current == reference)
            .ok_or(CatalogError::StaleReference)
    }

    pub(super) fn check_refresh(&self, scope: &RefreshScope) -> Result<(), CatalogError> {
        if scope.incarnation != self.incarnation || !self.is_current(scope.generation) {
            return Err(CatalogError::StaleGeneration);
        }
        if self.latest.get(&scope.category) != Some(&scope.operation) {
            return Err(CatalogError::Superseded);
        }
        Ok(())
    }

    fn is_current(&self, generation: DashboardGeneration) -> bool {
        self.active && self.generation == Some(generation)
    }

    fn clear(&mut self) {
        self.active = false;
        self.latest.clear();
        self.snapshots.clear();
    }
}
