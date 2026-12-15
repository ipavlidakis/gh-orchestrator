use super::ActionsReadError;
use crate::dashboard::{CatalogError, DashboardAddress, DashboardGeneration, DashboardReference};
use crate::dashboard_details::{DashboardScope, DetailError};
use crate::reads::{Clock, Partition, ReadCoordinator, ReadScope, Transport};

/// The viewer check occurrence under the pull request scope for this address.
/// The runtime resolves every field against the issuing viewer checks authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewerActionsOrigin {
    pub incarnation: u128,
    pub generation: DashboardGeneration,
    pub id: u128,
    pub address: DashboardAddress,
    pub head: String,
    pub base: Option<String>,
}

/// The live lease and head from the issued occurrence, after local resolution.
pub struct ViewerActionsRevision {
    pub scope: ReadScope,
    pub head: String,
}

/// A local viewer authority. Verify the complete occurrence and its viewer
/// lifetime, including pull request scope, head, base and issuing peer.
/// Return `None` if it is missing, retired, or mismatched. Do not fetch it.
pub trait ViewerActionsAuthority {
    fn resolve(&self, origin: &ViewerActionsOrigin) -> Option<ViewerActionsRevision>;
}

/// Preserve which authority originally issued the check occurrence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActionsOrigin {
    Dashboard(DashboardReference),
    Viewer(ViewerActionsOrigin),
}

/// Current authorities in one serial runtime turn.
#[derive(Clone, Copy)]
pub struct ActionsScopes<'a> {
    pub dashboard: DashboardScope<'a>,
    pub viewer: Option<&'a dyn ViewerActionsAuthority>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Pin {
    pub scope: ReadScope,
    pub head: String,
}

impl ActionsOrigin {
    pub fn address(&self) -> &DashboardAddress {
        match self {
            Self::Dashboard(origin) => &origin.address,
            Self::Viewer(origin) => &origin.address,
        }
    }

    pub(super) fn resolve<C: Clock, T: Transport>(
        &self,
        reads: &ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
    ) -> Result<Pin, ActionsReadError> {
        let issued_generation = match self {
            Self::Dashboard(origin) => origin.generation,
            Self::Viewer(origin) => origin.generation,
        };
        let generation = authorities.dashboard.generation;
        if issued_generation != generation {
            return Err(ActionsReadError::StaleGeneration);
        }
        let current_scope = reads
            .scope(Partition::Authenticated)
            .ok_or(ActionsReadError::Detail(DetailError::Unauthenticated))?;
        if reads.retained_authenticated_identity() != Some(generation.account) {
            return Err(ActionsReadError::ChangedSession);
        }
        let head = match self {
            Self::Dashboard(origin) => authorities
                .dashboard
                .catalog
                .resolve(generation, origin)
                .map_err(|error| match error {
                    CatalogError::ExpiredReference => ActionsReadError::ExpiredReference,
                    CatalogError::StaleReference => ActionsReadError::StaleReference,
                    other => ActionsReadError::Detail(DetailError::Reference(other)),
                })?
                .head
                .clone(),
            Self::Viewer(origin) => {
                let revision = authorities
                    .viewer
                    .and_then(|viewer| viewer.resolve(origin))
                    .filter(|revision| revision.head.eq_ignore_ascii_case(&origin.head))
                    .ok_or(ActionsReadError::ExpiredReference)?;
                if revision.scope != current_scope {
                    return Err(ActionsReadError::ExpiredReference);
                }
                if !valid_address(&origin.address) {
                    return Err(ActionsReadError::ExpiredReference);
                }
                revision.head.to_ascii_lowercase()
            }
        };
        if !matches!(head.len(), 40 | 64) || !head.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(ActionsReadError::Detail(DetailError::MissingHead));
        }
        Ok(Pin {
            scope: current_scope,
            head,
        })
    }

    pub(super) fn revalidate<C: Clock, T: Transport>(
        &self,
        pin: &Pin,
        reads: &ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
    ) -> Result<(), ActionsReadError> {
        if !reads.is_current(pin.scope) {
            return Err(ActionsReadError::ChangedSession);
        }
        if self.resolve(reads, authorities)? != *pin {
            return Err(ActionsReadError::ExpiredReference);
        }
        Ok(())
    }
}

fn valid_address(address: &DashboardAddress) -> bool {
    address.number > 0
        && [&address.owner, &address.repository]
            .into_iter()
            .all(|component| {
                !matches!(component.as_str(), "" | "." | "..")
                    && component.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                    })
            })
}
