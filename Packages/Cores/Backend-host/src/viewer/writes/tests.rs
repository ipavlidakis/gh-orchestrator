use super::*;

#[test]
fn a_review_keeps_the_order_of_the_bridge_input() {
    let selection = json!({"path": "p", "start": 3, "end": 2,
        "startSide": "LEFT", "endSide": "RIGHT"});
    let review = json!({"revision": {"id": "i", "baseRefOid": "b", "headRefOid": "h"},
        "event": "REQUEST_CHANGES", "body": "s",
        "annotations": [{"selection": selection, "body": "a"}]});
    let (code, bytes, _) = operation(&json!({"submitReview": {"_0": review}})).unwrap();
    let text = |text: &str| [&[0, 0, 0, 1], text.as_bytes()].concat();
    let expected = [
        text("i"),
        text("b"),
        text("h"),
        vec![2],
        text("s"),
        vec![0, 0, 0, 1],
        text("p"),
        3i64.to_be_bytes().to_vec(),
        2i64.to_be_bytes().to_vec(),
        vec![0, 1],
        text("a"),
    ]
    .concat();
    // The mutation ID of 16 bytes comes first.
    assert_eq!((code, &bytes[16..]), (REVIEW, &expected[..]));
}

/// The rows of the at-most-once table do not cover every metadata change.
#[test]
fn each_metadata_change_keeps_the_order_of_the_bridge_input() {
    let text = |text: &str| [&[0, 0, 0, 1], text.as_bytes()].concat();
    let list = |one: &str| [vec![0, 0, 0, 1], text(one)].concat();
    let some = |one: &str| [vec![1], text(one)].concat();
    for (change, expected) in [
        (
            json!({"updateReviewers": {"addUserIDs": ["u"], "addTeamIDs": ["t"],
                "removeIDs": ["r"]}}),
            vec![vec![0], list("u"), list("t"), list("r")],
        ),
        (
            json!({"setAssignees": {"ids": ["a"], "expected": ["b"]}}),
            vec![vec![1], list("a"), list("b")],
        ),
        (
            json!({"setLabels": {"ids": ["a"], "expected": ["b"]}}),
            vec![vec![2], list("a"), list("b")],
        ),
        (
            json!({"setMilestone": {"expected": "m"}}),
            vec![vec![3, 0], some("m")],
        ),
        (
            json!({"addProjectItem": {"projectID": "p"}}),
            vec![vec![4], text("p")],
        ),
        (
            json!({"removeProjectItem": {"projectID": "p", "itemID": "i"}}),
            vec![vec![5], text("p"), text("i")],
        ),
        (
            json!({"setProjectStatus": {"projectID": "p", "itemID": "i", "optionID": "o"}}),
            vec![vec![6], text("p"), text("i"), some("o"), vec![0]],
        ),
    ] {
        let (code, bytes, _) = operation(&change).unwrap();
        assert_eq!((code, bytes), (METADATA, expected.concat()), "{change}");
    }
}
