//! Planning for collapsed dashboard listings.

mod catalog;
mod listing;
mod projection;
mod results;

pub use catalog::{
    CatalogError, DashboardCatalog, DashboardCategory, DashboardGeneration, DashboardReference,
};
pub use listing::{ListingCategory, ListingError, ListingPager};
pub use projection::{Check, Mergeable, Review};
pub use results::{
    AccessKind, AccessWarning, DashboardAddress, DashboardRefresh, DashboardRow, DashboardSnapshot,
    PageError, PullRequestNode, SearchAccess, SearchNode, SearchPage, SearchRollup,
};
