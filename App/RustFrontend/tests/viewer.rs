use gh_rust_frontend::viewer::{Anchor, Lines, Link, Paging, Section};

#[test]
fn permalink_forms_keep_the_original() {
    let digest = "a".repeat(64);
    let original = format!(
        "https://github.com/Orbit/Tools/pull/42/files?from=feed%2Fhome#diff-{digest}L15-L18"
    );
    let file = Link::parse(&original).unwrap();
    assert_eq!(file.address.repository.full_name(), "orbit/tools");
    assert_eq!(file.section, Section::Files);
    assert_eq!(
        file.anchor,
        Some(Anchor::File {
            digest: digest.clone(),
            lines: Some(Lines {
                left: true,
                first: 15,
                last: 18
            })
        })
    );
    assert_eq!(file.github_url(Section::Files), original);
    assert_eq!(file.github_file_url(&digest), original);
    let another = "b".repeat(64);
    assert_eq!(
        file.github_file_url(&another),
        format!("https://github.com/orbit/tools/pull/42/files#diff-{another}")
    );
    assert_eq!(
        file.github_url(Section::Conversation),
        "https://github.com/orbit/tools/pull/42"
    );

    for fragment in ["issuecomment-99", "discussion_r55", "pullrequestreview-22"] {
        let original = format!("https://github.com/orbit/tools/pull/42?from=feed#{fragment}");
        let link = Link::parse(&original).unwrap();
        assert_eq!(link.anchor, Some(Anchor::Comment(fragment.into())));
        assert_eq!(link.original, original);
        assert_eq!(
            link.github_url(Section::Files),
            "https://github.com/orbit/tools/pull/42/files"
        );
    }
    assert_eq!(
        Link::parse("https://github.com/orbit/tools/pull/42/checks")
            .unwrap()
            .section,
        Section::Checks
    );
}

#[test]
fn unsupported_paths_and_fragments_are_browser_links() {
    for original in [
        "https://github.com/orbit/tools/pull/42/commits?from=feed#abc",
        "https://github.com/orbit/tools/pull/42/conflicts?source=pr#merge",
        "https://github.com/orbit/tools/pull/42/files#unknown",
        "https://github.com/orbit/tools/pull/42/checks#step:1:2",
        "https://github.com/orbit/tools/pull/42#unknown",
        "https://github.com/orbit/tools/pull/42%2Ffiles",
        "https://github.com:443/orbit/tools/pull/42",
        "https://someone@github.com/orbit/tools/pull/42",
        "https://github.com.example/orbit/tools/pull/42",
        "https://github.com/orbit/tools/pull/0",
    ] {
        assert_eq!(Link::parse(original), None, "{original}");
    }
}

#[test]
fn cursor_validation_preserves_the_last_good_page() {
    let mut page = Paging::default();
    assert!(page.accept(true, true, Some("A".into()), 2));
    assert!(!page.accept(false, true, Some("A".into()), 2));
    assert!(!page.accept(true, true, None, 2));
    assert_eq!(page.next.as_deref(), Some("A"));
    assert!(page.accept(false, true, Some("B".into()), 2));
    assert!(!page.accept(false, true, Some("C".into()), 2));
    assert!(page.accept(false, false, None, 2));
    assert!(!page.accept(false, false, None, 2));
}
