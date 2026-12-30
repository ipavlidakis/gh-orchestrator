use super::super::{Body, Source};

#[test]
fn only_a_picture_of_github_takes_a_place() {
    let body = body(
        r#"<p><a href="https://github.com/o/r"><img alt="badge" src="https://camo.githubusercontent.com/a"></a> <img alt="shot" width="40" src="https://private-user-images.githubusercontent.com/b"> <img alt="other" src="https://example.com/c.png"></p>"#,
    );
    let mut shown: Vec<_> = body
        .images
        .iter()
        .map(|(text, picture)| (&*picture.alt, &*body.texts[*text].links[0].1))
        .collect();
    shown.sort_unstable();
    assert_eq!(
        shown,
        [
            ("badge", "https://github.com/o/r"),
            (
                "shot",
                "https://private-user-images.githubusercontent.com/b"
            ),
        ]
    );
    let other = body
        .texts
        .iter()
        .find(|text| text.text.trim() == "other")
        .unwrap();
    assert_eq!(other.links[0].1, "https://example.com/c.png");
}

fn body(html: &str) -> Body {
    Body::new(&Source {
        id: "a".into(),
        author: "a".into(),
        html: html.into(),
        markdown: "raw".into(),
        ..Default::default()
    })
}
