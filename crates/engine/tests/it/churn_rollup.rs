//! The board's churn line reads `person_day` for closed days (#937,
//! D-148): the same numbers as the Churn page, which reads the events,
//! whether the days are rolled up, rolled before the interaction columns
//! existed, or not rolled at all.

use std::path::Path;

use openlens_query::DayFeatures;
use openlens_storage::rollup;

use super::typed_facts::seed;
use super::vitals::copy;
use super::*;

/// Active at the start, churned since, and the median lifetime.
type Line = (i64, i64, Option<i64>);

/// The line's numbers and the Churn page's, side by side.
async fn line_and_page(q: &QueryEngine) -> (Line, Line) {
    let f = Filters::default();
    let page = openlens_engine::churn(q, "p", None, &f, openlens_engine::churn::Quiet::default())
        .await
        .unwrap();
    let b = board(q, "p", &f, None).await.unwrap();
    let l = b.home.churn.unwrap();
    (
        (l.active_at_start, l.churned_recent, l.median_days),
        (page.active_at_start, page.churned_recent, page.median_days),
    )
}

/// A copy of the data under `from` with every closed day rolled up (no
/// map), as the server's background pass leaves it, and those days.
pub(super) async fn rolled_copy(from: &Path) -> (tempfile::TempDir, Vec<chrono::NaiveDate>) {
    rolled_with(from, None, &DayFeatures::default()).await
}

/// [`rolled_copy`] with the tables `wanted` alone (all of them when none), and
/// the features that `features` resolves.
pub(super) async fn rolled_with(
    from: &Path,
    wanted: Option<&[&str]>,
    features: &DayFeatures,
) -> (tempfile::TempDir, Vec<chrono::NaiveDate>) {
    let to = tempfile::tempdir().unwrap();
    copy(from, to.path());
    let q = QueryEngine::new(to.path(), Limits::default());
    let days = rollup::missing(to.path(), "p", Utc::now()).unwrap();
    assert!(!days.is_empty(), "the seed has closed days");
    for d in &days {
        let label = d.format("%Y-%m-%d").to_string();
        let batches = q.rollup_day("p", &label, wanted, features).await.unwrap();
        assert!(
            rollup::write(
                to.path(),
                "p",
                *d,
                rollup::erasures(to.path(), "p"),
                &batches
            )
            .unwrap()
        );
    }
    (to, days)
}

/// Remove the events of `days`: what the board then counts of them can
/// only come from their rollups.
pub(super) fn drop_events(root: &Path, days: &[chrono::NaiveDate]) {
    let dir = openlens_storage::project_dir(root, "p").unwrap();
    for d in days {
        std::fs::remove_dir_all(dir.join(format!("date={}", d.format("%Y-%m-%d")))).unwrap();
    }
}

/// Rewrite every `person_day` file without the interaction columns, as
/// written before #937.
pub(super) fn strip_interactions(root: &Path) {
    strip(root, "person_day", |column| column.contains("interaction"));
}

/// Rewrite every file of `table` without the columns that are `gone`, as a
/// release before them wrote it.
pub(super) fn strip(root: &Path, table: &str, gone: impl Fn(&str) -> bool) {
    use parquet::arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder};
    let dir = rollup::rollups_dir(root, "p").unwrap();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path().join(format!("{table}.parquet"));
        let r = ParquetRecordBatchReaderBuilder::try_new(std::fs::File::open(&p).unwrap())
            .unwrap()
            .build()
            .unwrap();
        let out: Vec<_> = r
            .map(|b| {
                let b = b.unwrap();
                let keep: Vec<usize> = (0..b.num_columns())
                    .filter(|&i| !gone(b.schema().field(i).name()))
                    .collect();
                b.project(&keep).unwrap()
            })
            .collect();
        let mut w = ArrowWriter::try_new(std::fs::File::create(&p).unwrap(), out[0].schema(), None)
            .unwrap();
        for b in &out {
            w.write(b).unwrap();
        }
        w.close().unwrap();
    }
}

/// The board's Retention tile agrees with the Churn page on rolled days,
/// read from `person_day` alone, and on days rolled before the
/// interaction columns, read from their events.
#[tokio::test]
async fn the_board_churn_line_agrees_with_the_churn_page_on_rolled_days() {
    let (d, q) = seed();
    let (line, page) = line_and_page(&q).await;
    assert!(page.1 > 0, "the seed has users who left");
    assert_eq!(line, page, "unrolled");

    // Rolled up, then the events of those days gone: the line still
    // counts the users who left on them.
    let (rolled, days) = rolled_copy(d.path()).await;
    drop_events(rolled.path(), &days);
    let q = QueryEngine::new(rolled.path(), Limits::default());
    let (line, _) = line_and_page(&q).await;
    assert_eq!(line, page, "from person_day");

    // Rolled before the interaction columns: the day is to be rolled up
    // again, and meanwhile read from its events.
    let (old, days) = rolled_copy(d.path()).await;
    strip_interactions(old.path());
    assert_eq!(rollup::lacking(old.path(), "p", days[0]), ["person_day"]);
    assert_eq!(rollup::missing(old.path(), "p", Utc::now()).unwrap(), days);
    let q = QueryEngine::new(old.path(), Limits::default());
    assert_eq!(
        line_and_page(&q).await,
        (page, page),
        "old person_day files"
    );
}

/// A person whose only events on a rolled day are Web Vitals and errors
/// was not active that day: their last interaction is still the visit
/// before, so they have left, on the board as on the Churn page.
#[tokio::test]
async fn vitals_and_errors_alone_on_a_rolled_day_are_no_activity() {
    let (d, _) = seed();
    let (mut w, _) = Writer::open(d.path(), FlushPolicy::default()).unwrap();
    let day = 24 * 60;
    let evs: Vec<Event> = [
        ("$pageview", 20 * day),
        ("$vital", 5 * day),
        ("$error", 5 * day - 1),
    ]
    .into_iter()
    .enumerate()
    .map(|(n, (event, mins_ago))| {
        let e = E {
            user: "quiet",
            role: "member",
            session: "quiet",
            event,
            mins_ago,
            feature: None,
            release: "v1",
            props: "{}",
        };
        mk(&e, 7000 + n)
    })
    .collect();
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(d.path(), Limits::default());
    let (_, page) = line_and_page(&q).await;

    let (rolled, days) = rolled_copy(d.path()).await;
    drop_events(rolled.path(), &days);
    let q = QueryEngine::new(rolled.path(), Limits::default());
    let (line, _) = line_and_page(&q).await;
    assert_eq!(line, page);

    // Without "quiet", one fewer churned user: they are counted as gone.
    let (_base, base) = seed();
    let (_, without) = line_and_page(&base).await;
    assert_eq!(page.1, without.1 + 1, "quiet has left");
}

/// People › Retention draws the survival curve of the churn report (#619)
/// from the daily tables (D-267), but for who cancelled: that is read from
/// the events of the map's `churn_event`.
#[tokio::test]
async fn the_retention_curve_is_the_churn_reports_on_rolled_days() {
    use openlens_engine::churn::{Quiet, Stay, churn, stay};

    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let evs: Vec<Event> = [
        ("stays", "admin", "$pageview", vec![40, 20, 3]),
        ("left", "member", "$pageview", vec![60, 41, 30]),
        ("left-at-once", "member", "$pageview", vec![50]),
        // Errors alone are no visit: gone since day 45.
        ("only-errors", "member", "$pageview", vec![45]),
        ("only-errors", "member", "$error", vec![2]),
        // Here today, to cancel.
        ("cancels", "admin", "$pageview", vec![25]),
        ("cancels", "admin", "bye", vec![0]),
    ]
    .into_iter()
    .flat_map(|(user, role, event, days)| days.into_iter().map(move |d| (user, role, event, d)))
    .enumerate()
    .map(|(n, (user, role, event, days_ago))| {
        let e = E {
            user,
            role,
            session: user,
            event,
            mins_ago: days_ago * 24 * 60,
            feature: None,
            release: "v1",
            props: "{}",
        };
        mk(&e, n)
    })
    .collect();
    w.append(&evs).unwrap();
    w.flush().unwrap();

    let map = parse("churn_event: bye\nfeatures:\n  - key: home\n    name: Home\n    entry: { routes: ['/'] }\n")
        .map
        .unwrap();
    let everyone = Filters::default();
    let members = Filters {
        role: Some("member".into()),
        ..Filters::default()
    };
    let asked = [
        (None, &everyone),
        (Some(&map), &everyone),
        (Some(&map), &members),
    ];
    let q = QueryEngine::new(dir.path(), Limits::default());
    let mut told = Vec::new();
    for (map, f) in asked {
        let r = churn(&q, "p", map, f, Quiet::default()).await.unwrap();
        told.push(Stay {
            window: r.window,
            users: r.arrived,
            survival: r.survival,
            followed_days: r.followed_days,
            median_days: r.median_days,
        });
    }
    assert_eq!(told[0].users, 5);
    assert_ne!(told[0].survival, told[1].survival, "someone cancelled");
    assert_eq!(told[2].users, 3);
    // Until now for who is still here, until they left for the others: the
    // curve goes no further.
    let followed: Vec<_> = told.iter().map(|t| t.followed_days).collect();
    assert_eq!(followed, [Some(40), Some(40), Some(30)]);
    for t in &told {
        assert_eq!(t.survival.last().map(|p| p.0), t.followed_days);
    }

    // From the events, then from the tables of the days that are over, whose
    // events are gone.
    let (rolled, days) = rolled_copy(dir.path()).await;
    drop_events(rolled.path(), &days);
    for root in [dir.path(), rolled.path()] {
        let q = QueryEngine::new(root, Limits::default());
        for ((map, f), told) in asked.into_iter().zip(&told) {
            assert_eq!(&stay(&q, "p", map, f).await.unwrap(), told, "{f:?}");
        }
    }
}

/// Someone who was there before the 90 days is no new user, and how long
/// they stay was not followed from the start (D-275). They count in the
/// churn rate and change nothing of the lifetimes, on the Churn page, on the
/// board and on Retention.
#[tokio::test]
async fn long_time_customers_are_not_new_users() {
    use openlens_engine::churn::{Quiet, Stay, churn, stay};

    let newcomers = [
        ("left-early", "member", 60, vec![60, 58]),
        ("left-late", "member", 70, vec![70, 40]),
        ("stays", "member", 50, vec![50, 30, 3]),
        ("new", "member", 5, vec![5, 1]),
    ];
    let customers = [
        ("old-left", "admin", 200, vec![88, 80]),
        ("old-gone", "admin", 200, vec![60, 20]),
        ("old-stays", "admin", 200, vec![85, 40, 20, 2]),
        ("old-back", "admin", 200, vec![4]),
    ];
    let app = |people: &[(&str, &str, i64, Vec<i64>)]| {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
        let mut evs = Vec::new();
        for (user, role, identified, days) in people {
            let mut on = |event, days_ago: i64, feature| {
                let e = E {
                    user,
                    role,
                    session: user,
                    event,
                    mins_ago: days_ago * 24 * 60,
                    feature,
                    release: "v1",
                    props: "{}",
                };
                evs.push(mk(&e, evs.len()));
            };
            on("$identify", *identified, None);
            for d in days {
                let first = *d == days[0] && *user != "left-early";
                on("$pageview", *d, first.then_some("share"));
            }
        }
        w.append(&evs).unwrap();
        w.flush().unwrap();
        dir
    };
    let f = Filters::default();
    let page = async |q: &QueryEngine| churn(q, "p", None, &f, Quiet::default()).await.unwrap();

    let few = app(&newcomers);
    let few = page(&QueryEngine::new(few.path(), Limits::default())).await;
    let all = app(&[newcomers, customers].concat());
    let (rolled, _) = rolled_copy(all.path()).await;
    for root in [all.path(), rolled.path()] {
        let q = QueryEngine::new(root, Limits::default());
        let r = page(&q).await;
        assert_eq!((few.users, r.users), (4, 8));
        assert!(r.active_at_start > few.active_at_start, "{r:?}");
        assert!(r.churned_recent > few.churned_recent, "{r:?}");
        let lifetimes = |r: &openlens_engine::ChurnReport| {
            format!(
                "{} {} {:?} {:?} {:?} {:?} {:?} {:?}",
                r.arrived,
                r.new_recent,
                r.survival,
                r.median_days,
                r.leave_week,
                r.lift,
                r.by_release,
                r.by_role,
            )
        };
        assert_eq!(lifetimes(&r), lifetimes(&few));
        assert!(r.median_days.is_some() && !r.lift.is_empty(), "{r:?}");

        let (line, of_page) = line_and_page(&q).await;
        assert_eq!(line, of_page);
        let told = Stay {
            window: r.window,
            users: r.arrived,
            survival: r.survival,
            followed_days: r.followed_days,
            median_days: r.median_days,
        };
        assert_eq!(stay(&q, "p", None, &f).await.unwrap(), told);
    }
}
