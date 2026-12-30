//! The churn rate of each day, and where people were last seen (D-375).
//!
//! One scan of `person_day` gives the rate of 56 days: the last 28 that are
//! over, and the 28 before them. A day that is over does not change, so the
//! scan runs once a day, behind the pages, and its numbers are kept
//! ([`count_days`]). A page never waits for them: until they are there, they
//! are [`State::BeingCounted`]. A filter asks for a scan of its own, which is
//! kept as long.
//!
//! The rate of a day is that of [`super::line`], had it been read that day:
//! of the people active at the start of the last churn window, the share
//! without an interaction since, or who cancelled. Somebody who comes back
//! is not gone from that day on, and the days before do not change.
//!
//! The days are those of UTC. Only people measured in detail are counted
//! (D-322).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration as Time;

use chrono::{DateTime, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::{QueryEngine, STORED_PERSON_DAY};

use super::*;
use crate::board_detail::role_of;
use crate::population::only_followed;
use crate::ranges::Range;
use crate::spans::{self, ActiveDays, MOST};
use crate::weeks::micros;
use crate::{Filters, Result, Span, Window, board_people, source};

/// Days in a period: four whole weeks, as on Home.
const PERIOD: i64 = 28;
/// Whole days that the scan reads, the last one yesterday.
const BACK: i64 = 168;
/// The longest churn window that leaves two periods in [`BACK`]: the first
/// day of the earlier one looks back twice that long.
const BOTH: i64 = (BACK - 2 * PERIOD) / 2;
/// The same for one period.
const ONE: i64 = (BACK - PERIOD) / 2;
/// Places listed at most, those that most people left from first.
const PLACES: usize = 3;
/// For how long the numbers are kept. Their key holds the day, so this only
/// lets go of them; a day longer, for the hour after midnight UTC.
pub(super) const KEPT: Time = Time::from_secs(2 * 86_400);
/// The name they are kept under.
const NAME: &str = "churn days";
/// How a feature that is on no map, nor sent, is called.
const OUTSIDE: &str = "Outside the features";
/// Seconds in a day.
const DAY: i64 = 86_400;

/// Whether the numbers of [`Daily`] are there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// They are.
    Counted,
    /// Not yet: the server counts them in the background.
    #[default]
    BeingCounted,
    /// Nobody has been here for twice the churn window yet.
    TooYoung,
    /// The churn window is too long for the days read.
    WindowTooLong,
}

/// The churn rate of one day.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ChurnDay {
    /// The day (UTC), `YYYY-MM-DD`.
    pub day: String,
    /// People active at the start of the churn window that ends that day.
    pub active_at_start: i64,
    /// Of them, gone by the end of that day.
    pub churned: i64,
    /// `churned` ÷ `active_at_start`; none when nobody was, and on a day too
    /// early for a rate.
    pub churn_rate: Option<f64>,
    /// Its 95% range.
    pub churn_rate_range: Option<Range>,
}

/// Where people used the app last: a feature of the map, or outside them.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LastPlace {
    /// The feature's key; none outside the features.
    pub feature: Option<String>,
    /// Its name on the map, else its key.
    pub name: String,
    /// People who left and were last seen there.
    pub people: i64,
    /// Their share of all who left.
    pub share: f64,
    /// The share of those who stayed whose last place it is; none when
    /// nobody stayed.
    pub share_stayed: Option<f64>,
}

/// The churn rate of each day, and the last places as of the last day.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Daily {
    /// Whether they are there, or why not.
    pub state: State,
    /// The last 28 days that are over, the oldest first. The rate now is
    /// that of the last one.
    pub days: Vec<ChurnDay>,
    /// The 28 days before them: the rate before is that of the last one.
    /// Empty when they cannot be counted.
    pub before: Vec<ChurnDay>,
    /// Why `before` is empty, when `days` is not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_missing: Option<State>,
    /// When it is too young: the first day that can have a rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_day: Option<String>,
    /// Where most of those who left were last seen, at most three.
    pub places: Vec<LastPlace>,
    /// Some people are measured anonymously and are in none of these
    /// numbers.
    pub in_detail_only: bool,
}

/// What the scan counts, person after person.
#[derive(Debug, Default)]
struct Counts {
    /// Per day, yesterday first: active at the start, and of them gone.
    days: Vec<(i64, i64)>,
    /// How many days before yesterday the first interaction was.
    oldest: Option<i64>,
    /// Per last place, those who left and those who stayed.
    places: HashMap<Option<String>, (i64, i64)>,
    /// There are more than [`MOST`] places: none is kept.
    too_many: bool,
}

impl Counts {
    /// Count someone active on the days before yesterday that `active` holds
    /// (0 is yesterday), who `cancelled` that many days before it, and was
    /// last seen at `place`, for the churn window `c`.
    fn add(
        &mut self,
        active: impl Fn(i64) -> bool,
        cancelled: [Option<i64>; 2],
        place: Option<&str>,
        c: i64,
    ) {
        // How many active days there are before each place of the list.
        let mut until = Vec::with_capacity(BACK as usize + 1);
        let (mut seen, mut oldest) = (0_i64, None);
        for ago in 0..BACK {
            until.push(seen);
            if active(ago) {
                seen += 1;
                oldest = Some(ago);
            }
        }
        until.push(seen);
        if oldest.is_none() {
            return;
        }
        self.oldest = self.oldest.max(oldest);
        let before = |ago: i64| {
            let at = usize::try_from(ago.clamp(0, BACK)).unwrap_or(0);
            until.get(at).copied().unwrap_or(seen)
        };
        let any = |from: i64, to: i64| before(to + 1) > before(from);
        let far = WHOLE_DAYS.max(2 * c);
        self.days.resize(2 * PERIOD as usize, (0, 0));
        let mut today = None;
        for (ago, day) in (0..).zip(self.days.iter_mut()) {
            if !any(ago, ago + 2 * c) || !any(ago + c + 1, ago + far) {
                continue;
            }
            let left = |x: &i64| (ago..=ago + WHOLE_DAYS).contains(x);
            let gone = !any(ago, ago + c) || cancelled.iter().flatten().any(left);
            day.0 += 1;
            day.1 += i64::from(gone);
            if ago == 0 {
                today = Some(gone);
            }
        }
        if let Some(gone) = today {
            self.last_seen(place, gone);
        }
    }

    fn last_seen(&mut self, place: Option<&str>, gone: bool) {
        if self.too_many {
            return;
        }
        let of = self.places.entry(place.map(str::to_owned)).or_default();
        if gone {
            of.0 += 1;
        } else {
            of.1 += 1;
        }
        if self.places.len() > MOST {
            self.too_many = true;
            self.places = HashMap::new();
        }
    }

    /// The numbers, for days that end `yesterday` and the churn window `c`.
    fn told(self, yesterday: NaiveDate, c: i64) -> Daily {
        let day = |ago: i64| (yesterday - Duration::days(ago)).to_string();
        // How many days before yesterday have a rate.
        let known = self.oldest.map_or(-1, |oldest| oldest - 2 * c);
        if known < 0 {
            return Daily {
                state: State::TooYoung,
                first_day: self.oldest.map(|oldest| day(oldest - 2 * c)),
                ..Daily::default()
            };
        }
        let rate = |ago: i64| {
            let (active, churned) = usize::try_from(ago)
                .ok()
                .and_then(|i| self.days.get(i))
                .copied()
                .filter(|_| ago <= known)
                .unwrap_or_default();
            ChurnDay {
                day: day(ago),
                active_at_start: active,
                churned,
                churn_rate: (active > 0).then_some(churned as f64 / active as f64),
                churn_rate_range: Range::of(churned, active),
            }
        };
        let before_missing = if c > BOTH {
            Some(State::WindowTooLong)
        } else {
            (known < PERIOD).then_some(State::TooYoung)
        };
        Daily {
            state: State::Counted,
            days: (0..PERIOD).rev().map(rate).collect(),
            before: (PERIOD..2 * PERIOD)
                .rev()
                .filter(|_| before_missing.is_none())
                .map(rate)
                .collect(),
            before_missing,
            first_day: None,
            places: places(self.places),
            in_detail_only: false,
        }
    }
}

/// The [`PLACES`] that most people left from. The shares are made of all of
/// them.
fn places(of: HashMap<Option<String>, (i64, i64)>) -> Vec<LastPlace> {
    let (left, stayed) = of
        .values()
        .fold((0, 0), |all, of| (all.0 + of.0, all.1 + of.1));
    let mut out: Vec<LastPlace> = of
        .into_iter()
        .filter(|(_, (people, _))| *people > 0)
        .map(|(feature, (people, others))| LastPlace {
            name: feature.clone().unwrap_or_else(|| OUTSIDE.to_owned()),
            feature,
            people,
            share: people as f64 / left as f64,
            share_stayed: (stayed > 0).then_some(others as f64 / stayed as f64),
        })
        .collect();
    out.sort_by(|a, b| {
        b.people
            .cmp(&a.people)
            .then_with(|| a.feature.cmp(&b.feature))
    });
    out.truncate(PLACES);
    out
}

/// What the numbers of one reader depend on.
pub(super) struct Ask {
    /// The filters, without the window and the zone, which change nothing.
    filters: Filters,
    /// The churn window.
    c: i64,
    /// The map's `churn_event`.
    cancel: Option<String>,
    /// The rest of the key they are kept under.
    who: String,
}

impl Ask {
    pub(super) fn of(map: Option<&FeatureMap>, f: &Filters, anyone: bool) -> Self {
        let filters = Filters {
            window: Window::Fixed,
            tz: "UTC".to_owned(),
            ..f.clone()
        };
        let c = map.map_or(14, |m| i64::from(m.churn_days()));
        let cancel = map.and_then(|m| m.churn_event.clone());
        // The name of the role's function says which rules it applies.
        let role = f.role.as_ref().map(|_| role_of(map));
        let who = format!("{filters:?} {role:?} {c} {cancel:?} {anyone}");
        Self {
            filters,
            c,
            cancel,
            who,
        }
    }

    /// The key on the UTC day `today`.
    pub(super) fn key(&self, today: NaiveDate) -> String {
        format!("{today} {}", self.who)
    }

    /// Whether the server counts them ahead: those of Home without a filter.
    pub(super) fn ahead(&self) -> bool {
        let Filters {
            environment,
            role,
            release,
            internal,
            ..
        } = &self.filters;
        *environment == openlens_event::DEFAULT_ENVIRONMENT
            && role.is_none()
            && release.is_none()
            && !internal
    }

    /// The numbers, kept until the day after.
    async fn count(
        &self,
        q: &QueryEngine,
        project: &str,
        map: Option<&FeatureMap>,
    ) -> Result<Arc<Daily>> {
        let now = Utc::now();
        let scan = Box::pin(async {
            let daily = scan(q, project, map, self, now).await?;
            Ok::<_, crate::EngineError>(Arc::new(daily))
        });
        if !q.keeps_long() {
            return scan.await;
        }
        let key = self.key(now.date_naive());
        let kept = q.kept().get(project, NAME, key, |_| KEPT, scan).await?;
        Ok(kept.value)
    }

    /// Those that are kept already, of today or else of the day before.
    fn kept(&self, q: &QueryEngine, project: &str, today: NaiveDate) -> Option<Arc<Daily>> {
        [today, today - Duration::days(1)]
            .into_iter()
            .find_map(|day| q.kept().peek::<Arc<Daily>>(project, NAME, self.key(day)))
            .map(|kept| kept.value)
    }
}

/// Read the days of `project` and count them, at `now`.
async fn scan(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    ask: &Ask,
    now: DateTime<Utc>,
) -> Result<Daily> {
    let (c, f) = (ask.c, &ask.filters);
    let in_detail_only = q.daily(project).await?.on();
    if c > ONE {
        return Ok(Daily {
            state: State::WindowTooLong,
            in_detail_only,
            ..Daily::default()
        });
    }
    let q = &q.with_params(&f.params()?);
    let sql = scan_sql(q, project, map, ask, now).await?;
    let today = spans::day_of(now);
    let counts: Counts = q
        .fold(project, &sql, move |counts: &mut Counts, row| {
            if row.int(0) != Some(1) {
                return;
            }
            // Yesterday is the bit 2.
            let days = ActiveDays::read(row, 4);
            let cancelled = [2, 3].map(|i| row.int(i).map(|t| today - 1 - t.div_euclid(MICROS)));
            let place = row.text(1).and_then(|p| Some(p.split_once('=')?.1));
            counts.add(|ago| days.has(ago + 2), cancelled, place, c);
        })
        .await?;
    Ok(Daily {
        in_detail_only,
        ..counts.told(now.date_naive() - Duration::days(1), c)
    })
}

/// Microseconds in a day.
const MICROS: i64 = 86_400_000_000;

/// The query of [`scan`]: one row per person, with whether they count, their
/// last place, when they first and last cancelled, and their days as bits
/// ([`ActiveDays`]).
///
/// The last place is that of the row of `person_day` with the latest
/// interaction: an error or a measure sent later is no visit. It is made as
/// one text, the time then the feature: the largest one is the latest, and
/// nothing has to be held but that text for each person. All the times have
/// 16 digits.
///
/// A closed day comes from `person_day` whatever the map it was rolled up
/// with (D-328), so a change of the map has no day read from its events. A
/// day made with the map before names its features until the next count.
async fn scan_sql(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    ask: &Ask,
    now: DateTime<Utc>,
) -> Result<String> {
    let all = spans::everyone(&ask.filters);
    let (src, role) = (source(map), role_of(map));
    let daily = q.daily(project).await?;
    // Whole days up to midnight. One second more, so that the day the span
    // starts in is the one before the first that matters: a day that a span
    // starts in is read from its events.
    let now = DateTime::from_timestamp(now.timestamp(), 0).unwrap_or(now);
    let end = now.timestamp().rem_euclid(DAY);
    let span = Span {
        start: end + BACK * DAY + 1,
        end,
    };
    let (rolled, _) = board_people::days_of_any_map(q, project, now, BACK + 2).await?;
    let (skip, rolled) = board_people::split_span(&rolled, now, span, &all, &role);
    let today = spans::day_of(now);
    let words = spans::words_for(BACK + 1);
    let each = |make: &dyn Fn(usize) -> String| {
        let columns: Vec<String> = (0..words).map(make).collect();
        columns.join(", ")
    };
    let names = each(&|i| format!("w{i}"));
    let marks = format!(
        "{}, max(CAST(t AS VARCHAR) || \
         CASE WHEN feature IS NULL THEN '' ELSE '=' || feature END) AS place",
        spans::days_sql(today, words)
    );
    let none = "CAST(NULL AS BIGINT) AS c0, CAST(NULL AS BIGINT) AS c1";
    let ts = micros("timestamp");
    let w = all.clause_span(span, now)?;
    let followed = only_followed(daily, "distinct_id");
    let mut rows = format!(
        "SELECT distinct_id, {marks}, {none} FROM \
         (SELECT distinct_id, feature, max(CASE WHEN {INTERACTION} THEN {ts} END) AS t \
          FROM {src} WHERE {w}{skip}{followed} \
          GROUP BY distinct_id, release, role, feature, date) AS e GROUP BY distinct_id"
    );
    if let Some(w) = rolled {
        rows.push_str(&format!(
            " UNION ALL SELECT person_of(person) AS distinct_id, {names}, place, {none} FROM \
             (SELECT person, {marks} FROM \
              (SELECT person, feature, {t} AS t FROM {STORED_PERSON_DAY} \
               WHERE {w}{followed}) AS r GROUP BY person) AS g",
            t = micros("last_interaction_ts"),
            followed = only_followed(daily, "person_of(person)"),
        ));
    }
    if let Some(event) = &ask.cancel {
        // A narrow scan of the one event, whatever the day.
        rows.push_str(&format!(
            " UNION ALL SELECT distinct_id, {nulls}, CAST(NULL AS VARCHAR) AS place, \
             min({ts}) AS c0, max({ts}) AS c1 FROM {src} \
             WHERE {w} AND event = {event}{followed} GROUP BY distinct_id",
            nulls = each(&|i| format!("CAST(NULL AS BIGINT) AS w{i}")),
            event = crate::lit(event)?,
        ));
    }
    Ok(format!(
        "SELECT {counts} AS counts, place, c0, c1, {names} FROM \
         (SELECT distinct_id, {merged}, max(place) AS place, min(c0) AS c0, max(c1) AS c1 \
          FROM ({rows}) AS d GROUP BY distinct_id) AS u",
        counts = spans::counts(&ask.filters, "distinct_id"),
        merged = each(&|i| format!("bit_or(w{i}) AS w{i}")),
    ))
}

/// Count the days of `project` for Home, unless they are kept already:
/// whether it did. The server calls it once its daily tables are made, so a
/// new day, a start or an erasure is counted once and no page does it.
///
/// # Errors
/// A failed query.
pub async fn count_days(q: &QueryEngine, project: &str, map: Option<&FeatureMap>) -> Result<bool> {
    let anyone = crate::any_person(q, project).await?;
    let ask = Ask::of(map, &Filters::default(), anyone);
    let key = ask.key(Utc::now().date_naive());
    if q.kept().peek::<Arc<Daily>>(project, NAME, key).is_some() {
        return Ok(false);
    }
    ask.count(q, project, map).await?;
    Ok(true)
}

/// The days for `f`: the kept ones, or that they are being counted when the
/// server counts them ahead ([`Ask::ahead`]) and nobody waits (`wait`). Any
/// other filter is counted now.
pub(crate) async fn days(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    (anyone, wait): (bool, bool),
) -> Result<Daily> {
    let ask = Ask::of(map, f, anyone);
    let kept = ask.kept(q, project, Utc::now().date_naive());
    let mut daily = match kept {
        Some(daily) => (*daily).clone(),
        None if q.keeps_long() && ask.ahead() && !wait => Daily {
            in_detail_only: q.daily(project).await?.on(),
            ..Daily::default()
        },
        None => (*ask.count(q, project, map).await?).clone(),
    };
    for place in &mut daily.places {
        let named = map
            .into_iter()
            .flat_map(|m| &m.features)
            .find(|x| Some(&x.key) == place.feature.as_ref());
        if let Some(named) = named {
            place.name.clone_from(&named.name);
        }
    }
    Ok(daily)
}

/// The board's [`ChurnLine`] with its days.
pub(crate) async fn with_days(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    r: &Reads<'_>,
) -> Result<ChurnLine> {
    let (line, daily) = futures::try_join!(
        line(q, project, map, f, r),
        days(q, project, map, f, (r.anyone, false)),
    )?;
    Ok(ChurnLine {
        daily: Some(daily),
        ..line
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const YESTERDAY: NaiveDate = NaiveDate::from_ymd_opt(2026, 3, 31).unwrap();

    /// People active that many days before yesterday, and when they
    /// cancelled, each last seen where they say.
    fn told(people: &[(&[i64], Option<i64>, Option<&str>)], c: i64) -> Daily {
        let mut counts = Counts::default();
        for (active, cancelled, place) in people {
            counts.add(|ago| active.contains(&ago), [*cancelled, None], *place, c);
        }
        counts.told(YESTERDAY, c)
    }

    fn on(d: &Daily, ago: i64) -> (i64, i64) {
        let day = (YESTERDAY - Duration::days(ago)).to_string();
        let all = d.before.iter().chain(&d.days);
        let day = all.into_iter().find(|x| x.day == day).unwrap();
        (day.active_at_start, day.churned)
    }

    /// Gone after the churn window, and no more from the day they are back:
    /// the days between stay as they were.
    #[test]
    fn somebody_who_comes_back_leaves_the_days_before_as_they_were() {
        let old: &[i64] = &[160, 100, 50, 40];
        let d = told(&[(old, None, None)], 14);
        // 14 days after the last visit they are still there, then gone,
        // until they were not active in the window before either.
        assert_eq!(
            [26, 25, 13].map(|ago| on(&d, ago)),
            [(1, 0), (1, 1), (1, 1)]
        );
        assert_eq!([12, 11].map(|ago| on(&d, ago)), [(1, 1), (0, 0)]);
        let back: &[i64] = &[160, 100, 50, 40, 20];
        let back = told(&[(back, None, None)], 14);
        assert_eq!(
            [25, 21, 20].map(|ago| on(&back, ago)),
            [(1, 1), (1, 1), (1, 0)]
        );
        assert_eq!(back.before, d.before);
        // The first day of the period is 27 days before yesterday.
        assert_eq!((d.days.len(), d.before.len()), (28, 28));
        assert_eq!(d.days.last().unwrap().day, YESTERDAY.to_string());
    }

    /// Who cancels is gone from that day, though they were just there.
    #[test]
    fn who_cancels_is_gone_from_that_day_and_not_before() {
        let active: Vec<i64> = (0..100).step_by(5).collect();
        let d = told(&[(&active, Some(10), None)], 14);
        assert_eq!([11, 10, 0].map(|ago| on(&d, ago)), [(1, 0), (1, 1), (1, 1)]);
    }

    /// A rate needs twice the churn window. The answer says the first day
    /// that can have one, or why there is no period before.
    #[test]
    fn days_that_cannot_have_a_rate_have_none() {
        let since = |oldest: i64, c| {
            let active: Vec<i64> = (0..=oldest).collect();
            told(&[(&active, None, None)], c)
        };
        let young = since(10, 14);
        assert_eq!((young.state, young.days.len()), (State::TooYoung, 0));
        let first = YESTERDAY + Duration::days(18);
        assert_eq!(young.first_day, Some(first.to_string()));
        let some = since(33, 14);
        assert_eq!(some.before_missing, Some(State::TooYoung));
        let rates = some.days.iter().filter(|d| d.churn_rate.is_some()).count();
        assert_eq!(rates, 6, "from the first day that can have one");
        let whole = since(BACK - 1, BOTH);
        assert_eq!((whole.before.len(), whole.before_missing), (28, None));
        assert!(whole.before[0].churn_rate.is_some());
        let long = since(BACK - 1, BOTH + 1);
        assert_eq!(long.before_missing, Some(State::WindowTooLong));
        assert!(long.before.is_empty() && long.days[0].churn_rate.is_some());
        assert_eq!(told(&[], 14).first_day, None, "nobody came yet");
    }

    /// The shares are those of everybody who left, not of the places listed.
    #[test]
    fn the_shares_of_the_places_are_made_before_the_list_is_cut() {
        let (left, stayed): (&[i64], &[i64]) = (&[60, 20], &[60, 20, 1]);
        let mut people = vec![(left, None, None); 5];
        for (place, n) in [("a", 4), ("b", 3), ("c", 2), ("d", 1)] {
            people.extend(vec![(left, None, Some(place)); n]);
        }
        people.extend([(stayed, None, Some("a")), (stayed, None, Some("z"))]);
        let d = told(&people, 14);
        let named: Vec<_> = d.places.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(named, [OUTSIDE, "a", "b"]);
        let shares: f64 = d.places.iter().map(|p| p.share).sum();
        assert!((shares - 12.0 / 15.0).abs() < 1e-9, "{:?}", d.places);
        assert_eq!(d.places[1].share_stayed, Some(0.5));
        assert_eq!(on(&d, 0), (17, 15));
    }
}
