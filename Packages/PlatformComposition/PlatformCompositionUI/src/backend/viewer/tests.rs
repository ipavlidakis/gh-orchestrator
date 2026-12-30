use super::*;
use crate::{CompositionState, backend::Backend};
use gh_backend::{Completion, Ticket};
use pull_request_feature_core::review::{Attempt, one_of_each_write};
use pull_request_feature_ui::host::{Writes, drawn_host};
use std::{cell::Cell, collections::BTreeSet, io, path::Path, rc::Rc, sync::Arc};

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

/// Every change in the group that switches it. The last three have no control yet.
const GROUPS: [(&str, &[&str]); 11] = [
    ("viewed", &["setFileViewed"]),
    ("resolve", &["setResolved"]),
    ("react", &["setReaction"]),
    ("delete", &["deleteComment"]),
    ("discuss", &["reply", "addComment"]),
    ("review", &["submitReview"]),
    (
        "comment",
        &[
            "addLineComment",
            "updateComment",
            "updateText",
            "addFileComment",
        ],
    ),
    (
        "metadata",
        &[
            "requestReviewers",
            "updateReviewers",
            "setAssignees",
            "setLabels",
            "setMilestone",
            "addProjectItem",
            "removeProjectItem",
            "setProjectStatus",
        ],
    ),
    ("tasks", &["setDescriptionTask"]),
    ("lifecycle", &["updateLifecycle"]),
    ("merge", &["merge"]),
];

fn only(group: &str, on: bool) -> Writes {
    let flag = |name| (name == group) == on;
    Writes {
        viewed: flag("viewed"),
        resolve: flag("resolve"),
        react: flag("react"),
        delete: flag("delete"),
        discuss: flag("discuss"),
        comment: flag("comment"),
        tasks: flag("tasks"),
        review: flag("review"),
        metadata: flag("metadata"),
        lifecycle: flag("lifecycle"),
        merge: flag("merge"),
        title: flag("title"),
    }
}

#[test]
fn a_viewer_sends_only_the_writes_of_its_host() {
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
    let write = |tag: &str, fields: Value, writes| {
        let before = sent.get();
        let accepted = write_viewer(
            &composition,
            &ViewerScope(ScopeId(1)),
            Authority([0; 16]),
            write_command(Value::Null, tag, fields, Uuid::nil()),
            Uuid::nil(),
            "acknowledged",
            |_, _, _| {},
            NativeHost {
                writes,
                ..drawn_host()
            },
        );
        assert_eq!(sent.get() - before, usize::from(accepted), "{tag}");
        accepted
    };
    // What the core encodes, then the changes that are built outside of its actions.
    let mut changes: Vec<(&str, Value)> = one_of_each_write()
        .into_iter()
        .map(|action| {
            let attempt = Attempt {
                id: Uuid::nil(),
                action,
            };
            let (tag, fields, _) = attempt.operation();
            (tag, fields)
        })
        .collect();
    let others = [
        "setFileViewed",
        "addComment",
        "addFileComment",
        "setReaction",
    ];
    changes.extend(others.map(|tag| (tag, Value::Null)));
    let listed: BTreeSet<&str> = GROUPS.iter().flat_map(|(_, tags)| *tags).copied().collect();
    let encoded: BTreeSet<&str> = changes.iter().map(|(tag, _)| *tag).collect();
    assert_eq!(encoded, listed);

    for (tag, fields) in changes {
        let group = GROUPS.iter().find(|(_, tags)| tags.contains(&tag));
        let (group, _) = group.expect(tag);
        assert!(write(tag, fields.clone(), Writes::ALL), "{tag}");
        assert!(write(tag, fields.clone(), only(group, true)), "{tag}");
        let mut off = only(group, false);
        // The title has a switch of its own too.
        off.title &= tag != "updateText";
        if tag == "updateText" {
            assert!(write(tag, fields.clone(), only("title", true)), "{tag}");
        }
        assert!(!write(tag, fields, off), "{tag}");
    }
    assert!(!write("unknownChange", Value::Null, Writes::ALL));
}
