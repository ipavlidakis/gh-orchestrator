use super::*;
use crate::{fixture::response, native_diff::Gap};
use serde_json::json;

const PATH: &str = "Sources/Branches.swift";

fn gap(index: usize) -> Gap {
    Gap {
        index,
        start: 4 + index as u32 * 10,
        size: 3,
    }
}

fn files() -> State {
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42/files").unwrap();
    let mut state = State::new(link);
    for _ in 0..3 {
        for read in state.drain() {
            let reply = response(&read);
            state.complete(read, Ok(reply));
        }
    }
    state
}

fn read(state: &mut State) -> Option<Read> {
    let is_file = |read: &Read| matches!(read.resource, Resource::FileText(..));
    state.drain().into_iter().find(is_file)
}

#[test]
fn one_read_opens_the_gap_and_the_next_press_needs_none() {
    let mut state = files();
    state.expand_lines(PATH, gap(1), Toward::Start);
    state.expand_lines(PATH, gap(1), Toward::Start);
    let first = read(&mut state).unwrap();
    assert_eq!(first.operation().1["path"], PATH);
    assert_eq!(state.drain().len(), 0);
    let reply = response(&first);
    state.complete(first, Ok(reply));
    let expansion = &state.expansions[PATH];
    assert!(expansion.text.is_some() && expansion.waiting.is_none());
    assert_eq!(expansion.reveals.len(), 1);
    let version = expansion.version;
    state.expand_lines(PATH, gap(0), Toward::End);
    assert!(read(&mut state).is_none());
    assert_eq!(state.expansions[PATH].reveals.len(), 2);
    assert!(state.expansions[PATH].version > version);
    state.reset_files();
    assert!(state.expansions.is_empty());
}

#[test]
fn a_reply_that_cannot_be_shown_stays_an_error_until_the_next_press() {
    let replies = [
        (
            json!({"text":"other"}),
            "The file does not agree with the diff.",
        ),
        (json!({"isBinary":true}), "This is a binary file."),
        (
            json!({"isTruncated":true,"text":""}),
            "The file is too large to show more lines.",
        ),
        (json!({}), "GitHub did not send the text of this file."),
    ];
    let mut state = files();
    for (reply, message) in replies {
        state.expand_lines(PATH, gap(1), Toward::Start);
        let file = read(&mut state).unwrap();
        state.complete(file.clone(), Ok(reply));
        assert_eq!(state.errors[&file.resource], message);
        assert!(state.expansions[PATH].text.is_none());
        assert_eq!(
            state.expansions[PATH].waiting,
            Some((gap(1), Toward::Start))
        );
    }
}
