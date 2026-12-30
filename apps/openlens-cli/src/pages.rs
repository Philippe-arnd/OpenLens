//! `openlens-cli pages` (#961): the most viewed pages with scroll depth
//! and hotspots (`pages.list`), or with `--path` one page's click map and
//! most clicked elements (`pages.click_map`), through the REST API, as the
//! MCP `pages` tool reads them.

use crate::{Client, views};

/// The arguments of `openlens-cli pages`.
#[derive(clap::Args, Debug)]
pub(crate) struct PagesArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// One page's path: its click map and most clicked elements.
    #[arg(long)]
    path: Option<String>,
    /// Only the clicks of one viewport class: mobile (< 768 px),
    /// tablet (< 1024 px) or desktop.
    #[arg(long)]
    viewport: Option<String>,
    /// With --path: click map cells, busiest first, 1 to 3000.
    #[arg(long)]
    cells: Option<u32>,
    /// Without --path: the last days read, 1 to 90 (default 30).
    #[arg(long)]
    days: Option<u32>,
    /// Without --path: only the pages whose address holds this text.
    #[arg(long)]
    search: Option<String>,
    /// Without --path: the order: views (default), people or path.
    #[arg(long)]
    sort: Option<String>,
    /// Without --path: pages listed, 1 to 100 (default 15).
    #[arg(long)]
    limit: Option<u32>,
    /// With --path: 7d (whole days) or rolling (the last 7 x 24 hours)
    /// instead of the last 28 whole days.
    #[arg(long, requires = "path")]
    window: Option<String>,
    /// Environment (default production).
    #[arg(long)]
    env: Option<String>,
    /// Only this role.
    #[arg(long)]
    role: Option<String>,
    /// Only this release.
    #[arg(long)]
    release: Option<String>,
}

/// `GET /api/projects/{project}/pages` or `…/pages/map`, printed.
pub(crate) fn run(c: &Client, a: &PagesArgs) -> Result<bool, String> {
    let cells = a.cells.map(|n| n.to_string());
    let days = a.days.map(|n| n.to_string());
    let limit = a.limit.map(|n| n.to_string());
    let q = [
        ("days", days.as_deref()),
        ("search", a.search.as_deref()),
        ("sort", a.sort.as_deref()),
        ("limit", limit.as_deref()),
        ("path", a.path.as_deref()),
        ("viewport", a.viewport.as_deref()),
        ("cells", cells.as_deref()),
        ("window", a.window.as_deref()),
        ("env", a.env.as_deref()),
        ("role", a.role.as_deref()),
        ("release", a.release.as_deref()),
    ];
    let tail = if a.path.is_some() {
        "pages/map"
    } else {
        "pages"
    };
    views::get(c, &a.project, tail, &q)
}
