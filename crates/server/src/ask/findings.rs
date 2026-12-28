//! What was concluded about the app, for Ask (#1148, D-212).

use super::MAX_ROWS;

/// The findings as the model reads them (#1148, D-212). The model may be
/// another company's: no person is named, and no account.
pub(super) fn text(
    a: &openlens_engine::analysed::Analysed,
    now: chrono::DateTime<chrono::Utc>,
) -> String {
    use openlens_engine::analysed::{UNREAD, last_line, public_byline};
    if a.unavailable.is_some() {
        return UNREAD.to_owned();
    }
    let mut last = a.last_analysis.clone();
    if let Some(l) = &mut last {
        l.by.clear();
    }
    let mut t = last_line(last.as_ref(), now);
    for f in a
        .findings
        .iter()
        .filter(|f| f.kind != openlens_engine::findings::Kind::Account)
        .take(MAX_ROWS)
    {
        let said = &f.latest.said;
        t.push_str(&format!("\n- {}. {}", f.headline(), said.reason));
        if let Some(p) = said.priority {
            t.push_str(&format!(" Priority: {}.", p.word()));
        }
        if let Some(n) = &said.next_step {
            t.push_str(&format!(" Next step: {n}"));
        }
        t.push_str(&format!(" ({})", public_byline(f, now)));
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::analysed::Analysed;
    use openlens_engine::findings::{Finding, Kind, Said, Version};

    fn finding(id: i64, kind: Kind, name: &str) -> Finding {
        Finding {
            id,
            kind,
            subject: name.into(),
            name: name.into(),
            environment: "production".into(),
            latest: Version {
                at: "2026-12-27T10:00:00Z".into(),
                author: "Ana Lima".into(),
                said: Said {
                    conclusion: "painful".into(),
                    reason: "One in three gives up.".into(),
                    priority: None,
                    next_step: None,
                    numbers: Vec::new(),
                    numbers_more: 0,
                },
            },
            versions_count: 1,
            versions: Vec::new(),
            changed_since: None,
            closed: None,
        }
    }

    #[test]
    fn the_model_reads_the_findings_and_no_name() {
        let now = chrono::DateTime::from_timestamp(1_800_000_000, 0).unwrap_or_default();
        assert_eq!(text(&Analysed::default(), now), "Not analysed yet");
        let all = vec![
            finding(1, Kind::Feature, "export"),
            finding(2, Kind::Account, "Acme"),
        ];
        let said = text(&Analysed::of(all, "production"), now);
        assert!(said.contains("One in three gives up."), "{said}");
        assert!(said.contains("Last analysis: 27 Dec 2026"), "{said}");
        for secret in ["Ana", "Acme"] {
            assert!(!said.contains(secret), "{secret}: {said}");
        }
    }
}
