use gh_rust_github_core::dashboard::{
    AccessKind, CatalogError, Check, DashboardAddress, DashboardCatalog, DashboardGeneration,
    DashboardSnapshot, GraphQlListingError, ListingCategory, ListingError, Mergeable, PageError,
    Review,
};
use gh_rust_github_core::json::{Value, parse};
use gh_rust_github_core::reads::{Origin, SessionIdentity};
use std::io::{self, BufRead};

const BODY_LIMIT: usize = 256 * 1024;
const GENERATION: DashboardGeneration = DashboardGeneration {
    account: SessionIdentity(1),
    configuration: 1,
    epoch: 1,
};

fn main() {
    let mut args = std::env::args().skip(1);
    let category = args.next().expect("listing category");
    let page_size = args
        .next()
        .expect("page size")
        .parse()
        .expect("integer page size");
    let repositories: Vec<_> = args.collect();
    let addresses: Vec<_> = repositories.iter().map(String::as_str).collect();
    let category = match category.as_str() {
        "authored" => ListingCategory::Authored,
        "reviewRequested" => ListingCategory::ReviewRequested,
        "observed" => ListingCategory::Observed(&addresses),
        _ => panic!("unknown listing category"),
    };
    let origin = Origin::new("https", "fixture.invalid", None);
    let mut catalog = DashboardCatalog::new(1);
    catalog.install(GENERATION).unwrap();
    let mut refresh = catalog
        .begin(GENERATION, category, origin, "/graphql", page_size)
        .unwrap();
    let mut input = io::stdin().lock().lines();
    let fixture = input.next().expect("fixture expectation").unwrap();
    let fixture = parse(fixture.as_bytes(), BODY_LIMIT).unwrap();
    let expected = fixture.get("result").expect("expected result");
    let retire = fixture
        .get("retireAccount")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    while let Some(request) = refresh.request() {
        let body = String::from_utf8(request.body.unwrap()).unwrap();
        println!("{} {} {body}", request.kind.method(), request.target);
        let reply = input.next().expect("unexpected listing request").unwrap();
        if retire {
            catalog.retire_account(GENERATION.account);
        }
        if let Err(error) = catalog.accept_graphql_page(&mut refresh, reply.as_bytes(), BODY_LIMIT)
        {
            assert_error(error, expected, retire);
            assert!(refresh.request().is_none());
            assert!(input.next().is_none(), "unused fixture reply after error");
            assert!(catalog.publish(refresh).is_err());
            return;
        }
    }

    assert!(input.next().is_none(), "unused fixture reply");
    let snapshot = catalog.publish(refresh).unwrap();
    assert_snapshot(snapshot, expected);
    let references: Vec<_> = snapshot
        .rows
        .iter()
        .filter_map(|row| row.reference.clone())
        .collect();
    for reference in references {
        assert_eq!(catalog.resolve(GENERATION, &reference), Ok(&reference));
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .map(|field| field.as_str().expect("fixture string"))
}

fn address(value: &DashboardAddress) -> String {
    format!("{}/{}#{}", value.owner, value.repository, value.number).to_ascii_lowercase()
}

fn assert_snapshot(snapshot: &DashboardSnapshot, expected: &Value) {
    assert_eq!(text(expected, "kind"), Some("listing"));
    let rows = expected.get("rows").unwrap().as_array().unwrap();
    assert_eq!(snapshot.rows.len(), rows.len(), "row count");
    for (row, expected) in snapshot.rows.iter().zip(rows) {
        assert_eq!(
            Some(address(&row.address).as_str()),
            text(expected, "address")
        );
        assert_eq!(Some(row.title.as_str()), text(expected, "title"));
        assert_eq!(row.author.as_deref(), text(expected, "author"));
        assert_eq!(Some(row.url.as_str()), text(expected, "url"));
        assert_eq!(
            Some(row.is_draft),
            expected.get("isDraft").and_then(Value::as_bool)
        );
        assert_eq!(row.created_at.as_deref(), text(expected, "createdAt"));
        assert_eq!(Some(row.updated_at.as_str()), text(expected, "updatedAt"));
        assert_eq!(
            row.reference
                .as_ref()
                .map(|reference| reference.head.as_str()),
            text(expected, "head"),
        );
        let review = match row.review {
            Review::Required => "reviewRequired",
            Review::ChangesRequested => "changesRequested",
            Review::Approved => "approved",
            Review::None => "none",
        };
        let mergeable = match row.mergeable {
            Mergeable::Unknown => "UNKNOWN",
            Mergeable::Mergeable => "MERGEABLE",
            Mergeable::Conflicting => "CONFLICTING",
        };
        let checks = match row.checks {
            Check::None => "none",
            Check::Unavailable => "unavailable",
            Check::Pending => "pending",
            Check::Passing => "passing",
            Check::Failing => "failing",
        };
        assert_eq!(Some(review), text(expected, "review"));
        assert_eq!(Some(mergeable), text(expected, "mergeable"));
        assert_eq!(Some(checks), text(expected, "verdict"));
    }
    let warnings = expected.get("warnings").unwrap().as_array().unwrap();
    assert_eq!(snapshot.warnings.len(), warnings.len(), "warning count");
    for (warning, expected) in snapshot.warnings.iter().zip(warnings) {
        assert_eq!(
            Some(warning.page as i64),
            expected.get("page").and_then(Value::as_i64)
        );
        assert_eq!(
            Some(warning.index),
            expected.get("index").and_then(Value::as_i64)
        );
        assert_eq!(Some(warning.message.as_str()), text(expected, "message"));
        assert_eq!(
            warning.address.as_ref().map(address).as_deref(),
            text(expected, "address")
        );
        let field = match warning.kind {
            AccessKind::DeniedRow => None,
            AccessKind::Head => Some("headOID"),
            AccessKind::Checks => Some("checkVerdict"),
        };
        assert_eq!(field, text(expected, "field"));
    }
}

fn assert_error(error: GraphQlListingError, expected: &Value, retiring: bool) {
    assert_eq!(text(expected, "kind"), Some("error"));
    let expected = expected.get("error").unwrap();
    let (code, message) = match error {
        GraphQlListingError::Catalog(CatalogError::StaleGeneration) if retiring => {
            ("cancelled", None)
        }
        GraphQlListingError::Rejected(messages) => {
            let expected_messages = expected.get("messages").unwrap().as_array().unwrap();
            assert_eq!(messages.len(), expected_messages.len());
            for (message, expected) in messages.iter().zip(expected_messages) {
                assert_eq!(Some(message.as_str()), expected.as_str());
            }
            ("graphQLFailure", None)
        }
        GraphQlListingError::SearchCap(count) => (
            "searchCap",
            Some(format!(
                "This category exceeds GitHub's 1,000-result search limit ({count} matches)."
            )),
        ),
        GraphQlListingError::Page(PageError::Paging(ListingError::InvalidCursor)) => (
            "invalidResponse",
            Some("Missing or repeated search pagination cursor".into()),
        ),
        GraphQlListingError::Page(PageError::NullRow) => (
            "invalidResponse",
            Some("GitHub returned an empty search row without an access error.".into()),
        ),
        GraphQlListingError::Page(PageError::DeniedRow) => (
            "invalidResponse",
            Some("GitHub reported access errors for unexpected search rows.".into()),
        ),
        other => panic!("unexpected listing result {other:?}"),
    };
    assert_eq!(Some(code), text(expected, "code"));
    assert_eq!(message.as_deref(), text(expected, "message"));
}
