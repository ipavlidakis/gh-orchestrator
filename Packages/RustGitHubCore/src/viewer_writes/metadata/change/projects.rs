//! The project half of the metadata changes.

use super::*;
use crate::viewer::{ViewerConnection, ViewerProjectItem};

pub(super) const PROJECT_READ: &str = concat!(
    "query PRProjectItem($owner: String!, $name: String!, $number: Int!, $project: ID!) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) { id
    projectItems(first: 50, includeArchived: true) { nodes { ",
    project_item_fields!(),
    " } pageInfo { hasNextPage endCursor } }
  } }
  node(id: $project) { ... on ProjectV2 { id title url closed viewerCanUpdate } }
}"
);

type Items = ViewerConnection<ViewerProjectItem>;

impl MetadataChange {
    pub(super) fn plan_project(
        &self,
        pr: &Value,
        data: &Value,
        fields: &impl DetailFields,
    ) -> Result<Result<Plan, MetadataFailure>, ViewerReadError> {
        let node_id = field(pr, "id", string)?;
        let items = decode_items(pr, fields)?;
        if let Some(update) = self.project_state(&items, pr) {
            return Ok(Ok(Plan::Applied(update)));
        }
        let current = self.position(&items).map(|index| &items.nodes[index]);
        let payload = concat!("{ ", project_item_fields!(), " }");
        let item_payload = |name: &str| format!("item: {name} {payload}");
        let (mutation, payload, input) = match self {
            Self::AddProject { project } => {
                let node = optional(data, "node", object)?.filter(|node| node.get("id").is_some());
                let target = node.map(|node| decode_project(node, fields)).transpose()?;
                if !target.is_some_and(|project| project.viewer_can_update && !project.closed) {
                    return Ok(Err(MetadataFailure::Unavailable));
                }
                (
                    "AddProjectV2ItemById",
                    format!("item {payload}"),
                    format!(
                        "\"contentId\":{},\"projectId\":{}",
                        quoted(&node_id),
                        quoted(project)
                    ),
                )
            }
            Self::RemoveProject { project, item } => {
                if !current.is_some_and(|item| item.project.viewer_can_update) {
                    return Ok(Err(MetadataFailure::Unavailable));
                }
                (
                    "DeleteProjectV2Item",
                    "deletedItemId".into(),
                    format!(
                        "\"itemId\":{},\"projectId\":{}",
                        quoted(item),
                        quoted(project)
                    ),
                )
            }
            Self::ProjectStatus {
                project,
                item,
                option,
                expected,
            } => {
                let Some(current) = current.filter(|item| item.status_option == *expected) else {
                    return Ok(Err(MetadataFailure::Stale));
                };
                let status = current
                    .project
                    .status
                    .as_ref()
                    .filter(|_| current.project.viewer_can_update && !current.is_archived);
                let Some(status) = status else {
                    return Ok(Err(MetadataFailure::Unavailable));
                };
                let input = format!(
                    "\"fieldId\":{},\"itemId\":{},\"projectId\":{}",
                    quoted(&status.id),
                    quoted(item),
                    quoted(project)
                );
                match option {
                    None => (
                        "ClearProjectV2ItemFieldValue",
                        item_payload("projectV2Item"),
                        input,
                    ),
                    Some(option) if status.options.iter().any(|known| known.id == *option) => (
                        "UpdateProjectV2ItemFieldValue",
                        item_payload("projectV2Item"),
                        format!(
                            "{input},\"value\":{{\"singleSelectOptionId\":{}}}",
                            quoted(option)
                        ),
                    ),
                    Some(_) => return Ok(Err(MetadataFailure::Stale)),
                }
            }
            _ => unreachable!(),
        };
        Ok(Ok(Plan::Send {
            body: mutation_body("PRProject", mutation, &payload, &input),
            node_id,
        }))
    }

    fn position(&self, items: &Items) -> Option<usize> {
        items.nodes.iter().position(|item| match self {
            Self::AddProject { project } => item.project.id == *project,
            Self::RemoveProject { project, item: id }
            | Self::ProjectStatus {
                project, item: id, ..
            } => item.id == *id && item.project.id == *project,
            _ => false,
        })
    }

    pub(super) fn confirms_item(&self, item: &ViewerProjectItem) -> bool {
        match self {
            Self::AddProject { project } => item.project.id == *project,
            Self::ProjectStatus {
                item: id, option, ..
            } => item.id == *id && item.status_option == *option,
            _ => false,
        }
    }

    /// The update when the complete item list already shows this change.
    pub(super) fn project_state(&self, items: &Items, pr: &Value) -> Option<MetadataUpdate> {
        let Some(index) = self.position(items) else {
            let is_removed =
                matches!(self, Self::RemoveProject { .. }) && !items.page_info.has_next_page;
            return is_removed.then(|| self.project_update(None));
        };
        let nodes = pr.get("projectItems")?.get("nodes")?.as_array()?;
        let node = nodes.iter().filter(|node| !node.is_null()).nth(index)?;
        self.confirms_item(&items.nodes[index])
            .then(|| self.project_update(Some(node)))
    }

    pub(super) fn project_update(&self, item: Option<&Value>) -> MetadataUpdate {
        let project = quoted(self.project().expect("a project change"));
        let mut json = format!("{{\"projectID\":{project},\"item\":");
        append_value(&mut json, item.unwrap_or(&Value::Null));
        json.push('}');
        MetadataUpdate(json)
    }
}
