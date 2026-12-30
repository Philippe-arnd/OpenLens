//! Whom a number of people counts, in a project whose users may be measured
//! anonymously (#1234, D-322). Somebody anonymous has another id every UTC
//! day, so there are three kinds of numbers:
//!
//! - of one day: everybody who signed in, in detail or anonymously
//!   ([`crate::USER`]);
//! - of several days: the average of the days, for the same people
//!   ([`people_over`], [`users_over`]);
//! - that follow people from one day to another: only those measured in
//!   detail ([`FOLLOWED`]).
//!
//! What is read says so with [`Population`], in the same words on the pages,
//! in the API and in the agent tools. A project that holds nobody anonymous
//! ([`anonymous_left`]) keeps its queries and its numbers: each person counts
//! once over the whole time, and there is no [`Population`].

use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use openlens_event::daily_id;
use openlens_query::{Daily, QueryEngine};
use serde::Serialize;

use crate::accounts::MIN_USERS;
use crate::digest::Digest;
use crate::{
    Board, Filters, NOT_SERVER, Result, Span, USER, Window, board_people, goals, int, source,
};

/// Whether `distinct_id` is a user known from one day to the next: what the
/// numbers that follow people count ([`crate::USER`] counts for a day).
pub(crate) const FOLLOWED: &str = "is_followed(distinct_id)";

/// How many people the rows hold, for a number over `span`: each one once,
/// or, with anonymous users, the average of the days. `day` is the time or
/// the UTC day of a row. The rows are filtered on [`USER`].
pub(crate) fn people_over(day: &str, span: Span) -> String {
    per_day(&people_days(day), span)
}

/// [`people_over`] before the average: with anonymous users, each person
/// once a day. The share of two of them is the share of the averages, with
/// nothing rounded.
pub(crate) fn people_days(day: &str) -> String {
    format!("count(DISTINCT on_day(distinct_id, {day}))")
}

/// [`people_over`], beside events, sessions or visitors that are counted on
/// all traffic: the rows are not filtered.
pub(crate) fn users_over(day: &str, span: Span) -> String {
    per_day(&user_days(day, ""), span)
}

/// [`users_over`] before the average, of the rows that `only` keeps: a
/// condition, or nothing for every row.
pub(crate) fn user_days(day: &str, only: &str) -> String {
    let and = if only.is_empty() { "" } else { " AND " };
    format!("count(DISTINCT CASE WHEN {USER}{and}{only} THEN on_day(distinct_id, {day}) END)")
}

/// [`people_over`] for all visitors, users or not, in rows that also hold
/// the server's events.
pub(crate) fn visitors_over(day: &str, span: Span) -> String {
    all_per_day(
        &format!("count(DISTINCT CASE WHEN {NOT_SERVER} THEN on_day(distinct_id, {day}) END)"),
        span,
    )
}

/// The key of a person over minutes, which can hold midnight UTC: `on_day`
/// for one same day, so somebody whose id lasts counts once. A visitor who
/// signs in is still one person.
pub(crate) const ONE_DAY: &str = "on_day(distinct_id, DATE '1970-01-01')";

/// The average over the days of `span` of `n`, people counted once a day.
pub(crate) fn per_day(n: &str, span: Span) -> String {
    format!("per_day({n}, {}, {})", span.start, span.end)
}

/// [`per_day`] over every day from the time `first` to the time `last`, both
/// read by the query.
pub(crate) fn per_day_between(n: &str, first: &str, last: &str) -> String {
    format!("per_day_between({n}, {first}, {last})")
}

/// [`per_day`] of everybody who came, users or not: visitors came before the
/// first user did, so these days count too.
pub(crate) fn all_per_day(n: &str, span: Span) -> String {
    format!("all_per_day({n}, {}, {})", span.start, span.end)
}

/// [`per_day_between`] of everybody who came, as [`all_per_day`].
pub(crate) fn all_per_day_between(n: &str, first: &str, last: &str) -> String {
    format!("all_per_day_between({n}, {first}, {last})")
}

/// The users of a day, from rows with their UTC `day` and `distinct_id`: the
/// fuller of today and yesterday. The last 24 hours hold parts of two days,
/// and count somebody anonymous once in each.
pub(crate) fn users_of_a_day(who: &str, now: DateTime<Utc>) -> String {
    let on = |d: chrono::NaiveDate| {
        format!("count(DISTINCT CASE WHEN {who} AND day = '{d}' THEN distinct_id END)")
    };
    let today = now.date_naive();
    let yesterday = today.pred_opt().unwrap_or(today);
    format!("greatest({}, {})", on(today), on(yesterday))
}

/// The condition, after an `AND`, that a `distinct_id` lasts for more than a
/// day, for lists of people and visitors to find again: nothing unless the
/// project has anonymous users.
pub(crate) fn lasting(daily: Daily) -> String {
    if !daily.on() {
        return String::new();
    }
    format!(
        " AND ({FOLLOWED} OR NOT (starts_with(distinct_id, '{}') OR starts_with(distinct_id, '{}')))",
        daily_id::VISITOR,
        daily_id::USER
    )
}

/// The condition, after an `AND`, that `person` is one of [`FOLLOWED`], for
/// rows that are grouped by person before that is asked: nothing unless the
/// project has anonymous users. With them, most ids can be of one day, and
/// each would take a group.
pub(crate) fn only_followed(daily: Daily, person: &str) -> String {
    if daily.on() {
        format!(" AND is_followed({person})")
    } else {
        String::new()
    }
}

impl Span {
    /// `n` people counted once a day over this span, as a number of people.
    pub(crate) fn mean(self, daily: Daily, n: i64) -> i64 {
        daily.mean(n, self.start, self.end)
    }

    /// The same average before it is rounded to whole people. A change, a
    /// difference and a sum are made from it, never from [`Self::mean`].
    pub(crate) fn average(self, daily: Daily, n: i64) -> f64 {
        n as f64 / daily.days(self.start, self.end) as f64
    }
}

/// The relative change from `before` to `now`, each a span and its people
/// counted once a day, made from the averages before they are rounded: 10
/// people a week then 11 are 1.43 and 1.57 a day, 10% more and not 1 against
/// 2. None with nobody before, and without anonymous users: those numbers are
/// not rounded.
pub(crate) fn change(daily: Daily, now: (Span, i64), before: (Span, i64)) -> Option<f64> {
    if !daily.on() || before.1 <= 0 {
        return None;
    }
    let was = before.0.average(daily, before.1);
    Some((now.0.average(daily, now.1) - was) / was)
}

impl Filters {
    /// These filters, with the days of UTC when somebody is measured
    /// anonymously: their id changes at midnight UTC, and a day of another
    /// zone would count them twice.
    pub(crate) fn on_days_of(&self, daily: Daily) -> Self {
        let mut f = self.clone();
        if daily.on() {
            f.take_utc_days(Utc::now());
        }
        f
    }

    /// Take the days of UTC at `now`. A date range that ends on the reader's
    /// today ends on that of UTC, which can be the day before or after.
    fn take_utc_days(&mut self, now: DateTime<Utc>) {
        let today = now.date_naive();
        if let Window::Range { from, to } = &mut self.window
            && *from <= *to
            && let Ok(zone) = crate::board_range::zone(&self.tz)
            && *to == now.with_timezone(&zone).date_naive()
        {
            (*from, *to) = ((*from).min(today), today);
        }
        "UTC".clone_into(&mut self.tz);
    }
}

/// A sum of averages as a number of people to show: rounded once, and at
/// least 1 when somebody came.
#[must_use]
pub fn whole(people: f64) -> i64 {
    if people > 0.0 {
        (people.round() as i64).max(1)
    } else {
        0
    }
}

/// Days the share of [`Population`] is read over.
const DAYS: i64 = 30;

/// Whom the numbers of people of a project with anonymous users stand for:
/// the `population` of an answer, and the note of a page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Population {
    /// People measured in detail over the last 30 days: whom the numbers
    /// that follow people count. None when they could not be read.
    pub people: Option<i64>,
    /// Their share of the users of a day, over the same days (0 to 1); none
    /// without a user.
    pub share_of_daily_users: Option<f64>,
    /// What to know before reading, in words.
    pub note: String,
}

impl Population {
    fn new(people: Option<i64>, days: i64, all_days: i64) -> Self {
        let share = (all_days > 0).then_some(days as f64 / all_days as f64);
        let who = match people {
            None => "the people who share detailed usage".to_owned(),
            Some(0) => "nobody yet: everyone is measured anonymously".to_owned(),
            Some(n) => {
                let of = share.map_or_else(String::new, |s| {
                    format!(", {} of the users of a day", percent(s))
                });
                let who = if n == 1 {
                    "the 1 person who shares detailed usage".to_owned()
                } else {
                    format!("the {n} people who share detailed usage")
                };
                format!("{who}{of}. They chose to, so they do not stand for everyone")
            }
        };
        Self {
            people,
            share_of_daily_users: share,
            note: format!(
                "{A_DAY} Numbers that \
                 follow people from one day to another (known, returning and new users, \
                 stickiness, active days, retention, churn, growth, lifecycle, rhythm, accounts, \
                 cohorts, adoption ladder, payers, revenue per user) are based on {who}."
            ),
        }
    }

    /// Whether the numbers that come from the people measured in detail
    /// alone would tell about them on a share link: fewer than
    /// [`MIN_USERS`], as for the accounts, or nobody can say how many.
    #[must_use]
    pub fn few(&self) -> bool {
        self.people.is_none_or(|n| n < MIN_USERS)
    }

    /// Say that a share link leaves these numbers out, and why.
    fn left_out(&mut self) {
        let why = if self.people.is_some() {
            format!("Fewer than {MIN_USERS} people share detailed usage")
        } else {
            "How many people share detailed usage could not be read".to_owned()
        };
        self.note = format!(
            "{A_DAY} {why}, so this shared page leaves out the numbers that come from them \
             alone: known users, roles, plans, accounts, churn, growth, lifecycle, signup rates, \
             recorded sessions, how people feel, and the goals on these."
        );
    }
}

/// What a number of people is, with anonymous users: how a note starts.
const A_DAY: &str = "Some users are measured anonymously, with a new id every day. A number of \
                     people over several days is the average of its days (UTC), rounded to whole \
                     people; shares and changes are worked out before the rounding.";

impl Board {
    /// What a share link leaves out when [`Population::few`]. The page then
    /// shows neither the churn rate nor the signup rates of the channels.
    pub(crate) fn share_people(&mut self) {
        let Some(p) = self.population.as_mut().filter(|p| p.few()) else {
            return;
        };
        p.left_out();
        self.users.known = 0;
        self.roles.clear();
        self.plans = None;
        self.accounts = None;
        self.churn = None;
        self.lifecycle = None;
        self.frictions = None;
        self.mood = None;
        for row in self.visitors.iter_mut().flat_map(|v| &mut v.channels) {
            row.signed_up = 0;
            row.signup_rate = None;
        }
        self.goal_standings.retain(|g| !goals::of_people(&g.label));
        let d = &mut self.in_flight;
        let all = d.goals.len();
        d.goals.retain(|g| !goals::of_people(&g.label));
        // Not shown, and still counted.
        d.more_goals += all - d.goals.len();
    }
}

impl Digest {
    /// What a share link leaves out when [`Population::few`].
    pub(crate) fn share_people(&mut self) {
        let Some(p) = self.population.as_mut().filter(|p| p.few()) else {
            return;
        };
        p.left_out();
        self.accounts = None;
        self.use_shape = None;
        self.frictions.clear();
        self.mood = None;
        self.goals.retain(|(line, _)| !goals::of_people(line));
        self.measures.retain(|m| !goals::of_people(&m.name));
    }
}

/// A share in words: whole percents, and never 0 % for somebody.
fn percent(share: f64) -> String {
    if share > 0.0 && share < 0.01 {
        "less than 1%".to_owned()
    } else {
        format!("{:.0}%", share * 100.0)
    }
}

/// Whom the numbers of `project` stand for in `environment`; none for a
/// project that holds nobody anonymous (D-323), which reads nothing. It
/// reads the daily tables, and the events of the days still open; when it
/// cannot, the words come without the numbers.
pub async fn of(q: &QueryEngine, project: &str, environment: &str) -> Option<Population> {
    if !q.daily(project).await.is_ok_and(Daily::on) {
        return None;
    }
    let read = Box::pin(read(q, project, environment));
    let got = if q.keeps_long() {
        let keep = |took| crate::long::keep(took).max(SHARED);
        let key = environment.to_owned();
        let kept = q.kept().get(project, "population", key, keep, read).await;
        kept.map(|k| k.value)
    } else {
        read.await
    };
    Some(got.unwrap_or_else(|_| Population::new(None, 0, 0)))
}

/// The days over which OpenLens counts people by itself, at most: the 16
/// weeks of a goal's trend. Only a date range that somebody asks for is
/// longer. The cold tier leaves these days on the disk.
pub const COUNTED_DAYS: i64 = 112;

/// The first of the last [`COUNTED_DAYS`] days.
#[must_use]
pub fn first_counted(now: DateTime<Utc>) -> NaiveDate {
    (now - chrono::Duration::days(COUNTED_DAYS)).date_naive()
}

/// Is there an event of somebody signed in and anonymous in the last
/// [`COUNTED_DAYS`] days of `project`, robots left out (D-323)? It reads
/// until it finds one. The bounds of the id leave out the files, and the
/// parts of files, that can hold none.
///
/// # Errors
/// A failed query, or a file that cannot be read.
pub async fn anonymous_left(q: &QueryEngine, project: &str, now: DateTime<Utc>) -> Result<bool> {
    let sql = format!(
        "SELECT 1 AS n FROM raw_events WHERE date >= '{first}' \
         AND distinct_id >= '{id}' AND distinct_id < '{id}g' \
         AND {USER} AND NOT {FOLLOWED} AND environment <> '{robots}' LIMIT 1",
        first = first_counted(now),
        id = daily_id::USER,
        robots = crate::environments::BOT_ENVIRONMENT,
    );
    Ok(!q.sql(project, &sql).await?.rows.is_empty())
}

/// For how long it is given again at least: every page and answer shows it.
const SHARED: Duration = Duration::from_secs(60);

async fn read(q: &QueryEngine, project: &str, environment: &str) -> Result<Population> {
    let f = Filters {
        environment: environment.to_owned(),
        ..Filters::default()
    };
    let q = &q.with_params(&f.params()?);
    let now = Utc::now();
    let src = source(None);
    let people = board_people::People {
        src: &src,
        role: "role".to_owned(),
        task: "FALSE",
        rolled: crate::releases::rolled_days(q, project, now).await?,
        now,
    };
    let sql = format!(
        "SELECT count(DISTINCT CASE WHEN {FOLLOWED} THEN distinct_id END) AS people, \
         count(DISTINCT CASE WHEN {FOLLOWED} THEN on_day(distinct_id, day) END) AS days, \
         {all} AS all_days FROM {rows} WHERE {USER}",
        all = people_days("day"),
        rows = people.rows(&f, DAYS)?,
    );
    let r = q.sql(project, &sql).await?.rows;
    let n = |col: &str| r.first().map_or(0, |r| int(r, col));
    Ok(Population::new(Some(n("people")), n("days"), n("all_days")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Until today" is until now for every reader: in Auckland the day has
    /// changed before that of UTC, and in Los Angeles after it.
    #[test]
    fn a_range_until_the_readers_today_ends_today_in_utc() {
        let day = |d: u32| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap_or_default();
        for (zone, now, asked, read) in [
            ("Pacific/Auckland", (29, 20), (20, 30), (20, 29)),
            ("Pacific/Auckland", (29, 20), (30, 30), (29, 29)),
            ("Pacific/Auckland", (29, 20), (20, 28), (20, 28)),
            ("America/Los_Angeles", (29, 2), (20, 28), (20, 29)),
            ("UTC", (29, 2), (20, 29), (20, 29)),
        ] {
            let now = day(now.0).and_hms_opt(now.1, 0, 0).unwrap_or_default();
            let now = now.and_utc();
            let mut f = Filters {
                tz: zone.to_owned(),
                window: Window::Range {
                    from: day(asked.0),
                    to: day(asked.1),
                },
                ..Filters::default()
            };
            f.take_utc_days(now);
            assert_eq!(f.tz, "UTC");
            let (from, to) = (day(read.0), day(read.1));
            assert_eq!(f.window, Window::Range { from, to }, "{zone}");
            assert!(crate::board_range::range(&f.tz, from, to, now).is_ok());
        }
    }

    #[test]
    fn the_words_give_the_people_and_their_share() {
        let some = Population::new(Some(5), 60, 500);
        assert_eq!(some.share_of_daily_users, Some(0.12));
        assert!(
            some.note
                .contains("the 5 people who share detailed usage, 12% of the users of a day"),
            "{}",
            some.note
        );
        let one = Population::new(Some(1), 1, 1_000);
        assert!(one.note.contains("the 1 person who shares"), "{}", one.note);
        assert!(one.note.contains("less than 1%"), "{}", one.note);
        let unread = Population::new(None, 0, 0);
        assert!(
            unread
                .note
                .ends_with("based on the people who share detailed usage.")
        );
        let nobody = Population::new(Some(0), 0, 0);
        assert_eq!(nobody.share_of_daily_users, None);
        assert!(
            nobody.note.contains("based on nobody yet"),
            "{}",
            nobody.note
        );
    }

    /// Fewer than 3 people, or nobody knows how many: a share link leaves
    /// out what comes from them alone.
    #[test]
    fn a_share_link_leaves_out_what_few_people_make() {
        let goal = |line: &str| (line.to_owned(), "open".to_owned());
        let digest = |people: Option<i64>| Digest {
            population: Some(Population::new(people, 1, 10)),
            accounts: Some(crate::digest_week::AccountsWeek {
                listed: 1,
                active: 1,
                falls: Vec::new(),
            }),
            goals: vec![
                goal("Week-1 retention: 50% now, target 40% by 2027-03-31"),
                goal("Not great answers on export: 0% now, target 5% by 2027-03-31"),
                goal("Monthly active people: 90 now, target 100 by 2027-03-31"),
            ],
            ..Digest::default()
        };
        for (people, few) in [
            (None, true),
            (Some(0), true),
            (Some(2), true),
            (Some(3), false),
        ] {
            let mut d = digest(people);
            d.for_share();
            assert_eq!(d.accounts.is_none(), few, "{people:?}");
            assert_eq!(d.goals.len(), if few { 1 } else { 3 }, "{people:?}");
            assert!(d.goals.iter().any(|(g, _)| g.starts_with("Monthly")));
            let note = d.population.map_or_else(String::new, |p| p.note);
            assert_eq!(note.contains("leaves out"), few, "{note}");
            assert!(note.starts_with(A_DAY), "{note}");
        }
        // An app without anonymous users keeps its shared pages.
        let mut d = Digest {
            population: None,
            ..digest(None)
        };
        d.for_share();
        assert!(d.accounts.is_some() && d.goals.len() == 3);
    }
}
