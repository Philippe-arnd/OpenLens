//! The board's churn line (#616, #748): every role of a snapshot from one
//! query, kept for an hour.

use std::collections::HashMap;

use chrono::Utc;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use super::{ChurnLine, median_days};
use crate::{Filters, INTERACTION, Result, int, text};

/// The board's [`ChurnLine`] (#616): the users query of [`super::churn`] and the
/// cancellations, on the board's engine `q`, source `src` and
/// identified-user condition `ident`.
///
/// One query answers every role of a snapshot (#748): it groups each user
/// once over all roles and once per role, so the board and its boards
/// filtered by role (five at once in the `scale` job) read the 90 days of
/// every identified user (about 3 s at 4 M events) once instead of five
/// times. Each role's line is the one a role filter would give: that
/// role's events only.
///
/// The lines are kept for [`LINE_FOR`] per data root, project, filters
/// but the role, churn window, churn event, source and identified-user
/// condition (#748): two numbers that move by the day were paid again on
/// every recompute of every board. Boards computed at once wait for the
/// first instead of each running the query.
pub(crate) async fn line(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    src: &str,
    ident: &str,
) -> Result<ChurnLine> {
    let c = map.map_or(14, |m| i64::from(m.churn_days()));
    let event = map.and_then(|m| m.churn_event.as_deref());
    let every = Filters {
        role: None,
        ..f.clone()
    };
    let key = format!(
        "{}\u{0}{project}\u{0}{every:?}\u{0}{c}\u{0}{event:?}\u{0}{src}\u{0}{ident}",
        q.root().display(),
    );
    let none = || ChurnLine {
        window: c,
        ..ChurnLine::default()
    };
    let slot = line_slot(&key);
    // Held while the lines are computed: a board computed at the same time
    // waits here, then reads what the first one kept.
    let mut kept = slot.lock().await;
    let fresh = match &*kept {
        Some((at, l)) if at.elapsed() < LINE_FOR => Some(l.clone()),
        _ => None,
    };
    let lines = match fresh {
        Some(l) => l,
        None => {
            let l = std::sync::Arc::new(lines_now(q, project, event, &every, src, ident, c).await?);
            *kept = Some((std::time::Instant::now(), l.clone()));
            l
        }
    };
    drop(kept);
    if let Some(l) = lines.by_role.get(&f.role) {
        return Ok(l.clone());
    }
    if lines.complete || f.role.is_none() {
        // Nobody with this role over the window.
        return Ok(none());
    }
    // More roles than one answer holds: this role on its own.
    let own = lines_now(q, project, event, f, src, ident, c).await?;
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
/// Snapshots kept at most (one per board key; the old ones go first, then
/// any idle one).
const LINES_KEPT: usize = 256;

/// The lines of one key, when computed, and when.
type LineSlot =
    std::sync::Arc<futures::lock::Mutex<Option<(std::time::Instant, std::sync::Arc<Lines>)>>>;
type LineCache = std::sync::Mutex<HashMap<String, LineSlot>>;

fn new_slot() -> LineSlot {
    std::sync::Arc::new(futures::lock::Mutex::new(None))
}

fn line_cache() -> &'static LineCache {
    static CACHE: std::sync::OnceLock<LineCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(LineCache::default)
}

/// The slot of `key`, made when missing. A poisoned lock gives a slot of
/// its own: the lines are computed again, not shared.
fn line_slot(key: &str) -> LineSlot {
    let Ok(mut cache) = line_cache().lock() else {
        return new_slot();
    };
    if let Some(s) = cache.get(key) {
        return s.clone();
    }
    // A slot being computed is busy and stays; an idle one goes once its
    // lines are old.
    cache.retain(|_, s| {
        s.try_lock()
            .is_none_or(|g| matches!(&*g, Some((at, _)) if at.elapsed() < LINE_FOR))
    });
    if cache.len() >= LINES_KEPT
        && let Some(idle) = cache
            .iter()
            .find(|(_, s)| s.try_lock().is_some())
            .map(|(k, _)| k.clone())
    {
        cache.remove(&idle);
    }
    let s = new_slot();
    cache.insert(key.to_owned(), s.clone());
    s
}

/// One row per (role or every role, lifetime in days, churned) over the
/// window `w`: the users in it (`n`), and those of them active at the
/// start of the last churn window `c` (`at_start`), with `today` in days
/// since 1970. A user's first and last days are those of their
/// interactions (UTC days, as [`super::users_sql`] reads them); `cancel` marks
/// the events of a user who cancelled. A row with no `rk` is every role
/// together; the others carry `=` and the role.
fn lines_sql(src: &str, w: &str, ident: &str, cancel: &str, today: i64, c: i64) -> String {
    let start = today - c;
    let back = start - c;
    format!(
        "WITH u AS (SELECT rk, \
           CAST(floor(date_part('epoch', min(CASE WHEN {INTERACTION} THEN timestamp END)) / 86400) AS BIGINT) AS fd, \
           CAST(floor(date_part('epoch', max(CASE WHEN {INTERACTION} THEN timestamp END)) / 86400) AS BIGINT) AS ld, \
           max(CASE WHEN {cancel} THEN 1 ELSE 0 END) AS cancelled \
           FROM (SELECT distinct_id, timestamp, event, \
                 CASE WHEN role IS NULL THEN '' ELSE '=' || role END AS rk \
                 FROM {src} WHERE {w} AND {ident} AND ({INTERACTION} OR {cancel})) e \
           GROUP BY GROUPING SETS ((distinct_id), (distinct_id, rk))) \
         SELECT rk, ld - fd AS life, \
           CASE WHEN {today} - ld > {c} OR cancelled > 0 THEN 1 ELSE 0 END AS gone, \
           sum(CASE WHEN fd < {start} AND ld >= {back} THEN 1 ELSE 0 END) AS at_start, \
           count(*) AS n \
         FROM u WHERE fd IS NOT NULL AND ld IS NOT NULL AND (rk IS NULL OR rk <> '') \
         GROUP BY 1, 2, 3 ORDER BY rk NULLS FIRST"
    )
}

/// [`line`]'s lines, computed with the filters `f` (their role, if any,
/// filters the events as on the Churn page).
async fn lines_now(
    q: &QueryEngine,
    project: &str,
    event: Option<&str>,
    f: &Filters,
    src: &str,
    ident: &str,
    c: i64,
) -> Result<Lines> {
    let q = &q.with_params(&f.params()?);
    let w = f.clause(90)?;
    let cancel = match event {
        Some(ev) => format!("event = {}", crate::lit(ev)?),
        None => "FALSE".to_owned(),
    };
    let today = Utc::now().timestamp().div_euclid(86_400);
    let res = q
        .sql(project, &lines_sql(src, &w, ident, &cancel, today, c))
        .await?;
    let mut lives: HashMap<Option<String>, Vec<(i64, bool)>> = HashMap::new();
    let mut out = Lines {
        by_role: HashMap::new(),
        complete: !res.truncated,
    };
    for r in &res.rows {
        let role = text(r, "rk").map(|k| k.strip_prefix('=').unwrap_or(&k).to_owned());
        let (life, gone, n) = (int(r, "life"), int(r, "gone") > 0, int(r, "n"));
        let at_start = int(r, "at_start");
        let l = out.by_role.entry(role.clone()).or_insert(ChurnLine {
            window: c,
            ..ChurnLine::default()
        });
        l.active_at_start += at_start;
        if gone {
            l.churned_recent += at_start;
        }
        lives.entry(role).or_default().extend(std::iter::repeat_n(
            (life, gone),
            usize::try_from(n).unwrap_or(0),
        ));
    }
    for (role, l) in &mut out.by_role {
        l.median_days = lives.get(role).and_then(|v| median_days(v));
    }
    Ok(out)
}
