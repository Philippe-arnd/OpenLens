//! The board's Features table (#618, D-212): each feature with a short tag
//! of what its open finding concludes, in the author's word, and a tag on
//! the declared features nobody used, which is a count.

use crate::analysed::tone;
use crate::findings::words;
use crate::{Board, FeatureUse};
use serde::Serialize;

/// A short tag on a feature's row.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Signal {
    /// The tag's text: "painful", "Not used in 30 days".
    pub label: String,
    /// Its tone: `good`, `warn` or `bad` after the author's word
    /// ([`tone`]), else `muted`.
    pub tone: &'static str,
}

/// A feature and its tags.
#[derive(Debug, Clone, Serialize)]
pub struct FeatureRow<'a> {
    /// The feature's numbers.
    pub feature: &'a FeatureUse,
    /// Its tags; empty with no finding on it and some use.
    pub signals: Vec<Signal>,
}

/// The declared features whose quiet spell the map expects (#1080, D-172),
/// with why: `retiring`, `occasional` or `monthly`, in map order.
#[must_use]
pub fn expected_quiet(m: &openlens_featuremap::FeatureMap) -> Vec<(String, &'static str)> {
    m.features
        .iter()
        .filter_map(|f| {
            let why = if f.is_retiring() {
                "retiring"
            } else {
                match f.cadence.as_deref() {
                    Some("occasional") => "occasional",
                    Some("monthly") => "monthly",
                    _ => return None,
                }
            };
            Some((f.key.clone(), why))
        })
        .collect()
}

impl Board {
    /// What is said of a declared feature nobody used in the period,
    /// visitors included; none for one in use. The map says itself of a
    /// retiring or an occasional feature that it can be quiet (#1080,
    /// D-172): nothing is said of these.
    #[must_use]
    pub fn not_used(&self, feature: &FeatureUse) -> Option<&'static str> {
        let expected = self
            .quiet
            .iter()
            .any(|(k, why)| *k == feature.key && matches!(*why, "retiring" | "occasional"));
        (feature.declared && feature.uses == 0 && !expected).then_some(if self.window.is_some() {
            "Not used in the window"
        } else {
            "Not used in 30 days"
        })
    }

    /// The tags on `feature`'s row: what the open finding on it concludes,
    /// and "not used" ([`Board::not_used`]).
    #[must_use]
    pub fn feature_signals(&self, feature: &FeatureUse) -> Vec<Signal> {
        let mut out: Vec<Signal> = self
            .analysed
            .on_feature(&feature.key)
            .map(|f| Signal {
                label: words(&f.latest.said.conclusion),
                tone: tone(&f.latest.said.conclusion),
            })
            .into_iter()
            .collect();
        out.extend(self.not_used(feature).map(|label| Signal {
            label: label.to_owned(),
            tone: "muted",
        }));
        out
    }

    /// Every feature of the board with its tags: those with an open
    /// finding first, by the priority its author gave, then by adoption.
    #[must_use]
    pub fn feature_rows(&self) -> Vec<FeatureRow<'_>> {
        let mut rows: Vec<FeatureRow<'_>> = self
            .features
            .iter()
            .map(|f| FeatureRow {
                feature: f,
                signals: self.feature_signals(f),
            })
            .collect();
        // The board's findings are in the order of their priority.
        let place = |r: &FeatureRow<'_>| {
            self.analysed
                .on_feature(&r.feature.key)
                .and_then(|f| self.analysed.findings.iter().position(|x| x.id == f.id))
                .unwrap_or(usize::MAX)
        };
        rows.sort_by(|a, b| {
            place(a)
                .cmp(&place(b))
                .then(b.feature.users.cmp(&a.feature.users))
        });
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysed::Analysed;
    use crate::analysed::tests::on_feature;
    use crate::findings::Priority;

    fn feature(key: &str, users: i64, declared: bool) -> FeatureUse {
        FeatureUse {
            key: key.into(),
            name: None,
            uses: users,
            users,
            completed: 0,
            completed_users: 0,
            user_days: users,
            share: None,
            success_rate: None,
            success_unseen: false,
            success_of: users,
            declared,
            before: None,
            no_before: None,
        }
    }

    #[test]
    fn a_feature_carries_the_word_of_its_finding_and_comes_first() {
        let mut low = on_feature("export", "healthy", Some(Priority::Low));
        low.id = 1;
        let mut high = on_feature("reports", "painful", Some(Priority::High));
        high.id = 2;
        let mut b = Board {
            features: vec![
                feature("home", 140, true),
                feature("reports", 10, true),
                feature("export", 40, true),
                feature("billing", 0, true),
            ],
            ..Board::default()
        };
        let tags = |b: &Board| -> Vec<(String, Vec<Signal>)> {
            b.feature_rows()
                .into_iter()
                .map(|r| (r.feature.key.clone(), r.signals))
                .collect()
        };
        // Nobody analysed anything: the only tag is a count.
        let plain = tags(&b);
        let order: Vec<&str> = plain.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(order, ["home", "export", "reports", "billing"]);
        for (k, s) in &plain {
            assert_eq!(s.is_empty(), k != "billing", "{k}: {s:?}");
        }
        assert_eq!(plain[3].1[0].tone, "muted", "a count is no warning");
        // The author's word, and their order.
        b.analysed = Analysed::of(vec![low, high], "production");
        let said = tags(&b);
        let order: Vec<&str> = said.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(order, ["reports", "export", "home", "billing"]);
        assert_eq!(said[0].1[0].label, "painful");
        assert_eq!((said[0].1[0].tone, said[1].1[0].tone), ("warn", "good"));
    }

    /// #1080 (D-172): a retiring or occasional feature nobody used is not
    /// tagged; the tag of another is a count, not a warning.
    #[test]
    fn a_quiet_spell_the_map_expects_has_no_tag() {
        let m = openlens_featuremap::parse(
            "features:\n  - key: old\n    name: Old\n    stage: retiring\n  - key: yearly\n    name: Yearly\n    cadence: occasional\n  - key: report\n    name: Report\n    cadence: monthly\n  - key: daily\n    name: Daily\n    cadence: daily\n",
        )
        .map
        .unwrap_or_default();
        let b = Board {
            features: ["old", "yearly", "report", "daily", "plain"]
                .iter()
                .map(|k| feature(k, 0, true))
                .collect(),
            quiet: expected_quiet(&m),
            ..Board::default()
        };
        let tone = |k: &str| {
            let f = feature(k, 0, true);
            b.feature_signals(&f).first().map(|s| s.tone)
        };
        assert_eq!(tone("old"), None);
        assert_eq!(tone("yearly"), None);
        assert_eq!(tone("report"), Some("muted"));
        assert_eq!(tone("daily"), Some("muted"));
        assert_eq!(tone("plain"), Some("muted"));
    }
}
