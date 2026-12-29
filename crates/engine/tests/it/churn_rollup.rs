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
    let to = tempfile::tempdir().unwrap();
    copy(from, to.path());
    let q = QueryEngine::new(to.path(), Limits::default());
    let days = rollup::missing(to.path(), "p", Utc::now()).unwrap();
    assert!(!days.is_empty(), "the seed has closed days");
    for d in &days {
        let label = d.format("%Y-%m-%d").to_string();
        let batches = q
            .rollup_day("p", &label, None, &DayFeatures::default())
            .await
            .unwrap();
        assert!(rollup::write(to.path(), "p", *d, rollup::generation(), &batches).unwrap());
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
fn strip_interactions(root: &Path) {
    use parquet::arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder};
    let dir = rollup::rollups_dir(root, "p").unwrap();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path().join("person_day.parquet");
        let r = ParquetRecordBatchReaderBuilder::try_new(std::fs::File::open(&p).unwrap())
            .unwrap()
            .build()
            .unwrap();
        let out: Vec<_> = r
            .map(|b| {
                let b = b.unwrap();
                let keep: Vec<usize> = (0..b.num_columns())
                    .filter(|&i| !b.schema().field(i).name().contains("interaction"))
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
