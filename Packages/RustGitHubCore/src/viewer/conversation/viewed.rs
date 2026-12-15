use super::ViewerPageInfo;
use crate::dashboard::DashboardAddress;
use crate::json::Value;
use crate::reads::ReadRequest;
use crate::viewer::http::{
    FILE_CATALOG_OPERATION, catalog_page, matches_graphql_variables, matches_pull_request,
};
use crate::viewer::{DiffRevision, ViewerError, ViewerReadError};

pub(super) fn matches(
    request: &ReadRequest,
    address: &DashboardAddress,
    after: Option<&str>,
) -> bool {
    matches_graphql_variables(request, FILE_CATALOG_OPERATION, |variables| {
        let cursor = match variables.get("after") {
            None | Some(Value::Null) => None,
            Some(Value::String(cursor)) => Some(cursor.as_str()),
            Some(_) => return false,
        };
        matches_pull_request(variables, address) && cursor == after
    })
}

pub(super) fn decode(
    bytes: &[u8],
    path: &str,
    after: Option<&str>,
    expected: &DiffRevision,
) -> Result<bool, ViewerReadError> {
    let page = catalog_page(bytes)?;
    ViewerPageInfo {
        has_next_page: page.has_next_page,
        end_cursor: page.end_cursor,
    }
    .next_cursor(after)?;
    if &page.revision != expected {
        return Err(ViewerError::DiffRevisionChanged.into());
    }
    let file = page
        .files
        .iter()
        .find(|file| file.path == path)
        .ok_or(ViewerError::DiffRevisionChanged)?;
    Ok(file.viewer_viewed_state == "VIEWED")
}
