//! The board as the model reads it: what the tool `kpi` answers.

use super::MAX_ROWS;

/// The numbers of the app, then its releases, then its features. A feature
/// has its rates beside its numbers of people: with anonymous users, these
/// are averages rounded to whole people, too rounded to divide (D-322).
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
    t.push_str("\n\nfeature\tuses\tusers\tshare_of_active_users\tcompleted_users\tsuccess_rate");
    for x in b.features.iter().take(MAX_ROWS) {
        t.push_str(&format!(
            "\n{}\t{}\t{}\t{}\t{}\t{}",
            x.key,
            x.uses,
            x.users,
            share(x.share),
            x.completed_users,
            share(x.success_rate)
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
    share(v.rate)
}

/// A share, 0 to 1, or `-` when there is none.
fn share(r: Option<f64>) -> String {
    r.map_or_else(|| "-".to_owned(), |r| format!("{r:.3}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::{FeatureUse, FullBoard};

    /// 1 user in 40 of a day is shown as 1 of 4 people: the model reads the
    /// share, and has nothing to divide.
    #[test]
    fn a_feature_has_its_rates_beside_its_people() {
        let mut b = FullBoard::default();
        let search = FeatureUse {
            key: "search".into(),
            name: None,
            uses: 12,
            users: 4,
            completed: 1,
            completed_users: 1,
            user_days: 40,
            share: Some(1.0),
            success_rate: Some(0.025),
            success_unseen: false,
            success_of: 40,
            declared: true,
            before: None,
            no_before: None,
        };
        b.home.features = vec![
            search.clone(),
            FeatureUse {
                key: "export".into(),
                share: Some(0.5),
                success_rate: None,
                ..search
            },
        ];
        let t = table(&b);
        let features: Vec<&str> = t
            .lines()
            .skip_while(|l| !l.starts_with("feature"))
            .collect();
        assert_eq!(
            features,
            [
                "feature\tuses\tusers\tshare_of_active_users\tcompleted_users\tsuccess_rate",
                "search\t12\t4\t1.000\t1\t0.025",
                "export\t12\t4\t0.500\t1\t-",
            ]
        );
    }
}
