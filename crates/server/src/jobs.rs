//! The background jobs, each on its own interval.

use super::*;

/// Run the periodic jobs: flush buffered events per the flush policy,
/// compact closed days and apply retention (D-015), and check for a newer release
/// once a day. Runs until the process exits.
pub async fn background(state: AppState) {
    run_jobs(
        state,
        |st| Box::pin(async move { digest::maybe_send(&st).await }),
        Duration::from_secs(600),
    )
    .await;
}

/// A periodic job, as a future factory (tests swap the digest for one
/// that never finishes, #311).
pub(crate) type Job =
    fn(AppState) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

/// One task per periodic job (#311), each on its own interval, so a slow
/// one (an SMTP server that hangs, a long backup) never holds up the
/// flush: events still reach Parquet every few seconds. Backups and
/// compaction take turns on one lock. So do backups and the S3 copy, on
/// another: a transfer can last hours, and compaction does not wait for it
/// (D-306).
pub(crate) async fn run_jobs(state: AppState, digest: Job, digest_first: Duration) {
    use rounds::caught;
    use tokio::time::{MissedTickBehavior, interval_at};
    // A board that a job asks for is nobody looking at it (D-264), and no
    // page waits for the queries of a job (D-310).
    let state = AppState {
        boards: state.boards.for_jobs(),
        ..state.behind_pages()
    };
    tokio::spawn(update::update_check());
    let heavy = Arc::new(tokio::sync::Mutex::new(()));
    let copies = Arc::new(tokio::sync::Mutex::new(()));
    // Identity tables filled from the files once, after an upgrade (#450).
    let backfill = tokio::spawn(identity::backfill_all(state.clone()));
    // Set once the first compaction and rollup pass are done: the default
    // boards are computed ahead only after the start-up work, so the two
    // do not add up in memory (D-074).
    let (started, mut started_rx) = tokio::sync::watch::channel(false);
    // Set once these boards had their turn: what people did before they left
    // reads 90 days of events, and must not slow the first board down.
    let (ahead, first_boards) = tokio::sync::watch::channel(false);
    crate::churn_daily::spawn(state.clone(), started.subscribe(), first_boards);
    let every = |first: Duration, period: Duration| {
        let mut t = interval_at(tokio::time::Instant::now() + first, period);
        t.set_missed_tick_behavior(MissedTickBehavior::Delay);
        t
    };
    // Flush: every 2 s, when the buffer is due.
    let st = state.clone();
    let mut t = every(Duration::ZERO, Duration::from_secs(2));
    let flusher = tokio::spawn(async move {
        loop {
            t.tick().await;
            // It holds no data: a flush that crashed must not stop the next.
            st.flushing.clear_poison();
            let s = st.clone();
            match tokio::task::spawn_blocking(move || flush(&s)).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => tracing::error!(%err, "background flush failed"),
                Err(err) => tracing::error!(%err, "background flush crashed"),
            }
        }
    });
    // Compaction and retention: at start, then every 10 minutes.
    let (st, lock) = (state.clone(), heavy.clone());
    let mut t = every(Duration::ZERO, Duration::from_secs(600));
    tokio::spawn(async move {
        let mut retries = rollup_pass::Retries::default();
        loop {
            t.tick().await;
            let _turn = lock.lock().await;
            // It holds no data: a pass that crashed must not stop the next.
            privacy::MAINTENANCE.clear_poison();
            let s = st.clone();
            match tokio::task::spawn_blocking(move || compaction::compact(&s)).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => tracing::error!(%err, "compaction failed"),
                Err(err) => tracing::error!(%err, "compaction crashed"),
            }
            // The route-stats window, after a disk measurement (#628).
            caught("route-stats window", capacity::refresh_window(&st)).await;
            caught("rollups", roll_up(&st, chrono::Utc::now(), &mut retries)).await;
            caught("churn per day", crate::churn_daily::pass(&st)).await;
            started.send_replace(true);
        }
    });
    // Default boards computed ahead (D-072): once the start-up work is
    // done, then every 10 s, after new data while someone looks at them.
    let st = state.clone();
    tokio::spawn(async move {
        let _ = backfill.await;
        let _ = started_rx.wait_for(|done| *done).await;
        let mut t = every(Duration::ZERO, Duration::from_secs(10));
        loop {
            t.tick().await;
            caught("boards ahead", boards::prewarm(&st)).await;
            ahead.send_replace(true);
        }
    });
    // S3 copy: 5 minutes after start, then hourly.
    let (st, lock) = (state.clone(), copies.clone());
    let mut t = every(Duration::from_secs(300), Duration::from_secs(3600));
    tokio::spawn(async move {
        loop {
            t.tick().await;
            let Some((cfg, _)) = s3::configured(&st.meta, &st.data_dir) else {
                continue;
            };
            let _turn = lock.lock().await;
            let (root, meta) = (st.data_dir.clone(), st.meta.clone());
            let boards = st.boards.clone();
            let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
            match tokio::task::spawn_blocking(move || {
                let r = s3::sync(&cfg, &root, &meta, &today);
                s3::record(&meta, &r);
                // A day that fails to upload does not stop erasure and expiry.
                if (r.is_ok() || s3::reachable(&cfg)) && cold::run(&cfg, &root, &meta) {
                    // Days moved, expired or erased (#516).
                    boards.closed().all_changed();
                }
                r
            })
            .await
            {
                Ok(Ok(0)) => {}
                Ok(Ok(n)) => tracing::info!(objects = n, "copied to S3"),
                Ok(Err(err)) => tracing::warn!(%err, "S3 copy failed; will retry next hour"),
                Err(err) => tracing::warn!(%err, "S3 copy task crashed"),
            }
        }
    });
    // Backups: checked every minute against the plan.
    let st = state.clone();
    let mut t = every(Duration::from_secs(60), Duration::from_secs(60));
    tokio::spawn(async move {
        loop {
            t.tick().await;
            // In this order: compaction does not wait for the S3 copy.
            let (_no_copy, _turn) = (copies.lock().await, heavy.lock().await);
            caught("backup", backups::tick(&st)).await;
        }
    });
    // OpenLens's own footprint (#990): a start counted now, then the
    // resident memory sampled every minute into today's row. The same minute
    // empties the log of `meta.db` when something in it must go (D-368).
    let st = state.clone();
    let mut t = every(Duration::ZERO, Duration::from_secs(60));
    tokio::spawn(async move {
        let s = st.clone();
        let _ = tokio::task::spawn_blocking(move || self_usage::boot(&s)).await;
        loop {
            t.tick().await;
            let s = st.clone();
            let minute = move || {
                cookieless::empty_log(&s.meta);
                self_usage::sample(&s);
            };
            if let Err(err) = tokio::task::spawn_blocking(minute).await {
                tracing::warn!(%err, "footprint sample crashed");
            }
        }
    });
    // Alerts: every minute; a round can be slow, so each is its own task.
    let st = state.clone();
    let mut t = every(Duration::from_secs(60), Duration::from_secs(60));
    tokio::spawn(async move {
        let mut minute: u64 = 0;
        // Once (#1143): the alerts that judged become drafts.
        let mut stopped = alerts::stop_judged(&st).await;
        loop {
            t.tick().await;
            minute += 1;
            if !stopped {
                stopped = alerts::stop_judged(&st).await;
            }
            let s = st.clone();
            tokio::spawn(async move { alerts::tick(&s, minute).await });
        }
    });
    // Feedback themes (#1127): checked every 10 minutes.
    feedback_themes::spawn(state.clone());
    // The moments of new recordings (#1388): every 10 minutes.
    replay_reading::spawn(state.clone());
    // Follow-up questions' cohorts (#1131): read every 10 minutes.
    cohorts::spawn(state.clone());
    // Weekly digest: checked every 10 minutes.
    let st = state;
    let mut t = every(digest_first, Duration::from_secs(600));
    tokio::spawn(async move {
        loop {
            t.tick().await;
            caught("digest", digest(st.clone())).await;
        }
    });
    // The flush task runs for the life of the process.
    let _ = flusher.await;
}

/// Closed days rolled up per project and pass, so a first pass over a
/// long history does not hold the heavy lock for long (#322). Counted in
/// tables, whatever the days they belong to.
pub(crate) const ROLLUPS_PER_PASS: usize = 7;

/// How long a pass goes on starting tables of one project (#1196, D-261).
/// A protection, not a setting (rule 17): a table may take two minutes and
/// waits for the boards under way, so their number alone does not bound how
/// long a pass holds the heavy lock. One table that never ends leaves time
/// for others, and a project's pass is over before the next one is due.
const PASS_LIMIT: Duration = Duration::from_secs(300);

/// Roll up closed days, a few tables per pass, one by one (#1196, D-261):
/// the tables a day lacks (#322, #451), then those made with another feature
/// map than the one in force (#1212, D-271) or before some of their events
/// came (#1215, D-272). A table that fails is left to a later pass (`retries`)
/// and stops nothing else; one whose events were erased or imported meanwhile
/// is done on the next pass. Returns the days that got their last table.
pub(crate) async fn roll_up(
    state: &AppState,
    now: chrono::DateTime<chrono::Utc>,
    retries: &mut rollup_pass::Retries,
) -> usize {
    use openlens_storage::rollup;
    use rollup_write::Outcome;
    let projects = match state.meta.projects() {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!(%err, "rollups: cannot list projects");
            return 0;
        }
    };
    retries.start_pass(&projects);
    let most = ROLLUPS_PER_PASS * rollup::tables().len();
    let mut complete = 0;
    for p in projects {
        let Some(tables) = rollup_pass::to_do(state, &p.id, now).await else {
            continue;
        };
        let whole = |day| rollup::lacking(&state.data_dir, &p.id, day).is_empty();
        let started = std::time::Instant::now();
        for (day, table) in retries.due(&p.id, tables).into_iter().take(most) {
            if started.elapsed() >= PASS_LIMIT {
                break;
            }
            let was_whole = whole(day);
            match rollup_pass::table(state, &p.id, day, table).await {
                Outcome::Written => complete += usize::from(!was_whole && whole(day)),
                Outcome::Refused => {}
                Outcome::Failed => retries.failed(&p.id, (day, table)),
                Outcome::Stop => return complete,
            }
        }
    }
    complete
}
