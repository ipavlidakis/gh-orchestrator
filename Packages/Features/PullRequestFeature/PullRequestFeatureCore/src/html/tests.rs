use super::*;

/// A short form of the tree, so each test states one shape.
fn show(html: &str) -> String {
    let document = parse(html).unwrap();
    assert!(
        document.unsupported.is_empty(),
        "{:?}",
        document.unsupported
    );
    blocks_text(&document.blocks)
}

fn blocks_text(blocks: &[Block]) -> String {
    blocks.iter().map(block_text).collect()
}

fn block_text(block: &Block) -> String {
    match block {
        Block::Paragraph { align, content } => match align {
            Some(align) => format!("p.{align:?}({})", line(content)),
            None => format!("p({})", line(content)),
        },
        Block::Heading { level, content, .. } => format!("h{level}({})", line(content)),
        Block::Quote(content) => format!("quote({})", blocks_text(content)),
        Block::Alert {
            kind,
            title,
            content,
        } => format!("{kind:?}[{}]({})", line(title), blocks_text(content)),
        Block::List { start, items } => {
            let items: Vec<_> = items.iter().map(|item| blocks_text(item)).collect();
            format!("list{start:?}({})", items.join("|"))
        }
        Block::Code { language, content } => format!("code{language:?}({})", line(content)),
        Block::Snippet(lines) => lines
            .iter()
            .map(|l| format!("{:?}:{:?}({})", l.number, l.change, line(&l.content)))
            .collect(),
        Block::Table(rows) => rows
            .iter()
            .map(|row| {
                let cells: Vec<_> = row
                    .iter()
                    .map(|cell| {
                        let mark = if cell.header { "th" } else { "td" };
                        format!("{mark}{}({})", cell.columns, blocks_text(&cell.content))
                    })
                    .collect();
                format!("row[{}]", cells.join(""))
            })
            .collect(),
        Block::Details {
            open,
            summary,
            content,
        } => format!("details{open}[{}]({})", line(summary), blocks_text(content)),
        Block::Rule => "rule".into(),
    }
}

fn line(content: &[Inline]) -> String {
    content
        .iter()
        .map(|item| match item {
            Inline::Text(text) => text.clone(),
            Inline::Styled { style, content } => format!("<{style:?}:{}>", line(content)),
            Inline::Link { url, content } => format!("[{}]({url})", line(content)),
            Inline::Image { alt, url } => format!("img({alt},{url:?})"),
            Inline::Media { url } => format!("media({url:?})"),
            Inline::Checkbox { checked } => format!("check({checked})"),
            Inline::Anchor(id) => format!("#{id}"),
            Inline::Break => "⏎".into(),
        })
        .collect()
}

#[test]
fn headings_paragraphs_and_styles() {
    assert_eq!(
        show(
            "<h2 dir=\"auto\">Title</h2>\n<p dir=\"auto\">a <strong>b</strong> <em>c</em> \
             <del>d</del> <code class=\"notranslate\">e</code> <kbd>f</kbd> <tt>g</tt>\n\
             H<sub>2</sub> x<sup>2</sup><br>\nnext</p><hr><p align=\"center\">m</p>"
        ),
        "h2(Title)p(a <Strong:b> <Emphasis:c> <Strike:d> <Code:e> <Keyboard:f> <Code:g> \
         H<Subscript:2> x<Superscript:2>⏎next)rulep.Center(m)"
    );
}

#[test]
fn lists_tasks_and_quotes() {
    assert_eq!(
        show(
            "<ul class=\"contains-task-list\">\n<li class=\"task-list-item\">\
             <input type=\"checkbox\" disabled checked> done</li>\n<li>two\
             <ol start=\"3\"><li><p>n</p></li></ol></li>\n</ul><blockquote><p>q</p></blockquote>"
        ),
        "listNone(p(check(true) done)|p(two)listSome(3)(p(n)))quote(p(q))"
    );
}

#[test]
fn code_blocks_keep_whitespace_and_colour_spans() {
    assert_eq!(
        show(
            "<div class=\"highlight highlight-source-rust\"><pre>\n<span class=\"pl-k\">fn</span> \
             <span class=\"pl-en\">a</span>() {\n  <span class=\"pl-c\">// b</span> \
             <span class=\"pl-s\"><span class=\"pl-pds\">\"</span>c</span><span class=\"pl-kos\">}</span>\n</pre></div>\
             <pre lang=\"x\"><code>  d\n</code></pre>"
        ),
        "codeSome(\"rust\")(<Syntax(Keyword):fn> <Syntax(Constant):a>() {\n  \
         <Syntax(Comment):// b> <Syntax(String):<Syntax(String):\">c>}\n)codeSome(\"x\")(  d\n)"
    );
}

#[test]
fn tables() {
    assert_eq!(
        show(
            "<markdown-accessiblity-table><table role=\"table\">\n<thead>\n<tr>\n\
             <th align=\"right\">a</th></tr></thead><tbody><tr><td colspan=\"2\"><p>b</p></td></tr>\
             </tbody></table></markdown-accessiblity-table>"
        ),
        "row[th1(p.Right(a))]row[td2(p(b))]"
    );
}

#[test]
fn details_and_alerts() {
    assert_eq!(
        show(
            "<details open><summary><h3>S</h3></summary>\n<p>in</p></details>\
             <div class=\"markdown-alert markdown-alert-warning\"><p class=\"markdown-alert-title\">\
             <svg class=\"octicon\"><path d=\"M0\"></path></svg>Warning</p><p>w</p></div>"
        ),
        "detailstrue[S](p(in))Warning[Warning](p(w))"
    );
}

#[test]
fn snippets_from_suggestions_and_permalinks() {
    let row = |number: &str, class: &str, text: &str| {
        format!(
            "<tr><td class=\"blob-num\" data-line-number=\"{number}\"></td>\
             <td class=\"blob-code-inner {class}\">{text}</td></tr>"
        )
    };
    let html = format!(
        "<table><tbody>\n{}\n{}</tbody></table>",
        row("7", "", "  x"),
        row("·", "blob-code-addition", "y")
    );
    assert_eq!(show(&html), "Some(7):Context(  x)None:Added(y)");
}

#[test]
fn links_images_media_and_footnotes() {
    assert_eq!(
        show(
            "<p><a href=\"https://e.test/?a=1&amp;b=2\">w</a> <a href=\"/o/r\">r</a> \
             <a href=\"#user-content-fn-1\" id=\"user-content-fnref-1\">1</a> \
             <a href=\"mailto:a@e.test\"><img src=\"https://e.test/i.png\" alt=\"I\"></a>\
             <video src=\"https://e.test/v.mp4\"></video></p>"
        ),
        "p([w](https://e.test/?a=1&b=2) [r](https://github.com/o/r) #user-content-fnref-1\
         [1](#user-content-fn-1) [img(I,Some(\"https://e.test/i.png\"))](mailto:a@e.test)\
         media(Some(\"https://e.test/v.mp4\")))"
    );
}

#[test]
fn a_link_around_blocks_keeps_the_blocks() {
    assert_eq!(
        show("<a href=\"https://e.test\"><div><p>a</p></div></a>"),
        "p(a)"
    );
}

#[test]
fn unsafe_link_schemes_keep_only_the_text() {
    for url in [
        "javascript:alert(1)",
        "JaVaScRiPt:x",
        " \u{1}javascript:x",
        "java\tscript:x",
        "java&#10;script:x",
        "&#106;avascript:x",
        "data:text/html,x",
        "file:///etc/passwd",
        "vbscript:x",
        "x-app://y",
        "relative/path",
        "/\\evil.test",
        "https\u{0}:x",
    ] {
        let html = format!("<p><a href=\"{url}\">t</a><img src=\"{url}\" alt=\"i\"></p>");
        assert_eq!(show(&html), "p(timg(i,None))", "{url:?}");
    }
}

#[test]
fn entities() {
    assert_eq!(
        show(
            "<p>&amp;&lt;&gt;&quot;&#39;&#x41;&nbsp;&hellip; &bogus; & &amp &#xD800;&#0;&#999999999;</p>"
        ),
        "p(&<>\"'A\u{a0}… &bogus; & &amp \u{fffd}\u{fffd}\u{fffd})"
    );
}

#[test]
fn removed_elements_hide_their_content() {
    assert_eq!(
        show(
            "<p>a<script>if (x < '</p>') {}</script><style>p{}</style><!-- <p>no</p> -->\
             <svg><svg></svg><text>no</text></svg><form><button>no</button></form>b</p>"
        ),
        "p(ab)"
    );
}

#[test]
fn unsupported_markup_keeps_its_content_and_is_named() {
    let document = parse("<p><ruby>a</ruby></p><x-card><p>b</p></x-card>").unwrap();
    assert_eq!(blocks_text(&document.blocks), "p(a)p(b)");
    assert_eq!(
        document.unsupported.into_iter().collect::<Vec<_>>(),
        ["ruby"]
    );
}

#[test]
fn malformed_input() {
    for (html, expected) in [
        ("<p>a", "p(a)"),
        ("a</p></div>b", "p(ab)"),
        ("<p><b>a</p>c", "p(<Strong:a>)p(c)"),
        ("1 < 2 <> 3", "p(1 < 2 <> 3)"),
        ("<p>a</p><!-- cut", "p(a)"),
        ("<p>a<a href=\"https://e.te", "p(a)"),
        ("<p>a</p", "p(a)"),
        ("a<script>b", "p(a)"),
        ("<p =x \"y\" z='1>a</p>", ""),
        ("<li>a</li><td>b</td>", "p(a)p(b)"),
    ] {
        assert_eq!(show(html), expected, "{html:?}");
    }
}

#[test]
fn every_truncation_and_mutation_returns() {
    let html = "<details><summary>é</summary><table><tr><td class=\"blob-code-inner\">&amp;é</td></tr></table>\
                <a href=\"https://é\">é</a><!-- é --><script>é</script><pre>\né</pre></details>";
    for (at, _) in html.char_indices() {
        parse(&html[..at]).unwrap();
        for insert in ["<", ">", "\"", "&", "</", "é", "="] {
            parse(&format!("{}{insert}{}", &html[..at], &html[at..])).unwrap();
        }
    }
}

#[test]
fn deep_nesting_is_bounded_and_keeps_text() {
    for tag in ["div", "b", "ul", "blockquote", "details", "table"] {
        let html = format!(
            "{}deep{}<p>after</p>",
            format!("<{tag}>").repeat(100_000),
            format!("</{tag}>").repeat(100_000)
        );
        let document = parse(&html).unwrap();
        assert!(document.unsupported.contains("(too deep)"), "{tag}");
        let tree = format!("{:?}", document.blocks);
        assert!(tree.contains("deep") && tree.contains("after"), "{tag}");
    }
}

#[test]
fn hostile_sizes() {
    for part in ["<", "<a ", "&", "<!--", "</", "<script>", "a<br>"] {
        parse(&part.repeat(MAX_BYTES / part.len())).unwrap();
    }
    assert_eq!(parse(&"a".repeat(MAX_BYTES + 1)), Err(TooLarge));
}

#[test]
fn math_and_diagrams_keep_their_source() {
    let document = parse(
        "<p><math-renderer>$x$</math-renderer></p><section class=\"js-render-needs-enrichment\">\
         <pre lang=\"mermaid\">a</pre><span class=\"js-render-enrichment-loader\">\
         <span>Loading</span></span></section>",
    )
    .unwrap();
    assert!(document.needs_github);
    assert_eq!(
        blocks_text(&document.blocks),
        "p($x$)codeSome(\"mermaid\")(a)"
    );
    assert!(!parse("<p>a</p>").unwrap().needs_github);
}

#[test]
fn a_footnote_keeps_its_target() {
    assert_eq!(
        show("<ol><li id=\"user-content-fn-1\"><p>n</p></li></ol>"),
        "listSome(1)(p(#user-content-fn-1n))"
    );
}
