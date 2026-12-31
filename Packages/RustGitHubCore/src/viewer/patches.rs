use super::{
    DiffRevision, FILE_LIMIT, FILE_PAGE_SIZE, PatchSource, ViewerError, ViewerRead, ViewerRequest,
};
use std::sync::Arc;

/// Maximum REST patch page number admitted by GitHub.
pub const PATCH_PAGE_LIMIT: usize = FILE_LIMIT / FILE_PAGE_SIZE;
/// Byte budget for confirmed patch text, matching the Swift viewer's limit.
pub const PATCH_BYTE_LIMIT: usize = 16_777_216;

/// A REST file row. Patch text keeps its original unified-diff coordinates.
#[derive(Debug, Eq, PartialEq)]
pub struct FilePatch {
    pub filename: String,
    pub previous_filename: Option<String>,
    pub sha: String,
    pub patch: Option<String>,
}

impl FilePatch {
    /// The Swift viewer's explanation when GitHub omits patch text.
    pub fn unavailable(&self) -> Option<&'static str> {
        self.patch
            .is_none()
            .then_some("GitHub did not supply a text patch for this file.")
    }
}

/// A REST page paired with its validated GraphQL revision.
#[derive(Debug)]
pub struct PatchPage {
    pub number: usize,
    pub revision: DiffRevision,
    pub entries: Vec<FilePatch>,
    pub next_page: Option<usize>,
}

enum Pending {
    Fetch {
        request: ViewerRequest,
        revision: DiffRevision,
        changed_files: usize,
    },
    Verify {
        request: ViewerRequest,
        page: PatchPage,
        payload: Option<Arc<[u8]>>,
    },
}

impl Pending {
    fn request(&self) -> &ViewerRequest {
        match self {
            Self::Fetch { request, .. } | Self::Verify { request, .. } => request,
        }
    }
}

#[derive(Default)]
pub(super) struct Patches {
    pending: Option<Pending>,
    pub confirmed: Option<PatchPage>,
}

impl Patches {
    pub(super) fn awaits(&self, request: &ViewerRequest) -> bool {
        request.matches(self.pending.as_ref().map(Pending::request))
    }

    pub fn request(
        &mut self,
        visible: bool,
        revision: Option<&(DiffRevision, usize)>,
        source: PatchSource,
        number: usize,
    ) -> Result<Option<ViewerRequest>, ViewerError> {
        if !source.has_page(number) {
            return Err(ViewerError::InvalidPatchPage);
        }
        let Some((revision, changed_files)) = revision else {
            return Ok(None);
        };
        let past = source == PatchSource::PullRequest
            && (number - 1) * FILE_PAGE_SIZE >= *changed_files;
        if !visible || self.pending.is_some() || past {
            return Ok(None);
        }
        let request = ViewerRequest(Arc::new(ViewerRead::PatchPage { number, source }));
        self.pending = Some(Pending::Fetch {
            request: request.clone(),
            revision: revision.clone(),
            changed_files: *changed_files,
        });
        Ok(Some(request))
    }

    pub fn accept(
        &mut self,
        request: &ViewerRequest,
        entries: Vec<FilePatch>,
        payload: Option<Arc<[u8]>>,
    ) -> Result<ViewerRequest, ViewerError> {
        let ViewerRead::PatchPage { number, .. } = *request.read() else {
            return Err(ViewerError::UnexpectedReply);
        };
        let Some(Pending::Fetch {
            request: pending, ..
        }) = &self.pending
        else {
            return Err(ViewerError::UnexpectedReply);
        };
        if !request.matches(Some(pending)) {
            return Err(ViewerError::UnexpectedReply);
        }
        let Some(Pending::Fetch {
            revision,
            changed_files,
            ..
        }) = self.pending.take()
        else {
            unreachable!("checked pending patch fetch");
        };
        if entries.len() > FILE_PAGE_SIZE {
            return Err(ViewerError::InvalidPatchPage);
        }
        let bytes = entries
            .iter()
            .filter_map(|file| file.patch.as_ref())
            .try_fold(0usize, |total, patch| total.checked_add(patch.len()))
            .filter(|&total| total <= PATCH_BYTE_LIMIT);
        if bytes.is_none() {
            return Err(ViewerError::PatchLimit);
        }
        let next_page = (entries.len() == FILE_PAGE_SIZE
            && number * FILE_PAGE_SIZE < changed_files.min(FILE_LIMIT))
        .then_some(number + 1);
        let request = ViewerRequest(Arc::new(ViewerRead::DiffRevision));
        let page = PatchPage {
            number,
            revision,
            entries,
            next_page,
        };
        self.pending = Some(Pending::Verify {
            request: request.clone(),
            page,
            payload,
        });
        Ok(request)
    }

    pub fn confirm(
        &mut self,
        request: &ViewerRequest,
        revision: &DiffRevision,
    ) -> Result<Option<Arc<[u8]>>, ViewerError> {
        let Some(Pending::Verify {
            request: pending, ..
        }) = &self.pending
        else {
            return Err(ViewerError::UnexpectedReply);
        };
        if !request.matches(Some(pending)) {
            return Err(ViewerError::UnexpectedReply);
        }
        let Some(Pending::Verify { page, payload, .. }) = self.pending.take() else {
            unreachable!("checked pending revision read");
        };
        if page.revision != *revision {
            return Err(ViewerError::DiffRevisionChanged);
        }
        self.confirmed = Some(page);
        Ok(payload)
    }

    pub fn abandon(&mut self) {
        self.pending = None;
    }

    pub fn abandon_request(&mut self, request: &ViewerRequest) {
        if self.awaits(request) {
            self.abandon();
        }
    }
}
