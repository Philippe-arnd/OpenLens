//! The audience of a project (#1002, D-160): **solo** when at most
//! [`SOLO_MAX_USERS`] identified users were seen over the last [`DAYS`]
//! days (a personal or internal tool, or someone trying OpenLens on their
//! own app), else **normal**. Decided on read, with no setting.
//!
//! It is the first thing the release comparisons, insights, map health,
//! relations and map statuses say. It changes no measure (#1145), only
//! what may be claimed about people:
//! - per-person numbers (a relation's lift and difference of success, the
//!   insights' readiness) are null, "not enough people to tell", never
//!   `false` or 0;
//! - a feature the one person never used is `low_sample` with a note,
//!   not `dead`.
//!
//! Users are counted as everywhere (D-150): identified people, or every
//! visitor when the project never identified anyone; the team's own
//! (`internal`) left out; every environment.

use chrono::{DateTime, Utc};
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::relations::Relation;
use crate::{Result, USER, before};

/// Most identified users over [`DAYS`] for the audience to be solo.
pub const SOLO_MAX_USERS: i64 = 2;
/// Days the audience is read over.
pub const DAYS: i64 = 30;
/// What a per-person number says when the audience is solo.
pub const NOT_ENOUGH_PEOPLE: &str = "not enough people to tell";
/// The note of a feature the one person never used (instead of `dead`).
pub const SOLO_UNUSED: &str = "not used in 30 days by the 1 or 2 people of this app: \
     not enough people to call it dead";

/// Who uses the project.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// At most [`SOLO_MAX_USERS`] identified users over [`DAYS`] days.
    Solo,
    /// More.
    #[default]
    Normal,
}

impl Audience {
    /// The audience of `users` identified users over [`DAYS`] days.
    #[must_use]
    pub fn of(users: i64) -> Self {
        if users <= SOLO_MAX_USERS {
            Self::Solo
        } else {
            Self::Normal
        }
    }

    /// Whether it is solo.
    #[must_use]
    pub fn is_solo(self) -> bool {
        self == Self::Solo
    }

    /// In plain words, for a solo audience (none otherwise).
    #[must_use]
    pub fn note(self) -> Option<String> {
        self.is_solo().then(|| {
            format!(
                "Solo audience: {SOLO_MAX_USERS} identified users at most over the last {DAYS} \
                 days (on an average day, when some are measured anonymously). The numbers are one or two people's; per-person numbers \
                 (lift, difference of success, readiness) are null: {NOT_ENOUGH_PEOPLE}."
            )
        })
    }
}

/// Null the per-person numbers of `relations` when `a` is solo: their
/// lift and the difference of success are not known.
pub fn hide(a: Audience, relations: &mut [Relation]) {
    if a.is_solo() {
        for r in relations {
            r.lift = None;
            (r.difference, r.interval, r.p) = (None, None, None);
        }
    }
}

/// The audience of `project` at `now`. One bounded read: the distinct
/// users of the last [`DAYS`] days, stopped at one more than
/// [`SOLO_MAX_USERS`]. With anonymous users, those of an average day
/// (D-322).
pub async fn read(q: &QueryEngine, project: &str, now: DateTime<Utc>) -> Result<Audience> {
    let secs = DAYS * 86_400;
    let since = (now - chrono::Duration::seconds(secs)).format("%Y-%m-%d");
    // 1 when people are counted once over all the days.
    let days = q.daily(project).await?.days(secs, 0);
    let sql = format!(
        "SELECT DISTINCT on_day(distinct_id, date) AS who FROM events \
         WHERE date >= '{since}' AND timestamp >= {} \
         AND NOT is_internal(distinct_id) AND {USER} LIMIT {}",
        before(now, secs),
        SOLO_MAX_USERS * days + 1
    );
    let users = i64::try_from(q.sql(project, &sql).await?.rows.len()).unwrap_or(i64::MAX);
    // More than that many a day is more, whatever the division leaves.
    Ok(Audience::of(
        users.div_euclid(days) + i64::from(users % days > 0),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_event::Event;
    use openlens_query::Limits;
    use openlens_storage::{FlushPolicy, Writer};

    /// A page view and an `$identify` of `user`, `days` days ago.
    fn seen(user: &str, days: i64) -> Vec<Event> {
        let ts = Utc::now() - chrono::Duration::days(days);
        let ev = |event: &str| Event {
            uuid: format!("{user}-{days}-{event}"),
            project: "p".into(),
            event: event.into(),
            distinct_id: user.into(),
            session_id: Some(format!("{user}-s{days}")),
            timestamp: ts,
            received_at: ts,
            url: None,
            path: Some("/".into()),
            feature: None,
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: None,
            flags: None,
            properties: "{}".into(),
        };
        vec![ev("$pageview"), ev("$identify")]
    }

    async fn audience_of(people: &[(&str, i64)]) -> Audience {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
        let all: Vec<Event> = people.iter().flat_map(|(u, d)| seen(u, *d)).collect();
        if !all.is_empty() {
            w.append(&all).unwrap();
            w.flush().unwrap();
        }
        let q = QueryEngine::new(dir.path(), Limits::default());
        read(&q, "p", Utc::now()).await.unwrap()
    }

    /// Solo up to 2 identified users over 30 days, normal from 3.
    #[tokio::test]
    async fn two_people_at_most_are_a_solo_audience() {
        assert_eq!(audience_of(&[]).await, Audience::Solo, "nobody yet");
        let gone = [("a", DAYS + 5)];
        assert_eq!(audience_of(&gone).await, Audience::Solo, "nobody lately");
        assert_eq!(audience_of(&[("a", 1)]).await, Audience::Solo);
        assert_eq!(audience_of(&[("a", 1), ("b", 3)]).await, Audience::Solo);
        assert_eq!(
            audience_of(&[("a", 1), ("b", 3), ("c", 5)]).await,
            Audience::Normal
        );
    }

    /// A third person counts only when seen in the last 30 days.
    #[tokio::test]
    async fn only_the_last_30_days_count() {
        let two = [("a", 1), ("b", 2)];
        let mut old = two.to_vec();
        old.push(("c", DAYS + 1));
        assert_eq!(audience_of(&old).await, Audience::Solo, "seen 31 days ago");
        let mut recent = two.to_vec();
        recent.push(("c", DAYS - 1));
        assert_eq!(audience_of(&recent).await, Audience::Normal, "29 days ago");
    }
}
