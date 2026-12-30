//! The KPIs that a goal reads as Home shows them (D-388): churn, Performance
//! and the active people. The last two are over the 28 whole days of the
//! pages, while the other KPIs of a goal keep their fixed windows, so that
//! one measure has one value on Home, on its own page and against its goal.

use chrono::{DateTime, NaiveDate, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use super::standing::Behind;
use super::{ReleasePoint, Weekly, monday, release_points, standing};
use crate::board_people::{self, People};
use crate::performance::{self, Visits};
use crate::population::{COUNTED_DAYS, people_days};
use crate::{BoardBlock, Filters, FullBoard, Result, Span, USER, Window, int, period, source};

/// How many of the latest releases have a point.
const RELEASES: usize = 5;

/// What a goal reads over the days of Home.
#[derive(Debug, Clone, Default, Serialize)]
pub struct HomeDays {
    /// The visits that sent a measure, and those that did well.
    pub performance: Visits,
    /// The share that did well in each of the latest releases, from the day of
    /// its first measure, oldest first.
    pub releases: Vec<ReleasePoint>,
    /// The active people; none when they were not read.
    pub active: Option<i64>,
}

/// Read the parts of [`HomeDays`] that are wanted, the first performance and
/// the second the active people. `q` holds the parameters of `f`.
pub(super) async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    (visits, active): (bool, bool),
) -> Result<HomeDays> {
    let mut out = HomeDays::default();
    if !visits && !active {
        return Ok(out);
    }
    let daily = q.daily(project).await?;
    let f = &Filters {
        window: Window::DEFAULT_PAGE,
        ..f.on_days_of(daily)
    };
    let now = period::clock();
    let first = period::first_day(q, project, &f.tz, now).await?;
    let span = period::whole(&f.tz, period::DAYS, first, now)?.current;
    let src = source(map);
    let role = crate::board_detail::role_of(map);
    if visits {
        let reads = performance::Reads {
            src: &src,
            role: &role,
            back: COUNTED_DAYS,
            now,
        };
        (out.performance, out.releases) = futures::try_join!(
            performance::over(q, project, f, &reads, span),
            performance::of_releases(q, project, f, &reads, RELEASES),
        )?;
    }
    if active {
        out.active = Some(people(q, project, f, (&src, role), span, now).await?);
    }
    Ok(out)
}

/// The active people of `span`, counted as the board counts those of its
/// window: with anonymous users, the average of the days (D-322).
async fn people(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    (src, role): (&str, String),
    span: Span,
    now: DateTime<Utc>,
) -> Result<i64> {
    let (rolled, _) = board_people::days_of_any_map(q, project, now, COUNTED_DAYS).await?;
    let people = People {
        src,
        role,
        task: "false",
        rolled,
        now,
    };
    let sql = format!(
        "SELECT {} AS n FROM {} WHERE {USER}",
        people_days("day"),
        people.rows_in(f, span)?
    );
    let rows = q.sql(project, &sql).await?.rows;
    let n = rows.first().map_or(0, |r| int(r, "n"));
    Ok(span.mean(q.daily(project).await?, n))
}

/// A value now, and the points before it: (day or release, value).
type Read = (Option<f64>, Vec<(String, f64)>);

/// The value and the series of a KPI of this file; none for another one.
/// Without a value there is none: an older one of the series is not the one
/// of now.
pub(super) fn values(b: &FullBoard, w: &Weekly, kpi: &str) -> Option<Read> {
    Some(match kpi {
        "churn" => (standing::home_value(b, Some(&b.aside), kpi), churn_weeks(b)),
        "performance" => (
            w.home.performance.share,
            release_points::series(w.home.releases.clone()),
        ),
        "active_people" => (
            w.home.active.map(|n| n as f64),
            whole_weeks(&w.mau, Utc::now().date_naive()),
        ),
        _ => return None,
    })
}

/// What the value of [`values`] is made from; none for another KPI.
pub(super) fn behind(b: &FullBoard, w: &Weekly, kpi: &str) -> Option<Behind> {
    Some(match kpi {
        "churn" => standing::home_behind(b, Some(&b.aside), kpi),
        "performance" => Behind::visits(&w.home.performance),
        "active_people" if w.home.active.is_some() => Behind::EXACT,
        "active_people" => Behind::default(),
        _ => return None,
    })
}

/// The churn rate at the end of each of the last weeks, the last one
/// yesterday, from the days that are counted ahead (D-375); empty until they
/// are.
fn churn_weeks(b: &FullBoard) -> Vec<(String, f64)> {
    let Some(daily) = b.churn.as_ref().and_then(|c| c.daily.as_ref()) else {
        return Vec::new();
    };
    let mut points: Vec<(String, f64)> = daily
        .before
        .iter()
        .chain(&daily.days)
        .rev()
        .step_by(7)
        .filter_map(|d| Some((d.day.clone(), d.churn_rate?)))
        .collect();
    points.reverse();
    points
}

/// The points of the weeks that are over: each counts the four weeks it ends,
/// which are 28 whole days.
fn whole_weeks(series: &[(String, f64)], today: NaiveDate) -> Vec<(String, f64)> {
    let this = monday(today).to_string();
    let over = series.iter().filter(|(week, _)| *week < this);
    over.cloned().collect()
}

/// Why `churn` or `performance` has no value, in words.
pub(super) fn why_not(kpi: &str, b: &FullBoard) -> String {
    if kpi == "performance" {
        return format!(
            "no visit of the last {} days sent a Web Vital (LCP, INP or CLS)",
            period::DAYS
        );
    }
    if b.unread.iter().any(|u| u.block == BoardBlock::Churn) {
        return "it could not be read now".to_owned();
    }
    if b.population.as_ref().is_some_and(|p| p.people == Some(0)) {
        return "it follows people from one day to the next, and everyone here is measured anonymously"
            .to_owned();
    }
    let c = b.churn.as_ref().map_or(14, |c| c.window);
    format!(
        "nobody was active {c} to {} days ago yet, and churn is the share of them who did not come back",
        2 * c
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::churn::{ChurnDay, ChurnLine, Daily};
    use crate::goals::{KPIS, Spread, kpi_values_with, suggest};
    use crate::population::Population;

    fn point(release: &str, day: &str, value: f64) -> ReleasePoint {
        ReleasePoint {
            release: release.into(),
            day: day.into(),
            value,
        }
    }

    fn churning(rate: Option<f64>, days: &[f64]) -> FullBoard {
        let mut b = FullBoard::default();
        let day = |(i, r): (usize, &f64)| ChurnDay {
            day: format!("2026-11-{:02}", i + 1),
            churn_rate: Some(*r),
            ..ChurnDay::default()
        };
        b.home.churn = Some(ChurnLine {
            window: 14,
            active_at_start: if rate.is_some() { 100 } else { 0 },
            churn_rate: rate,
            churn_rate_range: rate.and_then(|r| crate::ranges::Range::of_share(r, 100)),
            daily: Some(Daily {
                days: days.iter().enumerate().map(day).collect(),
                ..Daily::default()
            }),
            ..ChurnLine::default()
        });
        b
    }

    /// The suggestion goes the way the owner wants, from the best point or a
    /// step of 10%, whichever is closer.
    #[test]
    fn a_target_is_suggested_in_the_right_direction() {
        // The best point of the weeks, 0.19, is closer than 10% of 0.20.
        let days: Vec<f64> = (0..15).map(|i| if i == 0 { 0.19 } else { 0.2 }).collect();
        let b = churning(Some(0.2), &days);
        let (now, series) = kpi_values_with(&b, &Weekly::default(), "churn");
        assert_eq!(now, Some(0.2));
        assert_eq!(series.len(), 3, "a point a week: {series:?}");
        let (_, target) = suggest(0.2, &series, false, true);
        assert!((target - 0.19).abs() < 1e-9, "{target}");
        // Without a better point, 10% less.
        let (_, target) = suggest(0.2, &[], false, true);
        assert!((target - 0.18).abs() < 1e-9, "{target}");
        // Everybody already: never more than everybody.
        let (_, target) = suggest(1.0, &[], true, true);
        assert!((target - 1.0).abs() < 1e-9, "{target}");

        let w = Weekly {
            home: HomeDays {
                performance: Visits::of(80, 100),
                releases: vec![
                    point("v1", "2026-11-01", 0.5),
                    point("v2", "2026-11-20", 0.8),
                ],
                active: Some(41),
            },
            ..Weekly::default()
        };
        let (now, series) = kpi_values_with(&b, &w, "performance");
        assert_eq!(now, Some(0.8));
        let (_, target) = suggest(0.8, &series, true, true);
        assert!((target - 0.88).abs() < 1e-9, "{target}");
        let (now, _) = kpi_values_with(&b, &w, "active_people");
        assert_eq!(now, Some(41.0));
        let n = super::super::behind(&b, &w, "performance").n;
        assert_eq!(n, Some(100), "a share says what it is out of");
        let spread = super::super::behind(&b, &w, "active_people").spread;
        assert_eq!(spread, Spread::Exact);
    }

    /// No value is no value: not 0, and not an older one.
    #[test]
    fn without_a_value_nothing_older_is_taken() {
        let b = churning(None, &[0.3; 28]);
        let w = Weekly {
            mau: vec![("2026-11-02".into(), 12.0)],
            home: HomeDays {
                releases: vec![point("v1", "2026-10-01", 0.9)],
                ..HomeDays::default()
            },
            ..Weekly::default()
        };
        for kpi in ["churn", "performance", "active_people"] {
            assert!(KPIS.iter().any(|k| k.0 == kpi));
            assert_eq!(kpi_values_with(&b, &w, kpi).0, None, "{kpi}");
            let behind = super::super::behind(&b, &w, kpi);
            assert_eq!(behind, Behind::default(), "{kpi}");
        }
    }

    #[test]
    fn a_refusal_says_whether_people_are_anonymous_or_the_app_is_young() {
        let mut b = churning(None, &[]);
        assert!(why_not("churn", &b).contains("14 to 28 days ago"));
        b.home.population = Some(Population {
            people: Some(0),
            share_of_daily_users: None,
            note: String::new(),
        });
        assert!(why_not("churn", &b).contains("measured anonymously"));
    }

    #[test]
    fn a_week_that_is_not_over_has_no_point() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 25).unwrap();
        let series: Vec<(String, f64)> =
            vec![("2026-11-16".into(), 4.0), ("2026-11-23".into(), 2.0)];
        assert_eq!(whole_weeks(&series, today), series[..1].to_vec());
    }
}
