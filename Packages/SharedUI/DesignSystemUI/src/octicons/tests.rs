use super::*;
use std::{collections::BTreeSet, fs, path::Path};

/// Dotted strings in the scanned sources that are not symbol names.
const NOT_SYMBOLS: &[&str] = &[
    "constant.builtin",
    "github.com",
    "punctuation.bracket",
    "punctuation.delimiter",
    "punctuation.special",
    "string.escape",
    "string.regex",
    "text.literal",
    "variable.parameter",
    "variable.special",
];

/// The words of a source that are used as symbol names.
///
/// ponytail: a text scan. It finds every dotted name, and a plain name only in
/// `icon(..)`, `glyph(..)`, a button call, `symbol: Some(..)`, a tuple with a
/// palette colour, or a `fn symbol`. A plain name that reaches a view another
/// way is missed, and draws the fallback.
fn used(source: &str) -> BTreeSet<String> {
    let source = source
        .split("#[cfg(test)]\nmod tests {")
        .next()
        .unwrap_or_default();
    let mut out = BTreeSet::new();
    let name = |word: &str| {
        !word.is_empty()
            && word.split('.').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
    };
    let quoted = |text: &str| {
        let rest = text.trim_start().strip_prefix('"')?;
        rest.split_once('"').map(|(word, _)| word.to_owned())
    };
    // Every second piece between quotes is the content of a string.
    for word in source.split('"').skip(1).step_by(2) {
        if word.contains('.') && name(word) && word.starts_with(|c: char| c.is_ascii_lowercase()) {
            out.insert(word.to_owned());
        }
    }
    for call in ["icon(", "glyph(", "symbol: Some("] {
        out.extend(source.split(call).skip(1).filter_map(quoted));
    }
    // The symbol of a button call is its third argument.
    for call in source.split("_button(").skip(1) {
        if let Some(third) = call.split(',').nth(2) {
            out.extend(quoted(third));
        }
    }
    for line in source.lines().filter(|line| line.contains(", p.")) {
        for tuple in line.split('(').skip(1) {
            // `("name", p.x)` or `("name", "Label", p.x)`.
            let parts: Vec<_> = tuple.split(',').collect();
            if parts.len() == 2 {
                out.extend(quoted(parts[0]));
            } else if parts.len() == 3 {
                // Either the first or the second is the symbol; a label has capitals.
                out.extend(quoted(parts[0]));
                out.extend(quoted(parts[1]));
            }
        }
    }
    for body in source.split("fn symbol(").skip(1) {
        let body = body.split("\n    }").next().unwrap_or_default();
        out.extend(body.split("=>").skip(1).filter_map(quoted));
    }
    out.retain(|word| name(word));
    out
}

fn read(directory: &Path, out: &mut BTreeSet<String>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let file = path.file_name().unwrap().to_string_lossy();
        if file.contains("test") || file == "fixture.rs" || file == "octicons.rs" {
            continue;
        }
        if path.is_dir() {
            read(&path, out);
        } else if file.ends_with(".rs") {
            out.extend(used(&fs::read_to_string(&path).unwrap()));
        }
    }
}

#[test]
fn every_symbol_of_the_portable_views_has_an_icon() {
    let packages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = BTreeSet::new();
    read(&packages.join("SharedUI/DesignSystemUI/src"), &mut found);
    for feature in fs::read_dir(packages.join("Features")).unwrap() {
        let feature = feature.unwrap().path();
        let name = feature.file_name().unwrap().to_string_lossy().into_owned();
        for layer in ["UI", "Core"] {
            let source = feature.join(format!("{name}{layer}/src"));
            if source.is_dir() {
                read(&source, &mut found);
            }
        }
    }
    let missing: Vec<_> = found
        .iter()
        .filter(|word| svg(word).is_none() && !NOT_SYMBOLS.contains(&word.as_str()))
        .collect();
    assert!(missing.is_empty(), "no icon for {missing:?}");
    // The scan must still find the names.
    assert!(found.len() > 30, "{found:?}");
}

#[test]
fn the_scan_finds_each_form_of_a_symbol() {
    let source = r#"
        icon("plain", p.accent);
        toolbar_icon_button("id", "Title", "buttonname", true);
        let a = ("tuple", p.success);
        let b = ("labelled", "Two words", p.danger);
        Item { symbol: Some("some") };
        fn symbol(self) -> &'static str {
            match self { Self::A => "matched" }
    }
        "two.parts"
    "#;
    let found = used(source);
    for name in [
        "plain",
        "buttonname",
        "tuple",
        "labelled",
        "some",
        "matched",
        "two.parts",
    ] {
        assert!(found.contains(name), "{name}");
    }
}

#[test]
fn each_icon_draws_at_each_scale_in_its_tint() {
    for name in SYMBOLS {
        for pixels in [14, 18, 21, 28] {
            let image = Octicons.symbol(name, 0x123456, 14, pixels).expect(name);
            assert_eq!(image.size(0).width, DevicePixels::from(u32::from(pixels)));
            // The buffer is BGRA. The most covered pixel has the tint. A thin
            // stroke need not cover a whole pixel, and then it rounds.
            let strongest = image
                .as_bytes(0)
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .max_by_key(|p| p[3]);
            let strongest = strongest.unwrap();
            assert!(strongest[3] > 127, "{name} {pixels} {strongest:?}");
            for (channel, wanted) in strongest.iter().zip([0x56u8, 0x34, 0x12]) {
                assert!(
                    channel.abs_diff(wanted) <= 2,
                    "{name} {pixels} {strongest:?}"
                );
            }
        }
    }
    // An active filter differs in shape, not only in tint.
    assert_ne!(
        svg("line.3.horizontal.decrease"),
        svg("line.3.horizontal.decrease.circle.fill")
    );
    assert!(Octicons.symbol("unknown", 0, 14, 14).is_none());
    assert!(Octicons.symbol("checkmark", 0, 14, 0).is_none());
}

#[test]
fn an_octicon_fills_its_square_of_16() {
    assert_eq!(
        [9, 10, 12, 14, 16, 28].map(|points| Octicons.square(points)),
        [16, 12, 16, 16, 16, 28]
    );
    let widest = |name| {
        let image = Octicons.symbol(name, 0, 16, 16).unwrap();
        let pixels = image.as_bytes(0).unwrap().as_chunks::<4>().0;
        let columns = pixels
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[3] > 40)
            .map(|(index, _)| index % 16);
        columns.clone().max().unwrap() - columns.min().unwrap() + 1
    };
    for name in ["gearshape", "sidebar.left", "line.3.horizontal.decrease"] {
        assert!(widest(name) >= 12, "{name} {}", widest(name));
    }
}
