//! The week in three sentences at most (#1444): who came, the sessions with
//! errors and the performance, and what went out. They give numbers and no
//! adjective; a part that could not be read has no sentence.

use super::Digest;
use crate::digest_week::{count, users_sentence};

/// The sentences of `d`.
#[must_use]
pub fn short(d: &Digest) -> Vec<String> {
    let mut out = vec![users_sentence(d)];
    let measured: Vec<String> = ["error_rate", "performance"]
        .iter()
        .filter_map(|kpi| d.measures.iter().find(|m| m.kpi == *kpi))
        .filter(|m| m.now.is_some())
        .map(|m| format!("{}: {}", m.name, m.brief()))
        .collect();
    if !measured.is_empty() {
        out.push(format!("{}.", measured.join("; ")));
    }
    let releases = d.release_week.as_ref().map_or(0, |r| r.shipped);
    let flags = d.rollouts.as_ref().map_or(0, Vec::len);
    let mut changed = Vec::new();
    if releases > 0 {
        let releases = count(releases as i64, "release", "releases");
        changed.push(format!("{releases} went out"));
    }
    if flags > 0 {
        let flags = count(flags as i64, "flag", "flags");
        changed.push(format!("{flags} changed"));
    }
    if !changed.is_empty() {
        out.push(format!("{}.", changed.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::digest::{Measure, Rollout};
    use crate::digest_week::ReleasesWeek;

    #[test]
    fn three_sentences_at_most_and_none_for_what_was_not_read() {
        let error_rate = Measure {
            kpi: "error_rate".into(),
            name: "Sessions with errors".into(),
            share: true,
            now: Some(0.04),
            before: Some(0.05),
            clear: Some(false),
            ..Measure::default()
        };
        let mut d = Digest {
            measures: vec![error_rate],
            release_week: Some(ReleasesWeek {
                shipped: 2,
                ..ReleasesWeek::default()
            }),
            rollouts: Some(vec![Rollout::default()]),
            ..Digest::default()
        };
        d.users.now = 3;
        let told = short(&d);
        assert_eq!(told.len(), 3, "{told:?}");
        assert_eq!(
            told[1],
            "Sessions with errors: 4.0%, 5.0% the week before, no clear change."
        );
        assert_eq!(told[2], "2 releases went out, 1 flag changed.");
        d.measures.clear();
        d.rollouts = None;
        assert_eq!(short(&d)[1..], ["2 releases went out."]);
    }
}
