use gh_rust_github_core::dashboard::{ListingCategory, ListingPager};
use gh_rust_github_core::reads::Origin;
use std::io::{self, BufRead};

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
    let mut replies = io::stdin().lock().lines();
    if let Some(mut pager) = ListingPager::new(origin, "/graphql", category, page_size).unwrap() {
        while let Some(request) = pager.request() {
            let body = String::from_utf8(request.body.unwrap()).unwrap();
            println!("{} {} {body}", request.kind.method(), request.target);
            let reply = replies.next().expect("missing fixture reply").unwrap();
            let mut fields = reply.splitn(3, '\t');
            let issue_count = fields.next().unwrap().parse().unwrap();
            let has_next_page = fields.next().unwrap().parse().unwrap();
            pager
                .advance(issue_count, has_next_page, fields.next())
                .unwrap();
        }
    }
    assert!(replies.next().is_none(), "unused fixture reply");
}
