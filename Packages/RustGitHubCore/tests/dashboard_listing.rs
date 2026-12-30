use gh_rust_github_core::dashboard::{ListingCategory, ListingError, ListingPager};
use gh_rust_github_core::reads::Origin;

fn authored(page_size: i64) -> ListingPager {
    let origin = Origin::new("https", "fixture.invalid", None);
    ListingPager::new(origin, "/graphql", ListingCategory::Authored, page_size)
        .unwrap()
        .unwrap()
}

fn body(pager: &ListingPager) -> String {
    String::from_utf8(pager.request().unwrap().body.unwrap()).unwrap()
}

#[test]
fn configured_endpoint_and_page_size_bounds_are_preserved() {
    assert!(body(&authored(i64::MIN)).contains("first: 1,"));
    assert!(body(&authored(i64::MAX)).contains("first: 100,"));
    let pager = ListingPager::new(
        Origin::new("https", "fixture.invalid", None),
        "/custom/graphql",
        ListingCategory::Observed(&["Owner/Repo", " Other / repo-name "]),
        50,
    )
    .unwrap()
    .unwrap();
    let request = pager.request().unwrap();
    assert_eq!(request.target, "/custom/graphql");
    assert_eq!(request.operation, "listDashboardPullRequests");
    assert_eq!(request.headers()["content-type"], "application/json");
    assert!(body(&pager).contains(r"repo:Owner\/Repo repo:Other\/repo-name"));
}

#[test]
fn invalid_observed_addresses_cannot_insert_search_qualifiers() {
    for address in [
        "owner/name author:@me",
        "owner/name/extra",
        "owner/..",
        "owner/",
        "/name",
    ] {
        let origin = Origin::new("https", "fixture.invalid", None);
        let result = ListingPager::new(
            origin,
            "/graphql",
            ListingCategory::Observed(&[address]),
            50,
        );
        assert!(matches!(result, Err(ListingError::InvalidRepository)));
    }
}

#[test]
fn cursor_is_opaque_and_terminal_page_does_not_schedule_a_request() {
    let mut pager = authored(50);
    let cursor = "x/\"\\\n\u{01}é";
    assert!(!body(&pager).contains("\"cursor\":"));
    assert_eq!(pager.advance(2, true, Some(cursor)), Ok(()));
    assert!(body(&pager).contains(r#""cursor":"x\/\"\\\n\u0001é""#));
    assert_eq!(pager.advance(2, false, Some("ignored")), Ok(()));
    assert!(pager.request().is_none());
    assert_eq!(
        pager.advance(2, true, Some("too-late")),
        Err(ListingError::Finished)
    );
}

#[test]
fn invalid_or_repeated_cursors_terminate_paging() {
    let oversized = "x".repeat(4_097);
    for cursor in [None, Some(""), Some(oversized.as_str())] {
        let mut pager = authored(50);
        assert_eq!(
            pager.advance(3, true, cursor),
            Err(ListingError::InvalidCursor)
        );
        assert!(pager.request().is_none());
    }
    let mut pager = authored(50);
    assert_eq!(pager.advance(3, true, Some("first")), Ok(()));
    assert_eq!(pager.advance(3, true, Some("second")), Ok(()));
    assert_eq!(
        pager.advance(3, true, Some("first")),
        Err(ListingError::InvalidCursor)
    );
    assert!(pager.request().is_none());
}

#[test]
fn search_cap_and_page_limit_terminate_paging() {
    let mut pager = authored(1);
    assert_eq!(
        pager.advance(1_001, false, None),
        Err(ListingError::SearchCap)
    );
    assert!(pager.request().is_none());

    let mut pager = authored(1);
    for page in 1..1_000 {
        assert_eq!(pager.advance(1_000, true, Some(&page.to_string())), Ok(()));
    }
    assert!(pager.request().is_some());
    assert_eq!(
        pager.advance(1_000, true, Some("1000")),
        Err(ListingError::PageLimit)
    );
    assert!(pager.request().is_none());
}
