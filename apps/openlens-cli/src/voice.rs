//! `openlens-cli feedback` (#718, D-116): what users said, per rating and
//! feature, with the latest texts (`feedback.list` through the REST API);
//! `openlens-cli accounts` (#719, D-117): account health
//! (`accounts.list`).

use crate::{Client, out};

/// A query value, percent-encoded.
fn enc(v: &str) -> String {
    v.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// `GET /api/projects/{project}/feedback`, printed.
pub(crate) fn feedback(
    c: &Client,
    project: &str,
    texts: &[(&str, &Option<String>)],
    days: Option<i64>,
) -> Result<bool, String> {
    let mut q = Vec::new();
    for (key, value) in texts {
        if let Some(v) = value {
            q.push(format!("{key}={}", enc(v)));
        }
    }
    if let Some(d) = days {
        q.push(format!("days={d}"));
    }
    let (status, v) = c.call(
        "GET",
        &format!("/api/projects/{}/feedback?{}", enc(project), q.join("&")),
        None,
    )?;
    out(&v);
    Ok(status == 200)
}

/// `GET /api/projects/{project}/accounts`, printed.
pub(crate) fn accounts(
    c: &Client,
    project: &str,
    sort: Option<&str>,
    idle_days: Option<u32>,
    min_drop: Option<f64>,
    limit: Option<u32>,
) -> Result<bool, String> {
    let mut q = Vec::new();
    if let Some(s) = sort {
        q.push(format!("sort={}", enc(s)));
    }
    if let Some(n) = idle_days {
        q.push(format!("idle_days={n}"));
    }
    if let Some(n) = min_drop {
        q.push(format!("min_drop={n}"));
    }
    if let Some(n) = limit {
        q.push(format!("limit={n}"));
    }
    let (status, v) = c.call(
        "GET",
        &format!("/api/projects/{}/accounts?{}", enc(project), q.join("&")),
        None,
    )?;
    out(&v);
    Ok(status == 200)
}
