use super::*;
use crate::{CompositionState, backend::Backend};
use gh_backend::{Completion, Ticket};
use pull_request_feature_ui::host::drawn_host;
use std::{cell::Cell, io, path::Path, rc::Rc, sync::Arc};

/// Counts what reaches the service.
struct Service(Rc<Cell<usize>>);

impl gh_backend::Backend for Service {
    fn open(&self, _: Scope) -> Option<ScopeId> {
        Some(ScopeId(1))
    }

    fn submit(
        &mut self,
        _: ScopeId,
        _: Option<Authority>,
        _: Value,
        _: Completion,
    ) -> Option<Ticket> {
        self.0.set(self.0.get() + 1);
        Some(Ticket(1))
    }

    fn cancel(&self, _: Ticket) {}
    fn close(&self, _: ScopeId) {}
    fn shutdown(&self) {}
}

struct NoFiles;

impl gh_platform::Storage for NoFiles {
    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn replace(&self, _: &Path, _: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

#[test]
fn a_read_only_viewer_sends_no_write() {
    let sent = Rc::new(Cell::new(0));
    let storage: Arc<dyn gh_platform::Storage> = Arc::new(NoFiles);
    let (document, _) = crate::storage::load(storage.as_ref(), Path::new("settings"));
    let composition = Rc::new_cyclic(|weak| {
        std::cell::RefCell::new(CompositionState::test(
            document,
            Backend::new(weak.clone(), Box::new(Service(sent.clone()))),
            storage,
        ))
    });
    let write = |host| {
        write_viewer(
            &composition,
            &ViewerScope(ScopeId(1)),
            Authority([0; 16]),
            Value::Null,
            Uuid::nil(),
            "acknowledged",
            |_, _, _| {},
            host,
        )
    };
    assert!(!write(drawn_host()));
    assert_eq!(sent.get(), 0);
    let writes = NativeHost {
        read_only: false,
        ..drawn_host()
    };
    assert!(write(writes));
    assert_eq!(sent.get(), 1);
}
