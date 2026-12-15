//! Planning for collapsed dashboard listings.

mod catalog;
mod graphql;
mod listing;
mod projection;
pub mod recovery;
mod results;

pub use catalog::{
    CatalogError, DashboardCatalog, DashboardCategory, DashboardGeneration, DashboardReference,
};
pub use graphql::GraphQlListingError;
pub use listing::{ListingCategory, ListingError, ListingPager};
pub use projection::{Check, Mergeable, Review};
pub use results::{
    AccessKind, AccessWarning, DashboardAddress, DashboardRefresh, DashboardRow, DashboardSnapshot,
    PageError, PullRequestNode, SearchAccess, SearchNode, SearchPage, SearchRollup,
};
