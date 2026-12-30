use gh_rust_github_core::dashboard::{
    AccessKind, CatalogError, Check, DashboardCatalog, DashboardCategory, DashboardGeneration,
    DashboardRefresh, GraphQlListingError, ListingCategory, ListingError, PageError,
};
use gh_rust_github_core::json::ErrorKind;
use gh_rust_github_core::reads::{Origin, SessionIdentity};

const LIMIT: usize = 256 * 1024;
const GENERATION: DashboardGeneration = DashboardGeneration {
    account: SessionIdentity(7),
    configuration: 8,
    epoch: 1,
};
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn catalog() -> DashboardCatalog {
    let mut catalog = DashboardCatalog::new(1);
    catalog.install(GENERATION).unwrap();
    catalog
}

fn start(catalog: &mut DashboardCatalog, category: ListingCategory<'_>) -> DashboardRefresh {
    catalog
        .begin(
            GENERATION,
            category,
            Origin::new("https", "fixture.invalid", None),
            "/graphql",
            50,
        )
        .unwrap()
}

fn body(nodes: &str, errors: &str) -> String {
    format!(
        r#"{{"data":{{"search":{{"nodes":[{nodes}],"issueCount":2,"pageInfo":{{"hasNextPage":false}}}}}},"errors":[{errors}]}}"#
    )
}

fn row(fields: &str) -> String {
    format!(
        r#"{{"__typename":"PullRequest","repository":{{"nameWithOwner":"fixture/project"}},"number":1,"title":"Fixture","isDraft":false,"headRefOid":"{HEAD}",{fields}}}"#
    )
}

fn commit(rollup: &str) -> String {
    format!(r#"{{"oid":"{HEAD}"{rollup}}}"#)
}

#[test]
fn rejected_errors_precede_data_decoding_and_only_report_rejected_messages() {
    let mut catalog = catalog();
    let mut refresh = start(&mut catalog, ListingCategory::Authored);
    let data = br#"{
        "data": {"search": null},
        "errors": [
            {"message": " allowed ", "path": ["search", "nodes", 0, "commits"]},
            {"message": "  "},
            {"message": " bad row ", "type": "UNAUTHORIZED", "path": ["search", "nodes", 0]},
            {"message": "bad tail", "path": ["search", "nodes", 0, "headRefOid", false]}
        ]
    }"#;
    assert_eq!(
        catalog.accept_graphql_page(&mut refresh, data, LIMIT),
        Err(GraphQlListingError::Rejected(vec![
            "bad row".into(),
            "bad tail".into()
        ]))
    );
    assert!(refresh.request().is_none());
    assert_eq!(
        catalog.publish(refresh),
        Err(CatalogError::IncompleteListing)
    );

    let mut refresh = start(&mut catalog, ListingCategory::Authored);
    let data = br#"{"data":null,"errors":[{"message":"allowed path, absent data","path":["search","nodes",0,"headRefOid"]}]}"#;
    assert_eq!(
        catalog.accept_graphql_page(&mut refresh, data, LIMIT),
        Err(GraphQlListingError::Rejected(vec![
            "allowed path, absent data".into()
        ]))
    );
}

#[test]
fn only_the_swift_row_and_field_access_paths_are_accepted() {
    let mut catalog = catalog();
    let mut refresh = start(&mut catalog, ListingCategory::Authored);
    let node = row(r#""url":"https://fixture.invalid/pull/1","updatedAt":"2026-10-10T00:00:00Z""#);
    let nodes = format!("null,{node}");
    let data = body(
        &nodes,
        r#"{"type":"FORBIDDEN","message":"row","path":["search","nodes",0]},
           {"message":"head","path":["search","nodes",1,"headRefOid","descendant"]},
           {"message":"out of bounds","path":["search","nodes",-1,"commits",0]}"#,
    );
    catalog
        .accept_graphql_page(&mut refresh, data.as_bytes(), LIMIT)
        .unwrap();
    let snapshot = catalog.publish(refresh).unwrap();
    assert_eq!(snapshot.rows.len(), 1);
    assert!(snapshot.rows[0].reference.is_none());
    assert_eq!(
        snapshot
            .warnings
            .iter()
            .map(|warning| warning.kind)
            .collect::<Vec<_>>(),
        [AccessKind::DeniedRow, AccessKind::Head, AccessKind::Checks]
    );
    assert!(snapshot.warnings[0].address.is_none());
    assert_eq!(snapshot.warnings[1].address.as_ref().unwrap().number, 1);
    assert!(snapshot.warnings[2].address.is_none());

    for path in [
        r#"["search","nodes","0"]"#,
        r#"["search","nodes",0,"title"]"#,
        r#"["other","nodes",0,"commits"]"#,
        r#"["search","edges",0,"headRefOid"]"#,
    ] {
        let mut refresh = start(&mut catalog, ListingCategory::Authored);
        let error = format!(r#"{{"type":"FORBIDDEN","message":"rejected","path":{path}}}"#);
        assert_eq!(
            catalog.accept_graphql_page(&mut refresh, body("null", &error).as_bytes(), LIMIT),
            Err(GraphQlListingError::Rejected(vec!["rejected".into()]))
        );
    }
}

#[test]
fn repository_denials_preserve_accessible_rows_on_every_page() {
    let mut catalog = catalog();
    let mut refresh = start(&mut catalog, ListingCategory::Authored);
    let fields = r#""url":"https://fixture.invalid/pull/1","updatedAt":"2026-10-10T00:00:00Z""#;
    let first = row(fields);
    let denied = row(fields).replace(r#"{"nameWithOwner":"fixture/project"}"#, "null");
    let error = r#"{"type":"FORBIDDEN","message":"Repository access requires an approved IP address.","path":["search","nodes",1,"repository"]}"#;
    let page = body(&format!("{first},{denied}"), error).replace(
        r#""hasNextPage":false"#,
        r#""hasNextPage":true,"endCursor":"next""#,
    );
    catalog
        .accept_graphql_page(&mut refresh, page.as_bytes(), LIMIT)
        .unwrap();
    assert!(
        refresh.request().is_some(),
        "The denied row must not stop paging"
    );

    let later = first.replace("fixture/project", "elsewhere/library");
    let page = body(&later, "");
    catalog
        .accept_graphql_page(&mut refresh, page.as_bytes(), LIMIT)
        .unwrap();
    let snapshot = catalog.publish(refresh).unwrap();
    assert_eq!(
        snapshot
            .rows
            .iter()
            .map(|row| row.address.owner.as_str())
            .collect::<Vec<_>>(),
        ["elsewhere", "fixture"]
    );
    assert!(snapshot.rows.iter().all(|row| row.reference.is_some()));
    assert_eq!(snapshot.warnings.len(), 1);
    assert_eq!(snapshot.warnings[0].kind, AccessKind::DeniedRow);
    assert_eq!(snapshot.warnings[0].address, None);
    assert_eq!(
        snapshot.warnings[0].message,
        "Repository access requires an approved IP address."
    );
}

#[test]
fn nullable_fields_and_last_commit_use_the_swift_projection_shapes() {
    let mut catalog = catalog();
    let valid = commit(r#","statusCheckRollup":{"state":"SUCCESS"}"#);
    for (last, checks) in [
        ("null".into(), Check::Unavailable),
        (
            format!(r#"{{"commit":{}}}"#, commit("")),
            Check::Unavailable,
        ),
        (
            format!(r#"{{"commit":{}}}"#, commit(r#","statusCheckRollup":null"#)),
            Check::None,
        ),
        (
            format!(
                r#"{{"commit":{}}}"#,
                commit(r#","statusCheckRollup":{"state":null}"#)
            ),
            Check::Unavailable,
        ),
        (format!(r#"{{"commit":{valid}}}"#), Check::Passing),
    ] {
        let mut refresh = start(&mut catalog, ListingCategory::Authored);
        let fields = format!(
            r#""url":"https://fixture.invalid/pull/1","author":{{"login":null}},"createdAt":null,"updatedAt":"2026-10-10T10:22:13.123+03:00","commits":{{"nodes":[{{"commit":{valid}}},{last}]}}"#
        );
        catalog
            .accept_graphql_page(&mut refresh, body(&row(&fields), "").as_bytes(), LIMIT)
            .unwrap();
        let snapshot = catalog.publish(refresh).unwrap();
        assert_eq!(snapshot.rows[0].author, None);
        assert_eq!(snapshot.rows[0].created_at, None);
        assert_eq!(snapshot.rows[0].updated_at, "2026-10-10T10:22:13.123+03:00");
        assert_eq!(snapshot.rows[0].checks, checks);
        assert_eq!(snapshot.rows[0].reference.as_ref().unwrap().head, HEAD);
    }
}

#[test]
fn invalid_known_fields_do_not_publish_over_last_good() {
    let mut catalog = catalog();
    let mut good = start(&mut catalog, ListingCategory::Authored);
    let node = row(r#""url":"https://fixture.invalid/pull/1","updatedAt":"2026-10-10T00:00:00Z""#);
    catalog
        .accept_graphql_page(&mut good, body(&node, "").as_bytes(), LIMIT)
        .unwrap();
    let before = catalog.publish(good).unwrap().clone();

    for (fields, field) in [
        (r#""url":42,"updatedAt":"2026-10-10T00:00:00Z""#, "url"),
        (
            r#""url":"https://[broken/pull/1","updatedAt":"2026-10-10T00:00:00Z""#,
            "url",
        ),
        (
            r#""url":"relative/pull/1","updatedAt":"Saturday""#,
            "updatedAt",
        ),
        (
            r#""url":"relative/pull/1","updatedAt":"2026-10-10T00:00:00Z","createdAt":false"#,
            "createdAt",
        ),
        (
            r#""url":"relative/pull/1","updatedAt":"2026-10-10T00:00:00Z","author":[] "#,
            "author",
        ),
        (
            r#""url":"relative/pull/1","updatedAt":"2026-10-10T00:00:00Z","commits":{"nodes":[true,null]}"#,
            "commit node",
        ),
    ] {
        let mut refresh = start(&mut catalog, ListingCategory::Authored);
        assert_eq!(
            catalog.accept_graphql_page(&mut refresh, body(&row(fields), "").as_bytes(), LIMIT),
            Err(GraphQlListingError::InvalidResponse(field))
        );
        assert!(refresh.request().is_none());
        assert_eq!(
            catalog.publish(refresh),
            Err(CatalogError::IncompleteListing)
        );
        assert_eq!(
            catalog.last_good(DashboardCategory::Authored),
            Some(&before)
        );
    }
}

#[test]
fn display_values_match_the_offline_swift_acceptance_vectors() {
    let mut catalog = catalog();
    for (date, url) in [
        (
            "2024-02-29T12:34:56.123456+03:30",
            "https://fixture.invalid/catalog/a b",
        ),
        ("2026-02-31T00:00:00Z", "relative/pull/1"),
        ("2026-10-10T24:07:08Z", "https://[x]:0"),
        ("2026-1-2T3:4:5z", "https://例.example/path"),
        ("2026-10-10T00:00:00+0530", ":abc"),
        (
            "2026-10-10T00:00:00GMT",
            "https://fixture.invalid:99999/pull/1",
        ),
    ] {
        let mut refresh = start(&mut catalog, ListingCategory::Authored);
        let fields = format!(r#""url":"{url}","updatedAt":"{date}""#);
        let bytes = body(&row(&fields), "");
        catalog
            .accept_graphql_page(&mut refresh, bytes.as_bytes(), LIMIT)
            .unwrap();
        let snapshot = catalog.publish(refresh).unwrap();
        assert_eq!(snapshot.rows[0].updated_at, date);
        assert_eq!(snapshot.rows[0].url, url);
    }

    for date in [
        "2026-10-10T00:00:60Z",
        "2026-10-10 00:00:00Z",
        "2026-10-10T00:00:00",
        "2026-10-10T00:00:00.Z",
    ] {
        let mut refresh = start(&mut catalog, ListingCategory::Authored);
        let fields = format!(r#""url":"https://fixture.invalid/pull/1","updatedAt":"{date}""#);
        assert_eq!(
            catalog.accept_graphql_page(&mut refresh, body(&row(&fields), "").as_bytes(), LIMIT),
            Err(GraphQlListingError::InvalidResponse("updatedAt"))
        );
    }
    for url in [
        "",
        "https://ex%/a",
        "https://foo|bar/a",
        "https://example.com:abc/a",
        "a b:c",
    ] {
        let mut refresh = start(&mut catalog, ListingCategory::Authored);
        let fields = format!(r#""url":"{url}","updatedAt":"2026-10-10T00:00:00Z""#);
        assert_eq!(
            catalog.accept_graphql_page(&mut refresh, body(&row(&fields), "").as_bytes(), LIMIT),
            Err(GraphQlListingError::InvalidResponse("url"))
        );
    }
}

#[test]
fn exact_integral_decimal_values_match_swift_integer_fields_and_access_paths() {
    let mut catalog = catalog();
    let mut refresh = start(&mut catalog, ListingCategory::Authored);
    let fields = r#""url":"https://fixture.invalid/pull/1","updatedAt":"2026-10-10T00:00:00Z""#;
    let node = row(fields).replace(r#""number":1"#, r#""number":9007199254740993.0"#);
    let access = r#"{"message":"checks","path":["search","nodes",0e0,"commits","nodes",0.0]}"#;
    catalog
        .accept_graphql_page(&mut refresh, body(&node, access).as_bytes(), LIMIT)
        .unwrap();
    let row = &catalog.publish(refresh).unwrap().rows[0];
    assert_eq!(row.address.number, 9_007_199_254_740_993);
    assert_eq!(row.checks, Check::Unavailable);

    for number in ["1.01", "9223372036854775807.0"] {
        let mut refresh = start(&mut catalog, ListingCategory::Authored);
        let node = self::row(fields).replace(r#""number":1"#, &format!(r#""number":{number}"#));
        assert_eq!(
            catalog.accept_graphql_page(&mut refresh, body(&node, "").as_bytes(), LIMIT),
            Err(GraphQlListingError::InvalidResponse("number"))
        );
    }
}

#[test]
fn body_and_catalog_admission_are_checked_before_page_projection() {
    let mut catalog = catalog();
    let mut refresh = start(&mut catalog, ListingCategory::Authored);
    let bytes = body("", "");
    let error = catalog.accept_graphql_page(&mut refresh, bytes.as_bytes(), bytes.len() - 1);
    assert!(
        matches!(error, Err(GraphQlListingError::Json(error)) if error.kind == ErrorKind::Size)
    );
    assert!(refresh.request().is_none());
    assert_eq!(
        catalog.publish(refresh),
        Err(CatalogError::IncompleteListing)
    );

    let mut wrong_scope = start(&mut catalog, ListingCategory::Authored);
    let mut replacement = start(&mut catalog, ListingCategory::Authored);
    assert_eq!(
        catalog.accept_graphql_page(&mut wrong_scope, b"invalid JSON", LIMIT),
        Err(GraphQlListingError::Catalog(CatalogError::Superseded))
    );
    assert!(wrong_scope.request().is_none());
    catalog.retire_account(GENERATION.account);
    assert_eq!(
        catalog.accept_graphql_page(&mut replacement, b"invalid JSON", LIMIT),
        Err(GraphQlListingError::Catalog(CatalogError::StaleGeneration))
    );
    assert!(replacement.request().is_none());

    let mut catalog = DashboardCatalog::new(2);
    catalog.install(GENERATION).unwrap();
    let mut empty = start(&mut catalog, ListingCategory::Observed(&[]));
    assert_eq!(
        catalog.accept_graphql_page(&mut empty, b"unsolicited body", LIMIT),
        Err(GraphQlListingError::Page(PageError::Paging(
            ListingError::Finished
        )))
    );
    assert!(catalog.publish(empty).unwrap().rows.is_empty());
}

#[test]
fn rows_carry_labels_comments_and_checks_counted_like_github() {
    let mut catalog = catalog();
    let mut refresh = start(&mut catalog, ListingCategory::Authored);
    let rollup = r#","statusCheckRollup":{"state":"FAILURE","contexts":{
        "checkRunCount":5,"checkRunCountsByState":[{"state":"SUCCESS","count":1},
            {"state":"SKIPPED","count":1},{"state":"NEUTRAL","count":1},{"state":"FAILURE","count":2}],
        "statusContextCount":2,"statusContextCountsByState":[{"state":"SUCCESS","count":1},{"state":"PENDING","count":1}]
    }}"#;
    let node = row(&format!(
        r#""url":"https://github.com/fixture/project/pull/1","updatedAt":"2026-10-10T00:00:00Z",
        "totalCommentsCount":4,"labels":{{"nodes":[{{"name":"bug","color":"d73a4a"}}]}},
        "commits":{{"nodes":[{{"commit":{}}}]}}"#,
        commit(rollup)
    ));
    catalog
        .accept_graphql_page(&mut refresh, body(&node, "").as_bytes(), LIMIT)
        .unwrap();
    catalog.publish(refresh).unwrap();
    let row = &catalog.last_good(DashboardCategory::Authored).unwrap().rows[0];
    let tally = row.tally.unwrap();
    assert_eq!((tally.passed, tally.total, row.comments), (4, 7, 4));
    assert_eq!(
        (row.labels[0].name.as_str(), row.labels[0].color),
        ("bug", 0xd73a4a)
    );
}
