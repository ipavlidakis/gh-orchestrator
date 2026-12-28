//! Merge outcomes through the exported bridge: a refusal before the POST has its own code,
//! and an unconfirmed POST stays uncertain.

use super::*;

const SUMMARY: &str =
    include_str!("../../../../Packages/RustGitHubCore/tests/fixtures/viewer/summary.response.json");
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn squash() -> Vec<u8> {
    let mut merge = vec![0, 1];
    metadata::text(&mut merge, HEAD);
    metadata::text(&mut merge, "main");
    merge.push(0);
    merge
}

#[test]
fn a_refused_merge_sends_nothing_and_an_unconfirmed_one_stays_uncertain() {
    // The test conversion knows one date.
    let summary = SUMMARY.replace(".500Z", ".123Z");
    let reads = Reads::viewer();
    for (token, reply) in [
        (2, summary.replace(HEAD, "moved")),
        (3, summary.replace("\"main\"", "\"release\"")),
        (4, summary.replace("CLEAN", "BLOCKED")),
    ] {
        assert_ne!(reply, summary);
        let preflight = reads.submit(token, 3, &squash());
        reads.reply(&preflight, reply.as_bytes());
        // `failure` also checks that no POST follows.
        assert_eq!(reads.failure(token), (53, 0));
    }

    // The readback sees the same moved head or blocked state after the POST started.
    for (token, observed) in [
        (5, summary.replace(HEAD, "moved")),
        (6, summary.replace("CLEAN", "BLOCKED")),
    ] {
        let preflight = reads.submit(token, 3, &squash());
        let (post, _) = reads.post(&preflight, &summary);
        assert_eq!(reads.send(viewer_writes::COMPLETE, post.token, 0, &[]), OK);
        let readback = reads.0.next().unwrap().0;
        reads.reply(&readback, observed.as_bytes());
        assert_eq!(reads.failure(token), (41, 0));
    }
}
