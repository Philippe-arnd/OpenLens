//! What changed in the use of each feature since the period before (#1312):
//! the share of the people who used it, the share of those who finished,
//! and the 95% range of each change. A change is *clear* when its range
//! leaves zero out: it says how sure the numbers are, and judges nothing.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDateTime};
use openlens_meta::Meta;
use openlens_query::Daily;

use super::*;
use crate::board_people::People;
use crate::board_success::SuccessRows;
use crate::board_window::Resolved;
use crate::inforce::{self, MapAt};
use crate::population::user_days;
use crate::ranges::Range;

/// How many of the newest map versions the store lists.
const VERSIONS: usize = 50;

/// The change of a share between two periods.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ShareChange {
    /// Now less before: 0.05 is five points more.
    pub by: f64,
    /// Its 95% range; none with anonymous users, whom no period counts once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
    /// The range leaves zero out; none without a range.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clear: Option<bool>,
}

impl ShareChange {
    /// From the share `before` to the share `now`, each a count and what it
    /// is out of; none when one of them is out of nothing. `once` says that
    /// each person is counted once.
    pub(crate) fn of(before: (i64, i64), now: (i64, i64), once: bool) -> Option<Self> {
        let by = share(now)? - share(before)?;
        let range = crate::ranges::change(before, now).filter(|_| once);
        Some(Self {
            by,
            range,
            clear: range.map(|r| r.low > 0.0 || r.high < 0.0),
        })
    }
}

/// `k` out of `n`, 0 to 1; none out of nothing.
fn share((k, n): (i64, i64)) -> Option<f64> {
    (n > 0).then(|| (k.clamp(0, n) as f64) / n as f64)
}

/// The use of a feature in the period before, and what changed since.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeatureBefore {
    /// [`FeatureUse::users`] in the period before.
    pub users_before: i64,
    /// [`FeatureUse::share`] in the period before.
    pub share_before: Option<f64>,
    /// [`FeatureUse::completed_users`] in the period before; none without a
    /// success event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_users_before: Option<i64>,
    /// [`FeatureUse::success_rate`] in the period before; none without a
    /// success event, or without anybody.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_before: Option<f64>,
    /// The change of the share of the people who used it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_change: Option<ShareChange>,
    /// The change of the share of its users who finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_change: Option<ShareChange>,
}

/// The features whose use changed the most, by their key, among the clear
/// changes of the share of people. None is an answer: nothing moved clearly.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FeatureMoves {
    /// The one that grew the most.
    pub grew: Option<String>,
    /// The one that fell the most.
    pub fell: Option<String>,
}

impl FeatureMoves {
    /// Of `features`; none when no feature has a period before.
    fn of(features: &[FeatureUse]) -> Option<Self> {
        if features.iter().all(|x| x.before.is_none()) {
            return None;
        }
        let clear = |up: bool| {
            features
                .iter()
                .filter_map(|x| {
                    let c = x.before.as_ref()?.share_change?;
                    (c.clear == Some(true) && (c.by > 0.0) == up).then_some((c.by.abs(), &x.key))
                })
                // The first of two equal ones, which is the most used.
                .reduce(|a, b| if b.0 > a.0 { b } else { a })
                .map(|(_, key)| key.clone())
        };
        Some(Self {
            grew: clear(true),
            fell: clear(false),
        })
    }
}

/// The query of the period before `w`: `kind` (`use` or `done`), `key` (a
/// feature, or a success event that passes `wanted`) and `n`, its people, or
/// with anonymous users its people of each day. None without a period before.
pub(crate) fn sql(
    f: &Filters,
    people: &People<'_>,
    success: (&SuccessRows<'_>, Option<&str>),
    w: &Resolved,
    daily: Daily,
) -> Result<Option<String>> {
    if !w.compared() {
        return Ok(None);
    }
    span_sql(f, people, success, w.previous, daily).map(Some)
}

/// [`sql`] over any `span`.
pub(crate) fn span_sql(
    f: &Filters,
    people: &People<'_>,
    success: (&SuccessRows<'_>, Option<&str>),
    span: Span,
    daily: Daily,
) -> Result<String> {
    // One row per person and feature, then counted: two `count(DISTINCT …)`
    // of a large app do not fit in memory (D-267).
    let day = if daily.on() { ", day" } else { "" };
    let mut sql = format!(
        "SELECT 'use' AS kind, feature AS key, count(*) AS n FROM \
         (SELECT feature, distinct_id{day} FROM {} WHERE feature IS NOT NULL AND {USER} \
          GROUP BY feature, distinct_id{day}) AS p GROUP BY feature",
        people.rows_in(f, span)?
    );
    if let (rows, Some(wanted)) = success {
        sql.push_str(&format!(
            " UNION ALL SELECT 'done' AS kind, event AS key, {} AS n FROM {} GROUP BY event",
            user_days("first_ts", ""),
            rows.rows_in(f, span, wanted)?
        ));
    }
    Ok(sql)
}

/// The people of the period before, read by [`sql`].
pub(crate) struct Before {
    used: HashMap<String, i64>,
    done: HashMap<String, i64>,
    /// The active people of the period, which the board reads elsewhere.
    pub(crate) active: i64,
    span: Span,
    daily: Daily,
}

impl Before {
    pub(crate) fn of(rows: &[Map<String, Value>], w: &Resolved, daily: Daily) -> Self {
        let kind = |kind: &str| {
            rows.iter()
                .filter(|r| text(r, "kind").as_deref() == Some(kind))
                .filter_map(|r| Some((text(r, "key")?, int(r, "n"))))
                .collect()
        };
        Self {
            used: kind("use"),
            done: kind("done"),
            active: 0,
            span: w.previous,
            daily,
        }
    }

    /// Whether the success event `event` came in the period before.
    pub(crate) fn came(&self, event: &str) -> bool {
        self.done.contains_key(event)
    }

    /// The period before of the feature `key`, whose success event is
    /// `success`. Now, `used` of the `active` people used it and `done` of
    /// these finished.
    pub(crate) fn feature(
        &self,
        key: &str,
        success: Option<&str>,
        (used, done, active): (i64, i64, i64),
    ) -> FeatureBefore {
        let of = |counts: &HashMap<String, i64>, key| counts.get(key).copied().unwrap_or(0);
        let once = !self.daily.on();
        let was = of(&self.used, key);
        // An event that two features share can be reached without this one.
        let finished = success.map(|event| of(&self.done, event).min(was));
        FeatureBefore {
            users_before: self.span.mean(self.daily, was),
            share_before: share((was, self.active)),
            completed_users_before: finished.map(|n| self.span.mean(self.daily, n)),
            finished_before: finished.and_then(|n| share((n, was))),
            share_change: ShareChange::of((was, self.active), (used, active), once),
            finished_change: finished
                .and_then(|n| ShareChange::of((n, was), (done.min(used), used), once)),
        }
    }
}

impl Board {
    /// Name the features that moved the most ([`FeatureMoves`]).
    pub(crate) fn name_moves(&mut self) {
        self.feature_moves = FeatureMoves::of(&self.features);
    }

    /// [`Self::mark_added`] with the stored versions of the map, read only
    /// when one was saved since this period started.
    pub fn read_map_changes(&mut self, meta: &Meta, project: &str) {
        let newest = meta
            .feature_map_versions(project)
            .ok()
            .and_then(|v| DateTime::parse_from_rfc3339(&v.first()?.created_at).ok());
        if let (Some(start), Some(saved)) = (self.starts(), newest)
            && saved > start
        {
            self.mark_added(&inforce::history(meta, project));
        }
    }

    /// When the period of the board starts; none without one.
    fn starts(&self) -> Option<DateTime<Utc>> {
        let since = &self.window.as_ref()?.since;
        let at = NaiveDateTime::parse_from_str(since, "%Y-%m-%d %H:%M").ok()?;
        Some(at.and_utc())
    }

    /// Take the period before away from the features that the map in force
    /// when this period started did not hold under their key, and say since
    /// when it does: their use did not start from nothing. `history` is the
    /// newest versions of the map, the newest first.
    pub fn mark_added(&mut self, history: &[MapAt]) {
        let Some(start) = self.starts() else {
            return;
        };
        let newer = history.iter().take_while(|v| v.saved > start).count();
        let (later, older) = history.split_at(newer);
        // Unchanged, or changed too often to know the map of that day.
        if later.is_empty() || (older.is_empty() && newer >= VERSIONS) {
            return;
        }
        let zone = self
            .filters
            .as_ref()
            .and_then(|f| board_range::zone(&f.tz).ok())
            .unwrap_or(chrono_tz::UTC);
        let holds = |v: &MapAt, key: &str| v.map.features.iter().any(|x| x.key == key);
        for x in self.features.iter_mut().filter(|x| x.before.is_some()) {
            if !x.declared || older.first().is_some_and(|v| holds(v, &x.key)) {
                continue;
            }
            // The first version that holds it.
            let Some(added) = later.iter().rev().find(|v| holds(v, &x.key)) else {
                continue;
            };
            x.before = None;
            x.no_before = Some(format!(
                "In the feature map under this key since {}.",
                added.saved.with_timezone(&zone).date_naive()
            ));
        }
        self.name_moves();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `now` of its people used `key`, against `before`, each out of all.
    fn moved(key: &str, before: (i64, i64), now: (i64, i64)) -> FeatureUse {
        FeatureUse {
            key: key.into(),
            name: None,
            uses: now.0,
            users: now.0,
            completed: 0,
            completed_users: 0,
            user_days: now.0,
            share: share(now),
            success_rate: None,
            success_unseen: false,
            success_of: now.0,
            declared: true,
            before: Some(FeatureBefore {
                share_change: ShareChange::of(before, now, true),
                ..FeatureBefore::default()
            }),
            no_before: None,
        }
    }

    #[test]
    fn a_change_is_clear_when_both_ends_have_the_same_sign() {
        for before in [0, 3, 20, 50, 99, 100] {
            for now in [0, 5, 20, 52, 90, 100] {
                let c = ShareChange::of((before, 100), (now, 100), true).unwrap();
                let r = c.range.unwrap();
                assert!(r.low <= c.by && c.by <= r.high, "{c:?}");
                assert_eq!(c.clear, Some(r.low * r.high > 0.0), "{c:?}");
                if before == now {
                    assert_eq!((c.by, c.clear), (0.0, Some(false)));
                }
            }
        }
        // Nobody to divide by, and people who cannot be counted once.
        assert!(ShareChange::of((0, 0), (3, 10), true).is_none());
        let daily = ShareChange::of((10, 100), (90, 100), false).unwrap();
        assert!(daily.range.is_none() && daily.clear.is_none());
    }

    #[test]
    fn only_a_clear_change_is_named() {
        let mut all = vec![
            moved("same", (50, 100), (50, 100)),
            // The largest, on too few people to be clear.
            moved("few", (1, 4), (3, 4)),
        ];
        let none = FeatureMoves::of(&all).unwrap();
        assert_eq!(none, FeatureMoves::default());
        all.extend([
            moved("up", (10, 100), (40, 100)),
            moved("up more", (10, 100), (60, 100)),
            moved("down", (60, 100), (20, 100)),
        ]);
        let some = FeatureMoves::of(&all).unwrap();
        assert_eq!(some.grew.as_deref(), Some("up more"));
        assert_eq!(some.fell.as_deref(), Some("down"));
        for x in &mut all {
            x.before = None;
        }
        assert!(FeatureMoves::of(&all).is_none());
    }

    fn at(version: i64, days_ago: i64, keys: &[&str]) -> MapAt {
        let features: String = keys
            .iter()
            .map(|k| format!("  - key: {k}\n    name: {k}\n    success: {k}_done\n"))
            .collect();
        let yaml = format!("version: 1\nfeatures:\n{features}");
        MapAt {
            version,
            saved: Utc::now() - Duration::days(days_ago),
            map: openlens_featuremap::parse(&yaml).map.unwrap(),
        }
    }

    /// `kept` and `added`, over a period that started 28 days ago.
    fn home() -> Board {
        let since = Utc::now() - Duration::days(28);
        let mut b = Board {
            window: Some(BoardWindow {
                since: since.format("%Y-%m-%d %H:%M").to_string(),
                ..BoardWindow::default()
            }),
            features: vec![
                moved("kept", (10, 100), (40, 100)),
                moved("added", (0, 100), (90, 100)),
            ],
            ..Board::default()
        };
        b.name_moves();
        b
    }

    #[test]
    fn a_feature_new_in_the_map_did_not_grow_from_nothing() {
        let grew = |b: &Board| b.feature_moves.clone().unwrap().grew;
        let mut b = home();
        assert_eq!(grew(&b).as_deref(), Some("added"));
        let (v1, v2) = (at(1, 90, &["kept"]), at(2, 5, &["kept", "added"]));
        let v3 = at(3, 2, &["kept", "added", "other"]);
        b.mark_added(&[v3, v2.clone(), v1.clone()]);
        assert_eq!(grew(&b).as_deref(), Some("kept"));
        let [kept, added] = &b.features[..] else {
            panic!("two features");
        };
        assert!(kept.before.is_some() && kept.no_before.is_none());
        assert!(added.before.is_none());
        let day = v2.saved.date_naive().to_string();
        let why = added.no_before.as_ref().unwrap();
        assert!(why.contains(&day), "the first version with it: {why}");
        let json = serde_json::to_value(added).unwrap();
        assert!(json.get("users_before").is_none(), "absent, not 0: {json}");

        // It was in the map all along, or nobody saved one since.
        for history in [vec![], vec![at(1, 40, &["kept", "added"]), v1]] {
            let mut b = home();
            b.mark_added(&history);
            assert_eq!(grew(&b).as_deref(), Some("added"));
        }
    }
}
