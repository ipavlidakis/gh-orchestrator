use gh_rust_github_core::dashboard::*;
use gh_rust_github_core::reads::{Origin, SessionIdentity};

const INITIAL: DashboardGeneration = DashboardGeneration {
    account: SessionIdentity(7),
    configuration: 8,
    epoch: 1,
};
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const UPPER_HEAD: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn catalog() -> DashboardCatalog {
    let mut catalog = DashboardCatalog::new(1);
    catalog.install(INITIAL).unwrap();
    catalog
}

fn start(
    catalog: &mut DashboardCatalog,
    generation: DashboardGeneration,
    category: ListingCategory<'_>,
) -> DashboardRefresh {
    catalog
        .begin(
            generation,
            category,
            Origin::new("https", "fixture.invalid", None),
            "/graphql",
            50,
        )
        .unwrap()
}

fn row<'a>(repository: &'a str, number: i64, head: &'a str) -> SearchNode<'a> {
    SearchNode::PullRequest(PullRequestNode {
        repository: Some(repository),
        number: Some(number),
        title: Some("Fixture pull request"),
        url: Some("https://fixture.invalid/pull/1"),
        author: Some("reviewer"),
        is_draft: Some(false),
        updated_at: Some("2026-10-10T00:00:00Z"),
        head: Some(head),
        commit: Some(HEAD),
        review_decision: Some("APPROVED"),
        mergeable: Some("CONFLICTING"),
        rollup: SearchRollup::Reported("SUCCESS"),
        ..PullRequestNode::default()
    })
}

fn page<'a>(nodes: &'a [SearchNode<'a>], access: &'a [SearchAccess<'a>]) -> SearchPage<'a> {
    SearchPage {
        issue_count: nodes.len() as i64,
        has_next_page: false,
        end_cursor: None,
        nodes,
        access,
    }
}

fn issue(
    catalog: &mut DashboardCatalog,
    generation: DashboardGeneration,
    category: ListingCategory<'_>,
    head: &str,
) -> DashboardReference {
    let mut refresh = start(catalog, generation, category);
    refresh
        .accept_page(page(&[row("fixture/project", 1, head)], &[]))
        .unwrap();
    catalog.publish(refresh).unwrap().rows[0]
        .reference
        .clone()
        .unwrap()
}

#[test]
fn maps_two_pages_and_preserves_partial_access_deduplication_and_group_order() {
    // The typed inputs exercise the same partial-access shapes as #28.
    let mut catalog = catalog();
    let mut refresh = start(
        &mut catalog,
        INITIAL,
        ListingCategory::Observed(&["Fixture/Project", "other/repo"]),
    );
    let first = [
        row("fixture/project", 1, UPPER_HEAD),
        SearchNode::Null,
        SearchNode::Other,
        row("other/repo", 2, OTHER_HEAD),
    ];
    let first_access = [SearchAccess {
        index: 1,
        kind: AccessKind::DeniedRow,
        message: "Repository restricted",
    }];
    assert!(refresh.request().is_some());
    refresh
        .accept_page(SearchPage {
            issue_count: 7,
            has_next_page: true,
            end_cursor: Some("search-next"),
            ..page(&first, &first_access)
        })
        .unwrap();
    let body = String::from_utf8(refresh.request().unwrap().body.unwrap()).unwrap();
    assert!(body.contains(r#""cursor":"search-next""#));

    let second = [
        row("FIXTURE/PROJECT", 1, OTHER_HEAD),
        row("fixture/project", 3, HEAD),
        row("fixture/project", 4, HEAD),
    ];
    let second_access = [
        SearchAccess {
            index: 1,
            kind: AccessKind::Head,
            message: "Head restricted",
        },
        SearchAccess {
            index: 2,
            kind: AccessKind::Checks,
            message: "Checks restricted",
        },
        SearchAccess {
            index: -1,
            kind: AccessKind::Checks,
            message: "Unassociated field",
        },
    ];
    refresh.accept_page(page(&second, &second_access)).unwrap();
    assert!(refresh.request().is_none());
    assert!(catalog.last_good(DashboardCategory::Observed).is_none());

    let snapshot = catalog.publish(refresh).unwrap();
    assert_eq!(
        snapshot
            .rows
            .iter()
            .map(|row| row.address.number)
            .collect::<Vec<_>>(),
        [1, 3, 4, 2]
    );
    let first = &snapshot.rows[0];
    assert_eq!(first.address.owner, "Fixture");
    assert_eq!(first.address.repository, "Project");
    assert_eq!(first.title, "Fixture pull request");
    assert_eq!(first.author.as_deref(), Some("reviewer"));
    assert_eq!(first.updated_at, "2026-10-10T00:00:00Z");
    assert_eq!(
        (first.review, first.mergeable, first.checks),
        (Review::Approved, Mergeable::Conflicting, Check::Passing)
    );
    assert_eq!(first.reference.as_ref().unwrap().head, HEAD);
    assert_eq!(snapshot.rows[1].checks, Check::Unavailable);
    assert!(snapshot.rows[1].reference.is_none());
    assert_eq!(snapshot.rows[2].checks, Check::Unavailable);
    assert!(snapshot.rows[2].reference.is_some());
    assert_eq!(snapshot.rows[3].checks, Check::Unavailable);
    assert_eq!(snapshot.warnings.len(), 4);
    assert_eq!(
        (snapshot.warnings[0].page, snapshot.warnings[0].index),
        (0, 1)
    );
    assert_eq!(snapshot.warnings[0].kind, AccessKind::DeniedRow);
    assert!(snapshot.warnings[0].address.is_none());
    assert_eq!(
        (snapshot.warnings[1].page, snapshot.warnings[1].index),
        (1, 1)
    );
    assert_eq!(snapshot.warnings[1].address.as_ref().unwrap().number, 3);
    assert_eq!(snapshot.warnings[2].message, "Checks restricted");
    assert_eq!(snapshot.warnings[3].index, -1);
    assert!(snapshot.warnings[3].address.is_none());
}

#[test]
fn resolves_only_the_entire_current_reference_and_keeps_same_head_ids() {
    let mut catalog = catalog();
    let issued = issue(&mut catalog, INITIAL, ListingCategory::Authored, UPPER_HEAD);
    let reviewed = issue(
        &mut catalog,
        INITIAL,
        ListingCategory::ReviewRequested,
        HEAD,
    );
    assert_ne!(issued.id, reviewed.id);
    assert_eq!(catalog.resolve(INITIAL, &issued), Ok(&issued));
    assert_eq!(catalog.resolve(INITIAL, &reviewed), Ok(&reviewed));
    assert_eq!(
        issue(&mut catalog, INITIAL, ListingCategory::Authored, HEAD),
        issued
    );

    for tampered in [
        DashboardReference {
            id: issued.id + 100,
            ..issued.clone()
        },
        DashboardReference {
            category: DashboardCategory::ReviewRequested,
            ..issued.clone()
        },
        DashboardReference {
            address: DashboardAddress {
                number: 2,
                ..issued.address.clone()
            },
            ..issued.clone()
        },
        DashboardReference {
            head: OTHER_HEAD.into(),
            ..issued.clone()
        },
    ] {
        assert_eq!(
            catalog.resolve(INITIAL, &tampered),
            Err(CatalogError::StaleReference)
        );
    }
    let next = issue(&mut catalog, INITIAL, ListingCategory::Authored, OTHER_HEAD);
    assert_ne!(next.id, issued.id);
    assert_eq!(
        catalog.resolve(INITIAL, &issued),
        Err(CatalogError::StaleReference)
    );
    assert_eq!(catalog.resolve(INITIAL, &next), Ok(&next));
    let mut empty = start(&mut catalog, INITIAL, ListingCategory::Authored);
    empty.accept_page(page(&[], &[])).unwrap();
    assert!(catalog.publish(empty).unwrap().rows.is_empty());
    assert_eq!(
        catalog.resolve(INITIAL, &next),
        Err(CatalogError::StaleReference)
    );
    assert_eq!(catalog.resolve(INITIAL, &reviewed), Ok(&reviewed));
    let restored = issue(&mut catalog, INITIAL, ListingCategory::Authored, OTHER_HEAD);
    assert_ne!(restored.id, next.id);
    assert_eq!(
        catalog.resolve(INITIAL, &next),
        Err(CatalogError::StaleReference)
    );
}

#[test]
fn a_rejected_snapshot_preserves_the_previous_revision_and_identifier_sequence() {
    let mut catalog = catalog();
    let previous = issue(&mut catalog, INITIAL, ListingCategory::Authored, HEAD);
    let mut replacement = start(&mut catalog, INITIAL, ListingCategory::Authored);
    replacement
        .accept_page(page(&[row("fixture/project", 1, OTHER_HEAD)], &[]))
        .unwrap();
    assert_eq!(
        catalog.publish_checked(replacement, |_| Err(CatalogError::Capacity)),
        Err(CatalogError::Capacity)
    );
    assert_eq!(catalog.resolve(INITIAL, &previous), Ok(&previous));
    let next = issue(&mut catalog, INITIAL, ListingCategory::Authored, OTHER_HEAD);
    assert_eq!(next.id, previous.id + 1);
    assert_eq!(
        catalog.resolve(INITIAL, &previous),
        Err(CatalogError::StaleReference)
    );
}

#[test]
fn account_configuration_and_replacement_helper_fence_references_and_publication() {
    let mut catalog = catalog();
    let old = issue(&mut catalog, INITIAL, ListingCategory::Authored, HEAD);
    let mut held = start(&mut catalog, INITIAL, ListingCategory::Authored);
    held.accept_page(page(&[row("fixture/project", 1, OTHER_HEAD)], &[]))
        .unwrap();
    catalog.install(INITIAL).unwrap();
    assert_eq!(catalog.resolve(INITIAL, &old), Ok(&old));
    catalog.retire_account(SessionIdentity(99));
    assert_eq!(catalog.resolve(INITIAL, &old), Ok(&old));

    let mut replacement = DashboardCatalog::new(2);
    replacement.install(INITIAL).unwrap();
    let new_runtime = issue(&mut replacement, INITIAL, ListingCategory::Authored, HEAD);
    assert_eq!(new_runtime.id, old.id);
    assert_eq!(
        replacement.resolve(INITIAL, &old),
        Err(CatalogError::ExpiredReference)
    );
    assert_eq!(
        replacement.publish(held),
        Err(CatalogError::StaleGeneration)
    );
    let mut held = start(&mut catalog, INITIAL, ListingCategory::Authored);
    held.accept_page(page(&[], &[])).unwrap();
    catalog.retire_account(INITIAL.account);
    assert!(catalog.last_good(DashboardCategory::Authored).is_none());
    assert_eq!(
        catalog.resolve(INITIAL, &old),
        Err(CatalogError::ExpiredReference)
    );
    assert_eq!(catalog.publish(held), Err(CatalogError::StaleGeneration));
    assert_eq!(catalog.install(INITIAL), Err(CatalogError::StaleGeneration));

    let account = DashboardGeneration {
        account: SessionIdentity(8),
        epoch: 2,
        ..INITIAL
    };
    catalog.install(account).unwrap();
    let current = issue(&mut catalog, account, ListingCategory::Authored, HEAD);
    catalog.retire_account(INITIAL.account);
    assert_eq!(catalog.resolve(account, &current), Ok(&current));
    catalog.retire_configuration(account);
    assert_eq!(
        catalog.resolve(account, &current),
        Err(CatalogError::ExpiredReference)
    );
    let configured = DashboardGeneration {
        configuration: 9,
        epoch: 3,
        ..account
    };
    catalog.install(configured).unwrap();
    let new_scope = issue(&mut catalog, configured, ListingCategory::Authored, HEAD);
    assert_ne!(new_scope.id, current.id);
    assert_eq!(
        catalog.resolve(configured, &current),
        Err(CatalogError::ExpiredReference)
    );
    assert_eq!(catalog.resolve(configured, &new_scope), Ok(&new_scope));
}

#[test]
fn bad_or_incomplete_pages_and_superseded_work_preserve_last_good() {
    let mut catalog = catalog();
    let old = issue(&mut catalog, INITIAL, ListingCategory::Authored, HEAD);
    let mut incomplete = start(&mut catalog, INITIAL, ListingCategory::Authored);
    incomplete
        .accept_page(SearchPage {
            has_next_page: true,
            end_cursor: Some("next"),
            ..page(&[], &[])
        })
        .unwrap();
    assert_eq!(
        catalog.publish(incomplete),
        Err(CatalogError::IncompleteListing)
    );

    let mut invalid = start(&mut catalog, INITIAL, ListingCategory::Authored);
    invalid
        .accept_page(SearchPage {
            has_next_page: true,
            end_cursor: Some("same"),
            ..page(&[], &[])
        })
        .unwrap();
    assert_eq!(
        invalid.accept_page(SearchPage {
            has_next_page: true,
            end_cursor: Some("same"),
            ..page(&[], &[])
        }),
        Err(PageError::Paging(ListingError::InvalidCursor))
    );
    assert!(invalid.request().is_none());
    assert_eq!(
        catalog.publish(invalid),
        Err(CatalogError::IncompleteListing)
    );

    let mut superseded = start(&mut catalog, INITIAL, ListingCategory::Authored);
    superseded.accept_page(page(&[], &[])).unwrap();
    let cancelled = start(&mut catalog, INITIAL, ListingCategory::Authored);
    drop(cancelled);
    assert_eq!(catalog.publish(superseded), Err(CatalogError::Superseded));
    assert_eq!(catalog.resolve(INITIAL, &old), Ok(&old));
}

#[test]
fn distinguishes_empty_scope_malformed_access_and_denied_only_results() {
    let mut catalog = catalog();
    let empty = start(&mut catalog, INITIAL, ListingCategory::Observed(&[]));
    assert!(empty.request().is_none());
    assert_eq!(catalog.publish(empty), Ok(&DashboardSnapshot::default()));

    let denied = [SearchAccess {
        index: 0,
        kind: AccessKind::DeniedRow,
        message: "Denied",
    }];
    let mut refresh = start(&mut catalog, INITIAL, ListingCategory::Authored);
    assert_eq!(
        refresh.accept_page(page(&[SearchNode::Null], &[])),
        Err(PageError::NullRow)
    );
    let mut refresh = start(&mut catalog, INITIAL, ListingCategory::Authored);
    assert_eq!(
        refresh.accept_page(page(&[row("fixture/project", 1, HEAD)], &denied)),
        Err(PageError::DeniedRow)
    );
    let mut refresh = start(&mut catalog, INITIAL, ListingCategory::Authored);
    assert_eq!(
        refresh.accept_page(page(&[], &denied)),
        Err(PageError::DeniedRow)
    );
    let mut refresh = start(&mut catalog, INITIAL, ListingCategory::Authored);
    refresh
        .accept_page(page(&[SearchNode::Null], &denied))
        .unwrap();
    let denied_only = catalog.publish(refresh).unwrap();
    assert!(denied_only.rows.is_empty());
    assert_eq!(denied_only.warnings[0].kind, AccessKind::DeniedRow);
}
