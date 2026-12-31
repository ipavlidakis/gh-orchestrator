//! Offline reads for the pull request viewer.

mod checks;
mod commits;
mod conversation;
mod files;
mod http;
mod patches;

pub use checks::{
    ViewerCheck, ViewerCheckApp, ViewerCheckPage, ViewerCheckSuite, ViewerChecksAuthority,
};
pub(crate) use conversation::decode_activity;
pub(crate) use conversation::{LIFECYCLE_FIELDS, decode_lifecycle};
pub(crate) use conversation::{
    REVIEW_REQUEST_FIELDS, SUMMARY_FIELDS, auto_merge_method, decode_item, decode_items,
    decode_metadata, decode_project, decode_requests, decode_review_requests, decode_summary,
    merge_repository, metadata_fields, project_item_fields, review_request_fields,
};
pub use conversation::{
    ViewerActivity, ViewerActor, ViewerComment, ViewerCommentKind, ViewerCommentTarget,
    ViewerCommentVersion, ViewerConnection, ViewerConversationRead, ViewerConversationResult,
    ViewerFreshRead, ViewerLabel, ViewerLifecycleRefresh, ViewerLifecycleState,
    ViewerLifecycleStatus, ViewerLinkedIssue, ViewerMergeMethod, ViewerMergeRepository,
    ViewerMetadata, ViewerMilestone, ViewerPageInfo, ViewerProject, ViewerProjectItem,
    ViewerProjectOption, ViewerProjectStatus, ViewerReaction, ViewerReactionContent,
    ViewerReviewComment, ViewerReviewRequest, ViewerReviewRequests, ViewerReviewThread,
    ViewerReviewer, ViewerSearch, ViewerSummary, ViewerTeam, ViewerThreadReference,
};
pub(crate) use conversation::{ViewerConversationSubject, decode_reactions, decode_threads};
pub(crate) use conversation::{comment_fields, decode_comment, is_hidden};
pub use commits::{COMMIT_FILE_PAGE_SIZE, COMMIT_PAGE_SIZE, PatchSource};
pub use files::{ChangedFile, FILE_LIMIT, FILE_PAGE_SIZE, FileCatalog, FileCatalogPage};
pub use http::{
    ViewerEndpoints, ViewerFilesEndpoints, ViewerFilesError, ViewerFilesSubscription,
    ViewerReadError, ViewerScope,
};
pub(crate) use http::{
    field, graphql_data, matches_graphql_variables, matches_pull_request, object, optional,
    pull_request, pull_request_node, scoped_data, string,
};
pub use patches::{FilePatch, PATCH_BYTE_LIMIT, PATCH_PAGE_LIMIT, PatchPage};

use crate::dashboard::{
    CatalogError, DashboardAddress, DashboardCatalog, DashboardGeneration, DashboardReference,
};
use crate::reads::{Clock, Partition, ReadCoordinator, ReadScope, Transport};
use std::sync::Arc;

/// GitHub's PR node and both commits, as returned by the file catalog and
/// the revision query. The REST file endpoint supplies none of these fields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiffRevision {
    pub id: String,
    pub base: String,
    pub head: String,
}

/// A read to be mapped to the existing GitHub operation by the runtime.
#[derive(Debug, Eq, PartialEq)]
pub enum ViewerRead {
    Conversation,
    Files { after: Option<String> },
    PatchPage {
        number: usize,
        source: PatchSource,
    },
    DiffRevision,
    /// The new version of one changed file, with the head that the pull request has now.
    FileText { path: String, head: String },
}

/// Correlates a reply with the exact planned read, including across retries.
/// The runtime sends it under the address and authenticated scope of its viewer.
#[derive(Clone, Debug)]
pub struct ViewerRequest(Arc<ViewerRead>);

impl ViewerRequest {
    pub fn read(&self) -> &ViewerRead {
        &self.0
    }

    fn matches(&self, pending: Option<&Self>) -> bool {
        pending.is_some_and(|pending| Arc::ptr_eq(&self.0, &pending.0))
    }
}

/// A viewer admission or reply that cannot be used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewerError {
    Dashboard(CatalogError),
    Retired,
    InvalidAddress,
    UnexpectedReply,
    InvalidFilePage,
    InvalidCursor,
    ChecksHeadChanged,
    UnknownThread,
    UnavailableComment,
    InvalidPatchPage,
    PatchLimit,
    DiffRevisionChanged,
}

struct ViewerOrigin {
    incarnation: u128,
    generation: DashboardGeneration,
    address: DashboardAddress,
    dashboard_reference: Option<DashboardReference>,
}

/// Planner for an authenticated viewer. The runtime serializes access, calls
/// `synchronize` before dispatching or applying replies, and owns transport
/// failures, cancellation, activity data and presentation.
pub struct ViewerReads {
    origin: ViewerOrigin,
    scope: ReadScope,
    checks: checks::Checks,
    conversation_reads: conversation::Conversation,
    retired: bool,
    files_visible: bool,
    files_pending: Option<ViewerRequest>,
    loading: Option<files::CatalogLoad>,
    catalog: Option<FileCatalog>,
    revision: Option<(DiffRevision, usize)>,
    patches: patches::Patches,
    texts_pending: Vec<ViewerRequest>,
    /// Commit reads have their own places, so they do not wait for the pull request's patches.
    commit_list: patches::Patches,
    commit_files: patches::Patches,
    /// The verified reply of a commit read, until the runtime takes it.
    payload: Option<Arc<[u8]>>,
}

impl ViewerReads {
    /// Resolves the full reference locally against the signed dashboard
    /// catalog and binds this viewer to the currently installed read lease.
    pub fn from_dashboard(
        catalog: &DashboardCatalog,
        generation: DashboardGeneration,
        reference: &DashboardReference,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Self, ViewerError> {
        let origin = catalog
            .resolve(generation, reference)
            .map_err(ViewerError::Dashboard)?;
        Self::new(ViewerOrigin {
            incarnation: origin.incarnation,
            generation,
            address: origin.address.clone(),
            dashboard_reference: Some(origin.clone()),
        }, reads)
    }

    /// Opens a PR address supplied by the signed app under its installed lease.
    /// GitHub reads and canonical mutation preflights establish access and node identity.
    pub fn from_address(
        incarnation: u128,
        generation: DashboardGeneration,
        address: DashboardAddress,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Self, ViewerError> {
        fn path_component(value: &str) -> bool {
            !value.is_empty() && value.len() <= 100 && !matches!(value, "." | "..")
                && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        }

        if incarnation == 0 || !path_component(&address.owner) || !path_component(&address.repository) || address.number <= 0 {
            return Err(ViewerError::InvalidAddress);
        }
        Self::new(ViewerOrigin { incarnation, generation, address, dashboard_reference: None }, reads)
    }

    fn new(
        origin: ViewerOrigin,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Self, ViewerError> {
        let scope = reads
            .scope(Partition::Authenticated)
            .filter(|_| reads.retained_authenticated_identity() == Some(origin.generation.account))
            .ok_or(ViewerError::Retired)?;
        Ok(Self {
            origin,
            scope,
            checks: checks::Checks::default(),
            conversation_reads: conversation::Conversation::default(),
            retired: false,
            files_visible: false,
            files_pending: None,
            loading: Some(files::CatalogLoad::default()),
            catalog: None,
            revision: None,
            patches: patches::Patches::default(),
            texts_pending: Vec::new(),
            commit_list: patches::Patches::default(),
            commit_files: patches::Patches::default(),
            payload: None,
        })
    }

    pub fn address(&self) -> &DashboardAddress {
        &self.origin.address
    }

    pub fn scope(&self) -> ReadScope {
        self.scope
    }

    /// Rechecks the lease, generation and any dashboard occurrence that admitted the viewer.
    pub fn validate_origin(
        &self,
        dashboard: crate::dashboard_details::DashboardScope<'_>,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), ViewerError> {
        self.check_scope(dashboard.generation, reads)?;
        self.validate_dashboard_reference(dashboard)
    }

    fn validate_dashboard_reference(&self, dashboard: crate::dashboard_details::DashboardScope<'_>) -> Result<(), ViewerError> {
        if let Some(reference) = &self.origin.dashboard_reference {
            dashboard.catalog.resolve(dashboard.generation, reference).map_err(ViewerError::Dashboard)?;
        }
        Ok(())
    }

    /// Permanently retires the viewer when its configuration or physical read
    /// lease is replaced. A later installation cannot revive held replies.
    pub fn synchronize(
        &mut self,
        generation: DashboardGeneration,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), ViewerError> {
        let result = self.check_scope(generation, reads);
        if result.is_err() {
            self.retire();
        }
        result
    }

    fn check_scope(
        &self,
        generation: DashboardGeneration,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), ViewerError> {
        if self.origin.generation != generation || !reads.is_current(self.scope) {
            return Err(ViewerError::Retired);
        }
        self.check_active()
    }

    /// Abandons pending reads and removes retained data for this viewer.
    pub fn retire(&mut self) {
        self.retired = true;
        self.checks = checks::Checks::default();
        self.conversation_reads = conversation::Conversation::default();
        self.files_pending = None;
        self.loading = None;
        self.catalog = None;
        self.revision = None;
        self.patches = patches::Patches::default();
        self.texts_pending.clear();
        self.abandon_commits();
    }

    fn abandon_commits(&mut self) {
        self.commit_list = patches::Patches::default();
        self.commit_files = patches::Patches::default();
        self.payload = None;
    }

    /// Plans a Conversation entry read independently of the Files planner.
    pub fn conversation(&self) -> Result<ViewerRequest, ViewerError> {
        self.check_active()?;
        Ok(ViewerRequest(Arc::new(ViewerRead::Conversation)))
    }

    /// Hides or shows Files. Switching tabs stops new file and REST patch
    /// reads while allowing already admitted work to finish.
    pub fn set_files_visible(&mut self, visible: bool) {
        self.files_visible = visible;
    }

    /// Returns the last completed catalog, or the initial validated prefix
    /// until the first catalog completes.
    pub fn catalog(&self) -> Option<&FileCatalog> {
        self.catalog
            .as_ref()
            .or_else(|| self.loading.as_ref()?.catalog.as_ref())
    }

    /// The catalog revision against which a new patch page may be requested.
    pub fn diff_revision(&self) -> Option<&DiffRevision> {
        self.revision.as_ref().map(|(revision, _)| revision)
    }

    /// Restarts catalog discovery, preserving the last completed catalog and
    /// confirmed patch page until a different revision is observed.
    pub fn refresh_files(&mut self) -> Result<(), ViewerError> {
        self.check_active()?;
        self.files_pending = None;
        self.loading = Some(files::CatalogLoad::default());
        self.patches.abandon();
        self.texts_pending.clear();
        self.abandon_commits();
        Ok(())
    }

    /// Plans the next file catalog page while Files is visible.
    pub fn request_files(&mut self) -> Result<Option<ViewerRequest>, ViewerError> {
        self.check_active()?;
        let Some(load) = self.loading.as_ref() else {
            return Ok(None);
        };
        if !self.files_visible || self.files_pending.is_some() {
            return Ok(None);
        }
        let request = ViewerRequest(Arc::new(ViewerRead::Files {
            after: load.after.clone(),
        }));
        self.files_pending = Some(request.clone());
        Ok(Some(request))
    }

    /// Accepts one GraphQL catalog page, following the cursor supplied by GitHub.
    pub fn accept_files(
        &mut self,
        request: &ViewerRequest,
        page: FileCatalogPage,
    ) -> Result<(), ViewerError> {
        self.check_active()?;
        if !request.matches(self.files_pending.as_ref()) {
            return Err(ViewerError::UnexpectedReply);
        }
        self.files_pending = None;
        let load = self.loading.as_mut().expect("pending catalog has a load");
        if load
            .catalog
            .as_ref()
            .is_some_and(|catalog| catalog.revision != page.revision)
        {
            return self.reject_revision();
        }
        let revision = page.revision.clone();
        let finished = load.accept(page)?;
        if self.revision.as_ref().map(|(current, _)| current) != Some(&revision) {
            self.patches = patches::Patches::default();
            self.commit_list = patches::Patches::default();
            self.commit_files = patches::Patches::default();
            if self
                .catalog
                .as_ref()
                .is_some_and(|catalog| catalog.revision != revision)
            {
                self.catalog = None;
            }
        }
        let changed_files = load
            .catalog
            .as_ref()
            .expect("accepted catalog page")
            .changed_files;
        self.revision = Some((revision, changed_files));
        if finished {
            self.catalog = self.loading.take().and_then(|load| load.catalog);
        }
        Ok(())
    }

    /// Plans an explicit REST page against the current catalog revision. File
    /// paths are matched by name in REST data because the two APIs can order
    /// their results differently.
    pub fn request_patch(&mut self, number: usize) -> Result<Option<ViewerRequest>, ViewerError> {
        self.check_active()?;
        self.patches.request(
            self.files_visible,
            self.revision.as_ref(),
            PatchSource::PullRequest,
            number,
        )
    }

    /// Plans a page of the commit list, or of the files of one commit. A newer
    /// choice replaces a read that still waits, whose reply is then refused.
    pub fn request_commit_page(
        &mut self,
        source: PatchSource,
        number: usize,
    ) -> Result<Option<ViewerRequest>, ViewerError> {
        self.check_active()?;
        let slot = match source {
            PatchSource::PullRequest => return Err(ViewerError::InvalidPatchPage),
            PatchSource::Commits => &mut self.commit_list,
            PatchSource::Commit(_) => &mut self.commit_files,
        };
        slot.abandon();
        slot.request(self.files_visible, self.revision.as_ref(), source, number)
    }

    fn slot(&mut self, request: &ViewerRequest) -> &mut patches::Patches {
        if self.commit_list.awaits(request) {
            &mut self.commit_list
        } else if self.commit_files.awaits(request) {
            &mut self.commit_files
        } else {
            &mut self.patches
        }
    }

    fn awaits_patches(&self, request: &ViewerRequest) -> bool {
        [&self.patches, &self.commit_list, &self.commit_files]
            .into_iter()
            .any(|slot| slot.awaits(request))
    }

    /// Stages a bounded REST page and plans the authoritative revision read.
    pub fn accept_patches(
        &mut self,
        request: &ViewerRequest,
        entries: Vec<FilePatch>,
    ) -> Result<ViewerRequest, ViewerError> {
        self.check_active()?;
        self.slot(request).accept(request, entries, None)
    }

    /// Publishes a staged REST page only when the node, base and head match.
    pub fn confirm_patches(
        &mut self,
        request: &ViewerRequest,
        revision: &DiffRevision,
    ) -> Result<(), ViewerError> {
        self.check_active()?;
        match self.slot(request).confirm(request, revision) {
            Err(ViewerError::DiffRevisionChanged) => self.reject_revision(),
            result => {
                self.payload = result?;
                Ok(())
            }
        }
    }

    /// Plans the read of a changed file at the head of the current revision. Only a path of
    /// the catalog and that exact commit reach GitHub.
    pub fn request_file_text(
        &mut self,
        path: &str,
        head: &str,
    ) -> Result<ViewerRequest, ViewerError> {
        self.check_active()?;
        let commit = matches!(head.len(), 40 | 64)
            && head.bytes().all(|byte| byte.is_ascii_hexdigit());
        if self.diff_revision().is_none_or(|revision| revision.head != head) {
            return Err(ViewerError::DiffRevisionChanged);
        }
        if !commit || self.catalog().is_none_or(|catalog| catalog.file(path).is_none()) {
            return Err(ViewerError::InvalidFilePage);
        }
        let request = ViewerRequest(Arc::new(ViewerRead::FileText {
            path: path.into(),
            head: head.into(),
        }));
        self.texts_pending.push(request.clone());
        Ok(request)
    }

    /// Ends a file read. A reply for another head commit must not reach the diff.
    fn accept_file_text(
        &mut self,
        request: &ViewerRequest,
        current_head: &str,
    ) -> Result<(), ViewerError> {
        self.check_active()?;
        self.texts_pending.retain(|pending| !request.matches(Some(pending)));
        match request.read() {
            ViewerRead::FileText { head, .. } if head == current_head => Ok(()),
            ViewerRead::FileText { .. } => self.reject_revision(),
            _ => Err(ViewerError::UnexpectedReply),
        }
    }

    /// The verified reply of the commit read that just completed.
    pub fn take_payload(&mut self) -> Option<Arc<[u8]>> {
        self.payload.take()
    }

    /// The last verified REST page retained by this planner.
    pub fn patch_page(&self) -> Option<&PatchPage> {
        self.patches.confirmed.as_ref()
    }

    /// Releases the matching pending read after failure or cancellation.
    /// The same catalog cursor or patch page can be retried.
    pub fn abandon(&mut self, request: &ViewerRequest) {
        if request.matches(self.files_pending.as_ref()) {
            self.files_pending = None;
        }
        self.slot(request).abandon_request(request);
        self.texts_pending.retain(|pending| !request.matches(Some(pending)));
    }

    fn check_active(&self) -> Result<(), ViewerError> {
        if self.retired {
            Err(ViewerError::Retired)
        } else {
            Ok(())
        }
    }

    fn reject_revision(&mut self) -> Result<(), ViewerError> {
        self.revision = None;
        self.files_pending = None;
        self.loading = None;
        self.patches = patches::Patches::default();
        self.texts_pending.clear();
        self.abandon_commits();
        Err(ViewerError::DiffRevisionChanged)
    }
}
