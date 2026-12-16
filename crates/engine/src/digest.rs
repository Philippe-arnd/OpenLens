//! The weekly digest: this week against last week, in a few lines, for the
//! PM's inbox and for agents (`digest` MCP tool).

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::{
    ERROR_COUNT, Filters, NOT_SERVER, Result, any_person, identified, int, lit, source, text,
};

/// One number, this week and last week.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Delta {
    /// Last 7 days.
    pub now: i64,
    /// The 7 days before.
    pub before: i64,
}

impl Delta {
    /// Relative change, or `None` when last week was 0.
    pub fn change(&self) -> Option<f64> {
        (self.before > 0).then(|| (self.now - self.before) as f64 / self.before as f64)
    }
}

/// The digest of one project.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Digest {
    /// Active users: the people identified, as on the board (#950,
    /// D-150), unless the project never identified anyone.
    pub users: Delta,
    /// Visitors: everyone who came, logged in or not (#950, D-150). Users
    /// are the identified ones among them; robots and the team are in
    /// neither.
    pub visitors: Delta,
    /// Sessions.
    pub sessions: Delta,
    /// Error events.
    pub errors: Delta,
    /// Failed requests in the last 7 days (#1010): not errors, but the
    /// digest names them so "0 errors" does not read as "all went well".
    pub failed_requests: i64,
    /// Completed tasks (success events of the feature map), per feature key.
    pub tasks: Vec<(String, Delta)>,
    /// The top insight cards of the board right now.
    pub insights: Vec<crate::Insight>,
    /// Goals, one line each with its status (#272; set by the server from
    /// the hourly goals pass).
    pub goals: Vec<(String, String)>,
    /// Objectives at risk or off track (#272).
    pub objectives_at_risk: Vec<String>,
    /// The production releases first seen in the last 7 days, newest
    /// first: (release, its verdict and first reason) (#522, D-067; set by
    /// the server from `releases.list`).
    pub releases: Vec<(String, String)>,
}

/// The digest's release lines from `releases.list` (#522): the
/// production releases with traffic first seen in the 7 days before
/// `now`, newest first, at most 5, each with its verdict (or *waiting*)
/// and its first reason.
#[must_use]
pub fn release_lines(
    r: &crate::releases::Releases,
    now: chrono::DateTime<chrono::Utc>,
) -> Vec<(String, String)> {
    let since = now - chrono::Duration::days(7);
    let mut rows: Vec<(chrono::DateTime<chrono::Utc>, &crate::releases::Release)> = r
        .releases
        .iter()
        .filter(|x| x.environment == crate::releases::PRODUCTION && x.users > 0)
        .filter_map(|x| {
            let at = crate::board_window::parse_local(&x.first_seen, &r.timezone)?;
            (at >= since).then_some((at, x))
        })
        .collect();
    rows.sort_by_key(|a| std::cmp::Reverse(a.0));
    rows.into_iter()
        .take(5)
        .map(|(_, x)| {
            let v = x.verdict.map_or("waiting", |v| v.shown());
            let line = match x.reasons.first() {
                Some(why) => format!("{v}: {why}"),
                None => v.to_owned(),
            };
            (x.release.clone(), line)
        })
        .collect()
}

/// Compute the digest (production environment, all roles).
pub async fn digest(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
) -> Result<Digest> {
    let f = Filters::default();
    let q = &q.with_params(&f.params()?);
    let src = source(map.map(|(m, _)| m));
    let w = f.clause(14)?;
    let now = "timestamp >= now() - INTERVAL '7 days'";
    // Users are people (#950, D-150): the board's rule, in a query of
    // their own (a `persons` lookup cannot sit in a CASE).
    let ident = identified(any_person(q, project).await?);
    let users_sql = format!(
        "SELECT count(DISTINCT CASE WHEN {now} THEN distinct_id END) AS u1, \
                count(DISTINCT CASE WHEN NOT ({now}) THEN distinct_id END) AS u0 \
         FROM {src} WHERE {w} AND {ident}"
    );
    let sql = format!(
        "SELECT count(DISTINCT CASE WHEN {now} AND {NOT_SERVER} THEN distinct_id END) AS v1, \
                count(DISTINCT CASE WHEN NOT ({now}) AND {NOT_SERVER} THEN distinct_id END) AS v0, \
                count(DISTINCT CASE WHEN {now} THEN session_id END) AS s1, \
                count(DISTINCT CASE WHEN NOT ({now}) THEN session_id END) AS s0, \
                sum(CASE WHEN {now} THEN {ERROR_COUNT} ELSE 0 END) AS e1, \
                sum(CASE WHEN NOT ({now}) THEN {ERROR_COUNT} ELSE 0 END) AS e0, \
                sum(CASE WHEN {now} AND event = '$request_failed' THEN 1 ELSE 0 END) AS f1 \
         FROM {src} WHERE {w}"
    );
    let successes: Vec<(String, String)> = map
        .map(|(m, _)| {
            m.features
                .iter()
                .filter_map(|x| Some((x.key.clone(), x.success.clone()?)))
                .collect()
        })
        .unwrap_or_default();
    let tasks_sql = if successes.is_empty() {
        None
    } else {
        let list = successes
            .iter()
            .map(|(_, e)| lit(e))
            .collect::<Result<Vec<_>>>()?
            .join(", ");
        Some(format!(
            "SELECT event, sum(CASE WHEN {now} THEN 1 ELSE 0 END) AS n1, \
                    sum(CASE WHEN NOT ({now}) THEN 1 ELSE 0 END) AS n0 \
             FROM {src} WHERE {w} AND event IN ({list}) GROUP BY event"
        ))
    };
    let (totals, users) = futures::try_join!(q.sql(project, &sql), q.sql(project, &users_sql))?;
    let mut d = Digest::default();
    if let Some(r) = users.rows.first() {
        d.users = Delta {
            now: int(r, "u1"),
            before: int(r, "u0"),
        };
    }
    if let Some(r) = totals.rows.first() {
        d.visitors = Delta {
            now: int(r, "v1"),
            before: int(r, "v0"),
        };
        d.sessions = Delta {
            now: int(r, "s1"),
            before: int(r, "s0"),
        };
        d.errors = Delta {
            now: int(r, "e1"),
            before: int(r, "e0"),
        };
        d.failed_requests = int(r, "f1");
    }
    if let Some(sql) = tasks_sql {
        let rows = q.sql(project, &sql).await?.rows;
        for (key, ev) in &successes {
            let r = rows
                .iter()
                .find(|r| text(r, "event").as_deref() == Some(ev.as_str()));
            d.tasks.push((
                key.clone(),
                Delta {
                    now: r.map_or(0, |r| int(r, "n1")),
                    before: r.map_or(0, |r| int(r, "n0")),
                },
            ));
        }
        d.tasks.sort_by_key(|t| std::cmp::Reverse(t.1.now));
    }
    let board = crate::board(q, project, &f, map).await?;
    d.insights = board.insights.into_iter().take(3).collect();
    Ok(d)
}

fn trend(d: &Delta) -> String {
    match d.change() {
        Some(c) if c.abs() < 0.005 => "→ same as last week".into(),
        Some(c) => format!(
            "{} {:+.0}% vs last week ({})",
            if c > 0.0 { "↗" } else { "↘" },
            c * 100.0,
            d.before
        ),
        None if d.now > 0 => "new this week".into(),
        None => "—".into(),
    }
}

/// What follows the error count when requests failed (#1010): failed
/// requests are not errors, so a week with 0 errors still says them.
fn failed_requests(d: &Digest) -> String {
    let n = d.failed_requests;
    let what = if n == 1 {
        "1 request failed".to_owned()
    } else {
        format!("{n} requests failed")
    };
    if n <= 0 {
        String::new()
    } else if d.errors.now == 0 {
        format!(" (but {what})")
    } else {
        format!(" (and {what})")
    }
}

/// The digest as Markdown (email body, agents).
pub fn digest_markdown(project_name: &str, board_url: &str, d: &Digest) -> String {
    let mut s = format!("# {project_name}: your week\n\n");
    s.push_str(&format!(
        "- **Active users:** {} {}\n",
        d.users.now,
        trend(&d.users)
    ));
    s.push_str(&format!(
        "- **All visitors:** {} {}\n",
        d.visitors.now,
        trend(&d.visitors)
    ));
    s.push_str(&format!(
        "- **Sessions:** {} {}\n",
        d.sessions.now,
        trend(&d.sessions)
    ));
    s.push_str(&format!(
        "- **Errors:** {} {}{}\n",
        d.errors.now,
        trend(&d.errors),
        failed_requests(d)
    ));
    if !d.tasks.is_empty() {
        s.push_str("\n## Completed tasks\n\n");
        for (k, t) in &d.tasks {
            s.push_str(&format!("- **{k}:** {} {}\n", t.now, trend(t)));
        }
    }
    if !d.insights.is_empty() {
        s.push_str("\n## What to focus on\n\n");
        for i in &d.insights {
            s.push_str(&format!(
                "- **{}** ({}). Next step: {}\n",
                i.title, i.evidence, i.next_step
            ));
        }
    }
    if !d.releases.is_empty() {
        s.push_str("\n## Releases\n\n");
        for (name, line) in &d.releases {
            s.push_str(&format!("- **{name}:** {line}\n"));
        }
    }
    if !d.goals.is_empty() {
        s.push_str("\n## Goals\n\n");
        for o in &d.objectives_at_risk {
            s.push_str(&format!("- **Objective at risk:** {o}\n"));
        }
        for (line, st) in &d.goals {
            s.push_str(&format!("- {line} — **{st}**\n"));
        }
    }
    s.push_str(&format!("\nOpen the board: {board_url}\n"));
    s
}

/// One project's section of the digest across projects (#717): its name,
/// its board's address, and its digest or why it could not be computed.
pub struct DigestSection<'a> {
    /// Project name.
    pub name: &'a str,
    /// Its board.
    pub board_url: &'a str,
    /// Its digest, or what failed.
    pub digest: std::result::Result<&'a Digest, String>,
}

/// The digest across projects as Markdown (#717, D-118): one section per
/// project, in the order given (the portfolio's: what needs attention
/// first), each the project's own digest one heading level down.
pub fn digests_markdown(portfolio_url: &str, sections: &[DigestSection<'_>]) -> String {
    let mut s = format!("# Your week across {} projects\n", sections.len());
    for sec in sections {
        s.push('\n');
        match &sec.digest {
            Ok(d) => {
                for line in digest_markdown(sec.name, sec.board_url, d).lines() {
                    if line.starts_with('#') {
                        s.push('#');
                    }
                    s.push_str(line);
                    s.push('\n');
                }
            }
            Err(why) => s.push_str(&format!(
                "## {}: your week\n\nNot available now: {why}\n\nOpen the board: {}\n",
                sec.name, sec.board_url
            )),
        }
    }
    s.push_str(&format!("\nAll projects at once: {portfolio_url}\n"));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Errors line of the digest of `d`.
    fn errors_line(d: &Digest) -> String {
        digest_markdown("App", "https://x", d)
            .lines()
            .find(|l| l.starts_with("- **Errors:**"))
            .map(str::to_owned)
            .unwrap_or_default()
    }

    #[test]
    fn the_errors_line_names_failed_requests() {
        let mut d = Digest::default();
        assert!(!errors_line(&d).contains("failed"), "{}", errors_line(&d));
        d.failed_requests = 2;
        let none = errors_line(&d);
        assert!(none.contains("2 requests failed"), "{none}");
        d.failed_requests = 1;
        let one = errors_line(&d);
        assert!(one.contains("1 request failed"), "{one}");
        d.errors.now = 3;
        let both = errors_line(&d);
        assert!(both.contains("1 request failed") && both != one, "{both}");
    }
}
