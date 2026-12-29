//! The event list and its families. Moved out of lib.rs as is (#307).

use super::*;

/// Event families, read at a glance on the events page (#217): the key,
/// its label, and the event names in it. `custom` is every event the app
/// names itself (no `$`), `other` the remaining `$` events.
pub const FAMILIES: &[(&str, &str, &[&str])] = &[
    ("page", "Page views", &["$pageview", "$scroll"]),
    ("click", "Clicks", &["$click", "$rage"]),
    ("form", "Forms", &["$submit"]),
    ("feature", "Features", &["$feature"]),
    ("identify", "Logins", &["$identify"]),
    ("error", "Errors", &["$error", "$request_failed"]),
    ("vital", "Web vitals", &["$vital"]),
    ("survey", "Surveys", &["$survey", "$mood", "$mood_shown"]),
    ("custom", "App events", &[]),
    ("other", "Other", &[]),
];

/// The family of an event name (a key of [`FAMILIES`]).
#[must_use]
pub fn family(event: &str) -> &'static str {
    if !event.starts_with('$') {
        return "custom";
    }
    FAMILIES
        .iter()
        .find(|(_, _, names)| names.contains(&event))
        .map_or("other", |(k, _, _)| k)
}

/// How the events page lists events: filters, sort and position.
#[derive(Debug, Clone, Default)]
pub struct EventQuery {
    /// One event name.
    pub event: Option<String>,
    /// A family key of [`FAMILIES`].
    pub family: Option<String>,
    /// One user (`distinct_id`).
    pub person: Option<String>,
    /// Text the page path contains.
    pub path: Option<String>,
    /// Days back (1 to 90; default 30).
    pub days: Option<i64>,
    /// `time` (newest first, default), `event` or `person`.
    pub sort: Option<String>,
    /// Cursor: the timestamp of the last row shown. Only the events after
    /// that row, in the order of the list, are returned.
    pub before: Option<String>,
    /// The uuid of that row, which orders the events of one timestamp.
    /// Without it, only the events strictly older than `before`.
    pub before_id: Option<String>,
    /// The event name (`event` sort) or the user (`person` sort) of that
    /// row; these sorts start from the first row without it.
    pub after: Option<String>,
    /// Rows to return (at most 200).
    pub limit: usize,
}

/// Events matching an [`EventQuery`].
pub async fn event_list(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<&FeatureMap>,
    eq: &EventQuery,
) -> Result<Vec<EventRow>> {
    let days = eq.days.unwrap_or(30).clamp(1, 90);
    events_in(q, project, f, map, eq, f.clause(days)?).await
}

/// [`event_list`] over the window `w`, a clause of `f`, whatever `eq.days`
/// says.
pub(crate) async fn events_in(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<&FeatureMap>,
    eq: &EventQuery,
    mut w: String,
) -> Result<Vec<EventRow>> {
    let mut params = f.params()?;
    let src = source(map);
    if let Some(e) = &eq.event {
        w.push_str(&format!(" AND event = {}", crate::bind(&mut params, e)?));
    }
    if let Some(p) = &eq.person {
        w.push_str(&format!(
            " AND distinct_id = {}",
            crate::bind(&mut params, p)?
        ));
    }
    if let Some(p) = &eq.path {
        w.push_str(&format!(
            " AND strpos(path, {}) > 0",
            crate::bind(&mut params, p)?
        ));
    }
    if let Some(fam) = eq.family.as_deref() {
        let known = |names: &[&str]| -> Result<String> {
            Ok(names
                .iter()
                .map(|n| lit(n))
                .collect::<Result<Vec<_>>>()?
                .join(", "))
        };
        match fam {
            "custom" => w.push_str(" AND event NOT LIKE '$%'"),
            "other" => {
                let all: Vec<&str> = FAMILIES
                    .iter()
                    .flat_map(|(_, _, n)| n.iter().copied())
                    .collect();
                w.push_str(&format!(
                    " AND event LIKE '$%' AND event NOT IN ({})",
                    known(&all)?
                ));
            }
            k => match FAMILIES.iter().find(|(key, _, _)| *key == k) {
                Some((_, _, names)) => w.push_str(&format!(" AND event IN ({})", known(names)?)),
                None => return Err(EngineError::InvalidFilter("unknown event family")),
            },
        }
    }
    let column = match eq.sort.as_deref() {
        Some("event") => Some("event"),
        Some("person") => Some("distinct_id"),
        _ => None,
    };
    // The rows after the cursor, by value: an offset would shift as events
    // arrive, and several events may share one timestamp.
    if let Some(b) = &eq.before {
        let at = format!("CAST({} AS TIMESTAMP)", crate::bind(&mut params, b)?);
        let older = match &eq.before_id {
            Some(id) => format!(
                "timestamp <= {at} AND (timestamp < {at} OR uuid < {})",
                crate::bind(&mut params, id)?
            ),
            None => format!("timestamp < {at}"),
        };
        match (column, &eq.after) {
            (None, _) => w.push_str(&format!(" AND {older}")),
            (Some(c), Some(last)) => {
                let last = crate::bind(&mut params, last)?;
                w.push_str(&format!(
                    " AND {c} >= {last} AND ({c} > {last} OR ({older}))"
                ));
            }
            (Some(_), None) => {}
        }
    }
    let first = column.map_or_else(String::new, |c| format!("{c}, "));
    let q = &q.with_params(&params);
    let sql = format!(
        "SELECT CAST(timestamp AS VARCHAR) AS ts, uuid, event, distinct_id, role, path, feature, release, session_id \
         FROM {src} WHERE {w} ORDER BY {first}timestamp DESC, uuid DESC LIMIT {}",
        eq.limit.clamp(1, 200)
    );
    let r = q.sql(project, &sql).await?;
    Ok(r.rows
        .iter()
        .map(|r| EventRow {
            timestamp: text(r, "ts").unwrap_or_default(),
            uuid: text(r, "uuid").unwrap_or_default(),
            event: text(r, "event").unwrap_or_default(),
            distinct_id: text(r, "distinct_id").unwrap_or_default(),
            role: text(r, "role"),
            path: text(r, "path"),
            feature: text(r, "feature"),
            release: text(r, "release"),
            session_id: text(r, "session_id"),
        })
        .collect())
}
