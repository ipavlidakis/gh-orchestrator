use super::super::super::model::{Body, Source};
use super::super::{Pos, Selection};
use super::HEAD;

fn all(html: &str) -> (String, String) {
    let body = Body::new(&Source {
        html: html.to_owned(),
        ..Default::default()
    });
    let bodies = [body];
    let start = Pos::default();
    let text = bodies[0].texts.len() - 1;
    let byte = bodies[0].texts[text].text.len();
    let end = Pos {
        card: 0,
        text,
        byte,
    };
    let selection = Selection {
        anchor: start..start,
        head: end,
    };
    let plain = selection.copied(&bodies, |_, _| true).unwrap_or_default();
    (plain, selection.html(&bodies, |_, _| true))
}

#[test]
fn a_copy_keeps_links_lists_tables_and_code() {
    let (plain, html) = all(concat!(
        "<h2>Title</h2>",
        "<p>A <strong>bold</strong> <a href=\"https://e.test/?a=1&amp;b=2\">link</a> &lt;x&gt;</p>",
        "<ul><li>one<ol start=\"3\"><li><code>two</code></li></ol></li><li>three</li></ul>",
        "<table><tbody><tr><td>a</td><td>b</td></tr></tbody></table>",
        "<pre>let x = 1;\nlet y = 2;\n</pre>",
        "<blockquote><p>said</p></blockquote>",
    ));
    assert_eq!(
        html,
        concat!(
            "<meta charset=\"utf-8\"><div style=\"font-family: -apple-system, sans-serif\">",
            "<h2>Title</h2>",
            "<p>A <b>bold</b> <a href=\"https://e.test/?a=1&amp;b=2\">link</a> &lt;x&gt;</p>",
            "<ul><li>one<ol start=\"3\"><li><code>two</code></li></ol></li><li>three</li></ul>",
            "<table><tr><td>a</td><td>b</td></tr></table>",
            "<pre>let x = 1;\nlet y = 2;</pre>",
            "<blockquote><p>said</p></blockquote>",
            "</div>",
        )
    );
    assert!(plain.contains("let x = 1;\nlet y = 2;"), "{plain}");
}

#[test]
fn an_address_that_is_not_of_the_web_is_no_link() {
    let (_, html) = all("<p><a href=\"#part\">here</a></p>");
    assert_eq!(html, format!("{HEAD}<p>here</p></div>"));
}
