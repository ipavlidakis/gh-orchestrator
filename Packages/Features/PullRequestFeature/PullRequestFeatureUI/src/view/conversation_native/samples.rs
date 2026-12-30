//! Synthetic bodies in the shapes that GitHub writes.

use super::model::Source;

fn source(author: &str, html: &str) -> Source {
    Source {
        id: String::new(),
        author: author.into(),
        html: html.into(),
        markdown: "The **raw** Markdown of a body that cannot be drawn.".into(),
        ..Default::default()
    }
}

/// The paragraph that the hit tests and captures start with.
const INLINE: &str = "<p dir=\"auto\">Mixed <strong>bold</strong>, <em>italic</em>, <del>struck</del> and \
<code class=\"notranslate\">inline_code()</code> text with a <a href=\"https://github.com/octo-labs/workbench/pull/41\">\
link to the earlier pull request</a> that is long enough to wrap onto a second row in a narrow window, \
and a <a href=\"https://example.com/docs\">second link</a>.</p>";

/// Emoji clusters, a combining mark and right-to-left text. Then a table that
/// is wider than the card.
const UNICODE: &str = "<p dir=\"auto\">A 👨‍👩‍👧 family, a 🇬🇷 flag and e\u{301}t\u{e9}.</p>\
<p dir=\"auto\">שלום עולם</p><p dir=\"auto\">مرحبا بالعالم</p>\
<p dir=\"auto\">Mixed שלום in a line.</p>\
<table><tr><th>Runner</th><th>Command</th><th>Toolchain</th><th>Result</th><th>Notes</th></tr>\
<tr><td>ubuntu-latest</td><td><code>cargo test --locked --workspace --all-targets</code></td>\
<td>stable-x86_64-unknown-linux-gnu</td><td>passed</td><td>The window opened on X11 and on Wayland.</td></tr></table>";

pub fn samples() -> Vec<Source> {
    let blocks = "<h2 dir=\"auto\">What changed</h2>\
<ul dir=\"auto\"><li>Cache branch names with the head.</li><li>Keep the last snapshot<ul><li>A nested item</li></ul></li></ul>\
<ol dir=\"auto\"><li>First step</li><li>Second step</li></ol>\
<ul class=\"contains-task-list\"><li class=\"task-list-item\"><input type=\"checkbox\" disabled checked> Unit tests</li>\
<li class=\"task-list-item\"><input type=\"checkbox\" disabled> Manual check</li></ul>\
<div class=\"highlight highlight-source-rust\"><pre><span class=\"pl-c\">// Keep the old value while offline.</span>\n\
<span class=\"pl-k\">fn</span> <span class=\"pl-en\">name</span>(&amp;<span class=\"pl-c1\">self</span>) -&gt; &amp;str {\n    <span class=\"pl-s\">\"main\"</span>\n}\n</pre></div>\
<blockquote><p>A quoted remark about the cache key.</p></blockquote>\
<div class=\"markdown-alert markdown-alert-warning\"><p class=\"markdown-alert-title\">Warning</p><p>The key changes on rebase.</p></div>\
<table><thead><tr><th>Case</th><th align=\"right\">Before</th><th align=\"right\">After</th></tr></thead>\
<tbody><tr><td>Cold open</td><td align=\"right\">225 ms</td><td align=\"right\">65 ms</td></tr>\
<tr><td>Reconnect after sleep</td><td align=\"right\">482 ms</td><td align=\"right\">139 ms</td></tr></tbody></table>\
<details><summary>Logs from the failing run</summary><p>The hidden text of the log.</p></details>\
<p><img src=\"https://example.com/shot.png\" alt=\"Settings window\"></p><hr><p>The end.</p>";
    let suggestion = "<p>Suggested change</p><table><tbody>\
<tr><td class=\"blob-num\"></td><td class=\"blob-code-inner blob-code-deletion\">let key = name;</td></tr>\
<tr><td class=\"blob-num\"></td><td class=\"blob-code-inner blob-code-addition\">let key = (name, head);</td></tr></tbody></table>";
    let mut all = vec![
        source("fixture-maintainer", &format!("{INLINE}{blocks}")),
        source("fixture-reviewer", suggestion),
        source(
            "fixture-reviewer",
            "<p><math-renderer>$x^2$</math-renderer> is shown as its source.</p>",
        ),
        source("fixture-contributor", "<p><ruby>unsupported</ruby></p>"),
        source("fixture-contributor", UNICODE),
    ];
    for (index, source) in all.iter_mut().enumerate() {
        source.id = format!("sample-{index}");
    }
    all
}

/// A long conversation for frame times.
pub fn long(count: usize) -> Vec<Source> {
    let all = samples();
    (0..count)
        .map(|index| {
            let sample = &all[index % all.len()];
            Source {
                id: format!("long-{index}"),
                author: format!("{} {index}", sample.author),
                html: sample.html.clone(),
                markdown: sample.markdown.clone(),
                ..Default::default()
            }
        })
        .collect()
}

/// The longest comment that GitHub takes, in characters.
const LONGEST: usize = 65_536;

fn one(html: String) -> Vec<Source> {
    let mut source = source("fixture-maintainer", &html);
    source.id = "worst".into();
    vec![source]
}

/// One comment of thousands of short blocks.
pub fn blocks() -> Vec<Source> {
    let html = (0..LONGEST / 16)
        .map(|n| match n % 4 {
            0 => format!("<p>Short <strong>{n}</strong> line</p>"),
            1 => format!("<ul><li>Item number {n}</li></ul>"),
            _ => format!("<p>Short line {n}</p>"),
        })
        .collect();
    one(html)
}

/// One comment of one very long paragraph.
pub fn paragraph() -> Vec<Source> {
    let words =
        "A sentence with <code>code</code> and <a href=\"https://e.test\">a link</a> in it. ";
    one(format!("<p>{}</p>", words.repeat(LONGEST / 40)))
}
