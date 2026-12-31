use gh_rust_github_core::{dashboard::*, reads::*, viewer::*};
use std::time::Duration;

#[path = "viewer/http.rs"]
mod http;

const GENERATION: DashboardGeneration = DashboardGeneration {
    account: SessionIdentity(7),
    configuration: 8,
    epoch: 1,
};
const CREDENTIALS: CredentialScope = CredentialScope {
    session: GENERATION.account,
    lease: LeaseId(9),
};
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SELECTED: &str = "Sources/File2100.swift";

struct Offline;

impl Clock for Offline {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

impl Transport for Offline {
    fn send(&mut self, _: AttemptId, _: ReadScope, _: &ReadRequest, _: Option<&Validator>) {
        panic!("this fixture must not send HTTP");
    }

    fn cancel(&mut self, _: AttemptId) {
        panic!("this fixture must not admit HTTP");
    }
}

fn setup() -> (
    DashboardCatalog,
    DashboardReference,
    ReadCoordinator<Offline, Offline>,
) {
    let mut reads = ReadCoordinator::new(Offline, Offline, ReadPolicy::STANDARD);
    reads.install_credentials(CREDENTIALS).unwrap();
    let (dashboard, reference) = dashboard();
    (dashboard, reference, reads)
}

fn dashboard() -> (DashboardCatalog, DashboardReference) {
    let mut dashboard = DashboardCatalog::new(1);
    dashboard.install(GENERATION).unwrap();
    let mut listing = dashboard
        .begin(
            GENERATION,
            ListingCategory::Authored,
            Origin::new("https", "fixture.invalid", None),
            "/graphql",
            50,
        )
        .unwrap();
    listing
        .accept_page(SearchPage {
            issue_count: 1,
            has_next_page: false,
            end_cursor: None,
            nodes: &[SearchNode::PullRequest(PullRequestNode {
                repository: Some("fixture/project"),
                number: Some(1),
                title: Some("Viewer fixture"),
                url: Some("https://fixture.invalid/pull/1"),
                author: Some("reviewer"),
                is_draft: Some(false),
                updated_at: Some("2026-10-10T00:00:00Z"),
                head: Some(HEAD),
                ..PullRequestNode::default()
            })],
            access: &[],
        })
        .unwrap();
    let reference = dashboard.publish(listing).unwrap().rows[0]
        .reference
        .clone()
        .unwrap();
    (dashboard, reference)
}

fn viewer() -> ViewerReads {
    let (catalog, reference, reads) = setup();
    ViewerReads::from_dashboard(&catalog, GENERATION, &reference, &reads).unwrap()
}

fn rev() -> DiffRevision {
    DiffRevision {
        id: "PR_fixture".into(),
        base: "base".into(),
        head: HEAD.into(),
    }
}

fn file(number: usize) -> ChangedFile {
    ChangedFile {
        path: format!("Sources/File{number}.swift"),
        additions: 2,
        deletions: 1,
        change_type: "MODIFIED".into(),
        viewer_viewed_state: "UNVIEWED".into(),
    }
}

fn catalog_page(total: usize, files: Vec<ChangedFile>, next: Option<&str>) -> FileCatalogPage {
    FileCatalogPage {
        revision: rev(),
        changed_files: total,
        files,
        has_next_page: next.is_some(),
        end_cursor: next.map(str::to_owned),
    }
}

fn patch(filename: String, text: Option<String>) -> FilePatch {
    FilePatch {
        filename,
        previous_filename: None,
        sha: "blob".into(),
        patch: text,
    }
}

fn show_one_file(viewer: &mut ViewerReads) {
    viewer.set_files_visible(true);
    let request = viewer.request_files().unwrap().unwrap();
    viewer
        .accept_files(&request, catalog_page(1, vec![file(1)], None))
        .unwrap();
}

#[test]
fn conversation_is_independent_and_the_selected_file_survives_later_patch_paging() {
    let mut viewer = viewer();
    assert_eq!(
        viewer.conversation().unwrap().read(),
        &ViewerRead::Conversation
    );
    assert!(viewer.request_files().unwrap().is_none());
    assert!(viewer.request_patch(1).unwrap().is_none());

    viewer.set_files_visible(true);
    let mut after = None;
    for page in 1..=21 {
        let request = viewer.request_files().unwrap().unwrap();
        assert_eq!(request.read(), &ViewerRead::Files { after });
        let start = (page - 1) * FILE_PAGE_SIZE + 1;
        let end = page * FILE_PAGE_SIZE;
        after = (page < 21).then(|| format!("files-{end}"));
        viewer
            .accept_files(
                &request,
                catalog_page(2_100, (start..=end).map(file).collect(), after.as_deref()),
            )
            .unwrap();
        assert_eq!(viewer.catalog().unwrap().files().len(), end);
    }
    assert!(viewer.request_files().unwrap().is_none());
    let catalog = viewer.catalog().unwrap();
    assert!(!catalog.is_truncated());
    let (selected, cursor) = catalog.file(SELECTED).unwrap();
    assert_eq!(selected.path, SELECTED);
    assert_eq!(cursor, Some("files-2000"));

    let mut selected_patch = String::from("@@ -1,5501 +1,5502 @@\n");
    for line in 1..5500 {
        selected_patch.push_str(&format!(
            " unchanged line {line} of the selected fixture file\n"
        ));
    }
    selected_patch.push_str(include_str!("fixtures/viewer/selected-tail.diff"));
    assert!(selected_patch.len() > 64 * 1024);

    for number in 1..=21 {
        let request = viewer.request_patch(number).unwrap().unwrap();
        assert_eq!(request.read(), &ViewerRead::PatchPage {
            number,
            source: PatchSource::PullRequest,
        });
        let start = (number - 1) * FILE_PAGE_SIZE + 1;
        let end = number * FILE_PAGE_SIZE;
        // REST listing order can differ from GraphQL order.
        let entries = (start..=end)
            .rev()
            .map(|index| {
                let path = file(index).path;
                let text = (path == SELECTED).then(|| selected_patch.clone());
                patch(path, text)
            })
            .collect();
        let verify = viewer.accept_patches(&request, entries).unwrap();
        assert_eq!(verify.read(), &ViewerRead::DiffRevision);
        assert!(viewer.patch_page().is_none_or(|page| page.number < number));
        viewer.confirm_patches(&verify, &rev()).unwrap();
        assert_eq!(
            viewer.patch_page().unwrap().next_page,
            (number < 21).then_some(number + 1)
        );
    }
    assert!(viewer.request_patch(22).unwrap().is_none());
    let page = viewer.patch_page().unwrap();
    let selected = page
        .entries
        .iter()
        .find(|row| row.filename == SELECTED)
        .unwrap();
    let text = selected.patch.as_deref().unwrap();
    assert_eq!(text, selected_patch);
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines[0], "@@ -1,5501 +1,5502 @@");
    assert_eq!(lines[5500], "-old line 5500 of the selected fixture file");
    assert_eq!(lines[5501], "+new line 5500 of the selected fixture file");
    assert_eq!(
        lines[5502],
        "+inserted line 5501 of the selected fixture file"
    );
    assert_eq!(lines[5503], " line 5501 of the selected fixture file");

    viewer.set_files_visible(false);
    assert_eq!(
        viewer.conversation().unwrap().read(),
        &ViewerRead::Conversation
    );
    assert!(viewer.request_patch(21).unwrap().is_none());
    assert!(viewer.request_files().unwrap().is_none());
    assert_eq!(viewer.patch_page().unwrap().number, 21);
}

#[test]
fn files_and_patch_admission_overlap_but_hidden_files_issue_no_further_reads() {
    let mut viewer = viewer();
    viewer.set_files_visible(true);
    let request = viewer.request_files().unwrap().unwrap();
    viewer
        .accept_files(&request, catalog_page(2, vec![file(1)], Some("second")))
        .unwrap();
    let request = viewer.request_patch(1).unwrap().unwrap();
    assert!(viewer.request_patch(1).unwrap().is_none());
    let verify = viewer
        .accept_patches(&request, vec![patch(file(1).path, None)])
        .unwrap();
    viewer.set_files_visible(false);
    assert!(viewer.request_files().unwrap().is_none());
    viewer.confirm_patches(&verify, &rev()).unwrap();
    assert!(viewer.request_patch(1).unwrap().is_none());
    assert!(viewer.patch_page().unwrap().entries[0].patch.is_none());
    viewer.set_files_visible(true);
    assert_eq!(
        viewer.request_files().unwrap().unwrap().read(),
        &ViewerRead::Files {
            after: Some("second".into())
        }
    );
}

#[test]
fn validates_each_part_of_the_diff_revision_before_publishing() {
    for different in [
        DiffRevision {
            id: "different".into(),
            ..rev()
        },
        DiffRevision {
            base: "different".into(),
            ..rev()
        },
        DiffRevision {
            head: "different".into(),
            ..rev()
        },
    ] {
        let mut viewer = viewer();
        show_one_file(&mut viewer);
        let request = viewer.request_patch(1).unwrap().unwrap();
        let verify = viewer
            .accept_patches(
                &request,
                vec![patch(file(1).path, Some("+old good".into()))],
            )
            .unwrap();
        viewer.confirm_patches(&verify, &rev()).unwrap();

        let request = viewer.request_patch(1).unwrap().unwrap();
        let verify = viewer
            .accept_patches(
                &request,
                vec![patch(file(1).path, Some("+unverified".into()))],
            )
            .unwrap();
        assert_eq!(
            viewer.confirm_patches(&verify, &different),
            Err(ViewerError::DiffRevisionChanged)
        );
        assert!(viewer.patch_page().is_none());
        assert!(viewer.request_patch(1).unwrap().is_none());
        assert!(viewer.catalog().unwrap().file(&file(1).path).is_some());
        viewer.refresh_files().unwrap();
        let request = viewer.request_files().unwrap().unwrap();
        viewer
            .accept_files(
                &request,
                FileCatalogPage {
                    revision: different,
                    ..catalog_page(1, vec![file(1)], None)
                },
            )
            .unwrap();
        assert!(viewer.request_patch(1).unwrap().is_some());
    }
}

#[test]
fn failed_refresh_and_abandonment_leave_last_good_and_fence_late_replies() {
    let mut viewer = viewer();
    show_one_file(&mut viewer);
    let first = viewer.request_patch(1).unwrap().unwrap();
    let verify = viewer
        .accept_patches(&first, vec![patch(file(1).path, None)])
        .unwrap();
    viewer.confirm_patches(&verify, &rev()).unwrap();

    let abandoned = viewer.request_patch(1).unwrap().unwrap();
    let late = viewer
        .accept_patches(&abandoned, vec![patch(file(2).path, None)])
        .unwrap();
    viewer.refresh_files().unwrap();
    assert_eq!(
        viewer.confirm_patches(&late, &rev()),
        Err(ViewerError::UnexpectedReply)
    );
    assert_eq!(
        viewer.patch_page().unwrap().entries[0].filename,
        file(1).path
    );
    let first = viewer.request_files().unwrap().unwrap();
    viewer.abandon(&first);
    let retry = viewer.request_files().unwrap().unwrap();
    assert_eq!(first.read(), retry.read());
    assert_eq!(
        viewer.accept_files(&first, catalog_page(1, vec![file(3)], None)),
        Err(ViewerError::UnexpectedReply)
    );
    viewer
        .accept_files(&retry, catalog_page(2, vec![file(2)], Some("two")))
        .unwrap();

    let second = viewer.request_files().unwrap().unwrap();
    assert_eq!(
        viewer.accept_files(&second, catalog_page(2, vec![file(3)], Some("two"))),
        Err(ViewerError::InvalidCursor)
    );
    assert_eq!(viewer.catalog().unwrap().files(), &[file(1)]);
    let retry = viewer.request_files().unwrap().unwrap();
    viewer
        .accept_files(&retry, catalog_page(2, vec![file(2), file(3)], None))
        .unwrap();
    assert_eq!(viewer.catalog().unwrap().files(), &[file(2), file(3)]);
}

#[test]
fn rejects_stale_dashboard_references_and_retires_held_work_on_lease_change() {
    let (mut catalog, reference, mut reads) = setup();
    let forged = DashboardReference {
        id: reference.id + 1,
        ..reference.clone()
    };
    assert!(matches!(
        ViewerReads::from_dashboard(&catalog, GENERATION, &forged, &reads),
        Err(ViewerError::Dashboard(CatalogError::StaleReference))
    ));
    let mut viewer = ViewerReads::from_dashboard(&catalog, GENERATION, &reference, &reads).unwrap();
    show_one_file(&mut viewer);
    let request = viewer.request_patch(1).unwrap().unwrap();
    let held = viewer.accept_patches(&request, vec![]).unwrap();
    reads
        .install_credentials(CredentialScope {
            lease: LeaseId(10),
            ..CREDENTIALS
        })
        .unwrap();
    assert_eq!(
        viewer.synchronize(GENERATION, &reads),
        Err(ViewerError::Retired)
    );
    assert_eq!(
        viewer.confirm_patches(&held, &rev()),
        Err(ViewerError::Retired)
    );
    assert!(viewer.catalog().is_none());
    assert!(viewer.patch_page().is_none());
    assert!(matches!(viewer.conversation(), Err(ViewerError::Retired)));

    catalog.retire_configuration(GENERATION);
    assert!(matches!(
        ViewerReads::from_dashboard(&catalog, GENERATION, &reference, &reads),
        Err(ViewerError::Dashboard(CatalogError::ExpiredReference))
    ));
}

#[test]
fn bounds_file_rows_cursor_progress_patch_rows_and_patch_bytes() {
    let mut viewer = viewer();
    viewer.set_files_visible(true);
    let request = viewer.request_files().unwrap().unwrap();
    assert_eq!(
        viewer.accept_files(
            &request,
            catalog_page(101, (1..=101).map(file).collect(), None)
        ),
        Err(ViewerError::InvalidFilePage)
    );

    let request = viewer.request_files().unwrap().unwrap();
    assert_eq!(
        viewer.accept_files(&request, catalog_page(1, vec![file(1)], Some(" "))),
        Err(ViewerError::InvalidCursor)
    );

    for page in 1..=30 {
        let request = viewer.request_files().unwrap().unwrap();
        let start = (page - 1) * FILE_PAGE_SIZE + 1;
        viewer
            .accept_files(
                &request,
                catalog_page(
                    3_001,
                    (start..start + FILE_PAGE_SIZE).map(file).collect(),
                    Some(&format!("more-{page}")),
                ),
            )
            .unwrap();
    }
    assert_eq!(viewer.catalog().unwrap().files().len(), FILE_LIMIT);
    assert!(viewer.catalog().unwrap().is_truncated());
    assert!(viewer.request_files().unwrap().is_none());
    for page in [0, 31] {
        assert!(matches!(
            viewer.request_patch(page),
            Err(ViewerError::InvalidPatchPage)
        ));
    }

    let request = viewer.request_patch(30).unwrap().unwrap();
    assert!(matches!(
        viewer.accept_patches(
            &request,
            (1..=101).map(|i| patch(i.to_string(), None)).collect()
        ),
        Err(ViewerError::InvalidPatchPage)
    ));
    let request = viewer.request_patch(30).unwrap().unwrap();
    assert!(matches!(
        viewer.accept_patches(
            &request,
            vec![patch(file(1).path, Some("x".repeat(PATCH_BYTE_LIMIT + 1)))]
        ),
        Err(ViewerError::PatchLimit)
    ));
    let request = viewer.request_patch(30).unwrap().unwrap();
    let verify = viewer
        .accept_patches(
            &request,
            (1..=100).map(|i| patch(i.to_string(), None)).collect(),
        )
        .unwrap();
    viewer.confirm_patches(&verify, &rev()).unwrap();
    assert_eq!(viewer.patch_page().unwrap().next_page, None);

    viewer.refresh_files().unwrap();
    for page in 1..=FILE_LIMIT {
        let request = viewer.request_files().unwrap().unwrap();
        viewer
            .accept_files(
                &request,
                catalog_page(2, vec![file(1)], Some(&format!("duplicate-{page}"))),
            )
            .unwrap();
    }
    assert!(viewer.request_files().unwrap().is_none());
    assert!(viewer.catalog().unwrap().is_truncated());
    assert_eq!(viewer.catalog().unwrap().files(), &[file(1)]);
}
