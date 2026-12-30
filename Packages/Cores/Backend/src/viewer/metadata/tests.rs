use super::*;

#[test]
fn metadata_replies_decode_from_the_signed_wire() {
    let metadata: Metadata = serde_json::from_value(json!({
        "id":"PR_1",
        "assignees":{"nodes":[{"id":"U1","login":"octo"}],"pageInfo":{"hasNextPage":false}},
        "labels":{"nodes":[{"id":"L1","name":"bug","color":"d73a4a"}],"pageInfo":{"hasNextPage":false}},
        "milestone":{"id":"M1","number":4,"title":"Next","url":"https://example.test/4",
            "dueOn":819_126_000.0,"progressPercentage":92.5}
    }))
    .unwrap();
    assert_eq!(metadata.labels.nodes[0].rgb(), Some(0xd73a4a));
    assert_eq!(metadata.milestone.unwrap().progress_percentage, 92.5);

    let update: ProjectUpdate = serde_json::from_value(json!({
        "projectID":"P1",
        "item":{"id":"I1","isArchived":false,"fieldValueByName":{"optionId":"done"},
            "project":{"id":"P1","title":"Roadmap","url":"https://example.test/p","closed":false,
                "viewerCanUpdate":true,"field":{"id":"F1","options":[
                    {"id":"done","name":"Done","color":"GREEN","description":""}]}}}
    }))
    .unwrap();
    let item = update.item.unwrap();
    assert_eq!(item.status_option(), Some("done"));
    assert!(item.can_set_status());
    let removed: ProjectUpdate = serde_json::from_value(json!({"projectID":"P1"})).unwrap();
    assert_eq!(removed.item, None);
}

#[test]
fn a_read_only_viewer_asks_for_the_read_scope_only() {
    let project = MissingScope::Project;
    assert!(
        project
            .text(false, true)
            .contains("-s read:project in a terminal")
    );
    assert!(
        project
            .text(false, false)
            .contains("-s project in a terminal")
    );
    assert!(project.text(true, false).contains("-s project in Terminal"));
}

#[test]
fn a_missing_scope_is_distinct_from_other_failures() {
    let details = |failure: Value| json!({"backend":{"_0":{"viewer":{"_0":failure}}}});
    let project = details(json!({"scopeMissing":{"_0":"project"}}));
    assert_eq!(
        MissingScope::from_details(Some(&project)),
        Some(MissingScope::Project)
    );
    let teams = details(json!({"scopeMissing":{"_0":"readOrg"}}));
    assert_eq!(
        MissingScope::from_details(Some(&teams)),
        Some(MissingScope::ReadOrg)
    );
    let denied = details(json!({"gitHub":{"_0":{"graphQLRejected":{}}}}));
    assert_eq!(MissingScope::from_details(Some(&denied)), None);
    assert_eq!(MissingScope::from_details(None), None);
}
