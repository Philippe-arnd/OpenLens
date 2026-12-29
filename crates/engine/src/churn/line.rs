//! The board's churn line (#616, #748): every role of a snapshot from one
//! query, kept for an hour.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde_json::Value;

use super::{ChurnLine, WHOLE_DAYS, median_days};
use crate::population::FOLLOWED;
use crate::{EngineError, Filters, INTERACTION, Result, int, text};

/// Where the board's churn line reads its users (#937): the board's event
/// source, and `person_day` for the closed days rolled up with the map in
/// force.
pub(crate) struct Reads<'a> {
    /// The board's event source.
    pub src: &'a str,
    /// Whether the project identified anyone outside its team: until then
    /// every visitor is a user ([`crate::USER`]), so the kept lines differ.
    pub anyone: bool,
    /// The canonical role of `person_day`'s raw `role`.
    pub role: &'a str,
    /// Closed days whose `person_day` was rolled with the map in force.
    pub rolled: &'a [NaiveDate],
}

/// The board's [`ChurnLine`] (#616): the users query of [`super::churn`] and the
/// cancellations, on the board's engine `q`, read as `r` says.
///
/// A closed day rolled up with the interaction columns (D-148) gives its
/// users' first and last interactions from `person_day`; every other day,
/// and every cancellation, from the events (#937).
///
/// One query answers every role of a snapshot (#748): it groups each user
/// once over all roles and once per role, so the board and its boards
/// filtered by role (five at once in the `scale` job) read the 90 days of
/// every identified user (about 3 s at 4 M events) once instead of five
/// times. Each role's line is the one a role filter would give: that
/// role's events only.
///
/// The lines are kept for [`LINE_FOR`] per project, filters but the role,
/// churn window, churn event, source and whether anyone was identified
/// (#748), or until an erasure (D-266): two numbers that move by the day
/// were paid again on every recompute of every board. Boards computed at
/// once wait for the first instead of each running the query.
pub(crate) async fn line(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    r: &Reads<'_>,
) -> Result<ChurnLine> {
    let (src, anyone) = (r.src, r.anyone);
    let c = map.map_or(14, |m| i64::from(m.churn_days()));
    let event = map.and_then(|m| m.churn_event.as_deref());
    let every = Filters {
        role: None,
        ..f.clone()
    };
    let key = format!("{every:?} {c} {event:?} {anyone} {src}");
    let none = || ChurnLine {
        window: c,
        ..ChurnLine::default()
    };
    let now = Box::pin(async {
        let lines = lines_now(q, project, event, &every, r, c).await?;
        Ok::<_, EngineError>(Arc::new(lines))
    });
    let kept = q.kept();
    let lines = kept.get(project, "churn", key, |_| LINE_FOR, now).await?;
    let lines = lines.value;
    if let Some(l) = lines.by_role.get(&f.role) {
        return Ok(l.clone());
    }
    if lines.complete || f.role.is_none() {
        // Nobody with this role over the window.
        return Ok(none());
    }
    // More roles than one answer holds: this role on its own.
    let own = lines_now(q, project, event, f, r, c).await?;
    Ok(own
        .by_role
        .get(&None::<String>)
        .cloned()
        .unwrap_or_else(none))
}

/// The churn lines of one snapshot: every role together (`None`) and each
/// role on its own.
#[derive(Debug, Default)]
struct Lines {
    by_role: HashMap<Option<String>, ChurnLine>,
    /// Every role is in `by_role`: the answer was not cut at the row cap.
    complete: bool,
}

/// How long computed churn lines are reused.
const LINE_FOR: std::time::Duration = std::time::Duration::from_secs(3600);

/// One row per (role or every role, lifetime in days, churned) over the
/// users of `rows` ([`user_rows`]): the users in it (`n`), and those of
/// them active at the start of the last churn window `c` (`at_start`),
/// with `today` in days since 1970. A row with no `rk` is every role
/// together; the others carry `=` and the role. Those who were there before
/// the window have no lifetime ([`life_sql`]).
fn lines_sql(rows: &str, today: i64, c: i64) -> String {
    let start = today - c;
    let back = start - c;
    format!(
        "WITH d AS ({rows}), \
         u AS (SELECT distinct_id, rk, min(fd) AS fd, max(ld) AS ld, max(cancelled) AS cancelled \
           FROM (SELECT distinct_id, fd, ld, cancelled, \
                 CASE WHEN role IS NULL THEN '' ELSE '=' || role END AS rk FROM d) e \
           GROUP BY GROUPING SETS ((distinct_id), (distinct_id, rk))) \
         SELECT u.rk AS rk, {life} AS life, \
           CASE WHEN {today} - u.ld > {c} OR u.cancelled > 0 THEN 1 ELSE 0 END AS gone, \
           sum(CASE WHEN u.fd < {start} AND u.ld >= {back} THEN 1 ELSE 0 END) AS at_start, \
           count(*) AS n \
         FROM persons p RIGHT JOIN u ON p.person = u.distinct_id \
         WHERE u.fd IS NOT NULL AND u.ld IS NOT NULL AND (u.rk IS NULL OR u.rk <> '') \
         GROUP BY 1, 2, 3 ORDER BY rk NULLS FIRST",
        life = life_sql(today),
    )
}

/// How many days a user stayed, in SQL, from their first visit ever to their
/// last interaction. `u` is the user, with the days of their first and last
/// interactions in the window (`fd`, `ld`), and `p` their row of `persons`.
/// NULL when they were there before the window ([`WHOLE_DAYS`]).
pub(super) fn life_sql(today: i64) -> String {
    let first = format!("least(u.fd, {})", epoch_day("p.first_seen"));
    format!(
        "CASE WHEN {first} >= {from} THEN u.ld - {first} END",
        from = today - WHOLE_DAYS
    )
}

/// The UTC day (days since 1970) of the timestamp `t`.
fn epoch_day(t: &str) -> String {
    format!("CAST(floor(date_part('epoch', {t}) / 86400) AS BIGINT)")
}

/// One row per user and role over the last 90 days at `now`, with the
/// filters `f`, from the event source `src` and `person_day`, whose raw role
/// `role` maps: `distinct_id`, `role`, the days of their first and last
/// interactions (`fd`, `ld`; UTC days, as [`super::users_sql`] reads
/// them) and whether they cancelled (`cancelled`, an event matching
/// `cancel`). The first of a user's rows is the earliest `fd`, the last
/// the latest `ld`.
///
/// The closed days of `rolled` entirely inside the window come from
/// `person_day`'s interaction columns, every other day from the events
/// (D-040, D-148). Cancellations always come from the events: a narrow
/// scan of the one event.
pub(super) fn user_rows(
    (src, role): (&str, &str),
    rolled: &[NaiveDate],
    f: &Filters,
    now: DateTime<Utc>,
    cancel: &str,
) -> Result<String> {
    let w = f.clause_at(90, now)?;
    let (skip, from_rollup) = crate::board_people::split(rolled, now, 90, f, role);
    let mut sql = format!(
        "SELECT distinct_id, role, {fd} AS fd, {ld} AS ld, \
         max(CASE WHEN {cancel} THEN 1 ELSE 0 END) AS cancelled \
         FROM {src} WHERE {w} AND {FOLLOWED} AND ({INTERACTION} OR {cancel}){skip} \
         GROUP BY distinct_id, role",
        fd = epoch_day(&format!("min(CASE WHEN {INTERACTION} THEN timestamp END)")),
        ld = epoch_day(&format!("max(CASE WHEN {INTERACTION} THEN timestamp END)")),
    );
    let Some(rw) = from_rollup else {
        return Ok(sql);
    };
    sql.push_str(&format!(
        " UNION ALL SELECT distinct_id, role, fd, ld, 0 AS cancelled FROM \
         (SELECT person AS distinct_id, {role} AS role, {fd} AS fd, {ld} AS ld \
          FROM person_day WHERE {rw} AND last_interaction_ts IS NOT NULL) p WHERE {FOLLOWED}",
        fd = epoch_day("first_interaction_ts"),
        ld = epoch_day("last_interaction_ts"),
    ));
    if cancel != "FALSE" {
        sql.push_str(&format!(
            " UNION ALL SELECT distinct_id, role, CAST(NULL AS BIGINT) AS fd, \
             CAST(NULL AS BIGINT) AS ld, 1 AS cancelled \
             FROM {src} WHERE {w} AND {FOLLOWED} AND {cancel}"
        ));
    }
    Ok(sql)
}

/// [`line`]'s lines, computed with the filters `f` (their role, if any,
/// filters the events as on the Churn page).
async fn lines_now(
    q: &QueryEngine,
    project: &str,
    event: Option<&str>,
    f: &Filters,
    reads: &Reads<'_>,
    c: i64,
) -> Result<Lines> {
    let q = &q.with_params(&f.params()?);
    let now = Utc::now();
    let cancel = match event {
        Some(ev) => format!("event = {}", crate::lit(ev)?),
        None => "FALSE".to_owned(),
    };
    // Only the days rolled up with the interaction columns (D-148).
    let rolled = crate::board_people::with_interactions(q, project, reads.rolled).await?;
    let rows = user_rows((reads.src, reads.role), &rolled, f, now, &cancel)?;
    let today = now.timestamp().div_euclid(86_400);
    let res = q.sql(project, &lines_sql(&rows, today, c)).await?;
    let mut lives: HashMap<Option<String>, Vec<(i64, bool)>> = HashMap::new();
    let mut out = Lines {
        by_role: HashMap::new(),
        complete: !res.truncated,
    };
    for r in &res.rows {
        let role = text(r, "rk").map(|k| k.strip_prefix('=').unwrap_or(&k).to_owned());
        let (gone, n) = (int(r, "gone") > 0, int(r, "n"));
        let at_start = int(r, "at_start");
        let l = out.by_role.entry(role.clone()).or_insert(ChurnLine {
            window: c,
            ..ChurnLine::default()
        });
        l.active_at_start += at_start;
        if gone {
            l.churned_recent += at_start;
        }
        if let Some(life) = r.get("life").and_then(Value::as_i64) {
            lives.entry(role).or_default().extend(std::iter::repeat_n(
                (life, gone),
                usize::try_from(n).unwrap_or(0),
            ));
        }
    }
    for (role, l) in &mut out.by_role {
        l.median_days = lives.get(role).and_then(|v| median_days(v));
        l.churn_rate = l.rate();
        l.churn_rate_range = crate::ranges::Range::of(l.churned_recent, l.active_at_start);
    }
    Ok(out)
}
