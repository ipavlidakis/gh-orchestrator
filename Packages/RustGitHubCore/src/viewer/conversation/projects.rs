use super::{ViewerConnection, connection};
use crate::dashboard_details::DetailFields;
use crate::json::Value;
use crate::viewer::ViewerReadError;
use crate::viewer::http::{field, object, optional, string};

/// One project item with its project and Status, for reads and mutation payloads.
macro_rules! project_item_fields {
    () => {
        "id isArchived
project {
  id title url closed viewerCanUpdate
  field(name: \"Status\") { ... on ProjectV2SingleSelectField { id options { id name color description } } }
}
fieldValueByName(name: \"Status\") { ... on ProjectV2ItemFieldSingleSelectValue { optionId } }"
    };
}
pub(crate) use project_item_fields;

pub(super) const FIELDS: &str = concat!(
    "projectItems(first: 50, includeArchived: true) {
  nodes { ",
    project_item_fields!(),
    " }
  pageInfo { hasNextPage endCursor }
}"
);

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerProject {
    pub id: String,
    pub title: String,
    pub url: String,
    pub closed: bool,
    pub viewer_can_update: bool,
    /// The single-select field named Status, when the query asked for it and it exists.
    pub status: Option<ViewerProjectStatus>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerProjectStatus {
    pub id: String,
    pub options: Vec<ViewerProjectOption>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerProjectOption {
    pub id: String,
    pub name: String,
    pub color: String,
    pub description: String,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerProjectItem {
    pub id: String,
    pub is_archived: bool,
    pub project: ViewerProject,
    pub status_option: Option<String>,
}

pub(crate) fn decode_items(
    pr: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerConnection<ViewerProjectItem>, ViewerReadError> {
    connection(field(pr, "projectItems", object)?, 50, |node| {
        decode_item(node, fields)
    })
}

pub(crate) fn decode_item(
    value: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerProjectItem, ViewerReadError> {
    let status_option = match optional(value, "fieldValueByName", object)? {
        Some(value) => optional(value, "optionId", string)?,
        None => None,
    };
    Ok(ViewerProjectItem {
        id: field(value, "id", string)?,
        is_archived: field(value, "isArchived", Value::as_bool)?,
        project: decode_project(field(value, "project", object)?, fields)?,
        status_option,
    })
}

pub(crate) fn decode_project(
    value: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerProject, ViewerReadError> {
    // A field named Status of another type matches no fragment and arrives empty.
    let status = optional(value, "field", object)?
        .filter(|field| field.get("id").is_some())
        .map(status)
        .transpose()?;
    Ok(ViewerProject {
        id: field(value, "id", string)?,
        title: field(value, "title", string)?,
        url: field(value, "url", |value| fields.url(value.as_str()?))?,
        closed: field(value, "closed", Value::as_bool)?,
        viewer_can_update: field(value, "viewerCanUpdate", Value::as_bool)?,
        status,
    })
}

fn status(value: &Value) -> Result<ViewerProjectStatus, ViewerReadError> {
    let options = field(value, "options", Value::as_array)?;
    Ok(ViewerProjectStatus {
        id: field(value, "id", string)?,
        options: options
            .iter()
            .map(|option| {
                Ok(ViewerProjectOption {
                    id: field(option, "id", string)?,
                    name: field(option, "name", string)?,
                    color: field(option, "color", string)?,
                    description: field(option, "description", string)?,
                })
            })
            .collect::<Result<_, ViewerReadError>>()?,
    })
}
