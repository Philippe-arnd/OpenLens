//! The board as the model reads it: what the tool `kpi` answers.

use super::MAX_ROWS;

/// The numbers of the app, then its releases, then its features.
pub(super) fn table(b: &openlens_engine::FullBoard) -> String {
    let mut t = format!(
        "dau\twau\tmau\tstickiness\tsessions\tbounce\terror_rate\tavg_secs\t{}\n{}\t{}\t{}\t{:.3}\t{}\t{:.3}\t{:.3}\t{:.0}\t{}\n\nrelease\tfirst_seen\tusers\tsessions\terror_rate\tbounce\ttasks_per_session (shown, not judged)\t{}",
        b.users.dau,
        b.users.wau,
        b.users.mau,
        b.users.stickiness,
        b.sessions.count,
        b.sessions.bounce_rate,
        b.sessions.error_rate,
        b.sessions.avg_secs,
        value_name(&b.sessions.value),
        value_cell(&b.sessions.value),
        value_name(&b.sessions.value)
    );
    for r in b.detail.releases.iter().take(MAX_ROWS) {
        t.push_str(&format!(
            "\n{}\t{}\t{}\t{}\t{:.3}\t{:.3}\t{:.2}\t{}",
            r.release,
            r.first_seen.get(..10).unwrap_or(&r.first_seen),
            r.users,
            r.sessions,
            r.error_rate,
            r.bounce_rate,
            r.tasks_per_session,
            value_cell(&r.value)
        ));
    }
    t.push_str("\n\nfeature\tuses\tusers\tcompleted_users");
    for x in b.features.iter().take(MAX_ROWS) {
        t.push_str(&format!(
            "\n{}\t{}\t{}\t{}",
            x.key, x.uses, x.users, x.completed_users
        ));
    }
    if b.features.len() > MAX_ROWS {
        let more = b.features.len() - MAX_ROWS;
        t.push_str(&format!("\n({more} more features not shown)"));
    }
    t
}

/// The column name of the value number (D-165).
fn value_name(v: &openlens_engine::TaskValue) -> &'static str {
    if v.completion {
        "task_completion"
    } else {
        "sessions_with_a_task"
    }
}

/// The value number as a share, or `-` with no task started.
fn value_cell(v: &openlens_engine::TaskValue) -> String {
    v.rate.map_or_else(|| "-".to_owned(), |r| format!("{r:.3}"))
}
