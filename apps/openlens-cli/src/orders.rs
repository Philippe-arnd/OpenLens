//! `openlens-cli orders` (#1090, D-234): the standing orders of a project
//! and their runs (`orders.list`), through the REST API. Switching one on
//! is a signed-in admin's, on the dashboard.

use openlens_agentkit::query_value;

use crate::{Client, out};

/// `GET /api/projects/{project}/orders`, printed.
pub(crate) fn run(c: &Client, project: &str) -> Result<bool, String> {
    let path = format!("/api/projects/{}/orders", query_value(project));
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
