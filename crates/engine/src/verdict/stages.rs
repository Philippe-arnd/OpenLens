//! A feature's stage in a release verdict (#1080, D-172). The map says a
//! feature is in **beta** or **retiring**:
//!
//! - the success rate of a retiring feature is shown, not judged: its
//!   fall is expected;
//! - when the only judged checks that got worse are the success rates of
//!   beta features, the verdict is *regressed (low confidence)*: a beta
//!   does not fail a release like a core flow;
//! - the value number (task completion, D-165) keeps every feature, so it
//!   is the board's number; when it got worse, it is judged again without
//!   the beta and retiring features, and a drop that came from them alone
//!   is shown, not judged.

use openlens_featuremap::{Feature, FeatureMap};

use super::{ALPHA, Check, MIN_MOVE, Outcome, Side, share_check};

/// The reason a verdict adds when only beta features got worse.
pub(super) const BETA_ONLY: &str = "Low confidence: only features in beta got worse, and a beta does not fail a release like a core flow (D-172).";

/// The map's stages on `side`: its features in beta and those retiring,
/// in map order.
pub fn set_stages(side: &mut Side, m: &FeatureMap) {
    let keys = |keep: fn(&Feature) -> bool| -> Vec<String> {
        m.features
            .iter()
            .filter(|f| keep(f))
            .map(|f| f.key.clone())
            .collect()
    };
    side.beta = keys(Feature::is_beta);
    side.retiring = keys(Feature::is_retiring);
}

/// A feature's success-rate check with its stage: a retiring feature's is
/// shown, not judged; a beta feature's says so.
pub(super) fn mark(c: &Side, ch: &mut Check) {
    if c.retiring.contains(&ch.key) {
        ch.judged = false;
        ch.label.push_str(" (retiring)");
        ch.note.push_str(" (retiring: shown, not judged)");
    } else if c.beta.contains(&ch.key) {
        ch.label.push_str(" (beta)");
        ch.note.push_str(" (beta)");
    }
}

/// Whether the judged checks that got worse are all success rates of
/// features in beta (none: no).
pub(super) fn beta_only(c: &Side, worse: &[&Check]) -> bool {
    !worse.is_empty()
        && worse
            .iter()
            .all(|x| x.kind == "feature" && c.beta.contains(&x.key))
}

/// The value check, when it got worse: judged again without the features
/// in beta or retiring, and shown, not judged, if the drop came from them
/// alone.
pub(super) fn settle(value: &mut Check, c: &Side, p: &Side) {
    let apart = |key: &str| c.beta.iter().chain(&c.retiring).any(|k| k == key);
    if value.outcome != Outcome::Worse
        || !c.completion
        || !p.completion
        || !c.features.iter().any(|f| apart(&f.feature))
    {
        return;
    }
    let without = |s: &Side| {
        let kept = s.features.iter().filter(|f| !apart(&f.feature));
        crate::TaskValue::new(
            kept.clone().map(|f| f.sessions).sum(),
            kept.map(|f| f.succeeded).sum(),
            true,
        )
    };
    let (cw, pw) = (without(c), without(p));
    let again = share_check(
        &value.key,
        &value.label,
        (cw.rate.unwrap_or(0.0), cw.started),
        (pw.rate.unwrap_or(0.0), pw.started),
        true,
        MIN_MOVE,
        &|pv| pv < ALPHA,
    );
    if again.outcome != Outcome::Worse {
        value.judged = false;
        value
            .note
            .push_str(" (from features in beta or retiring alone: shown, not judged)");
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FeatureUse, Verdict, compare_for};
    use super::*;
    use crate::audience::Audience;

    /// A side with `features` as `(key, sessions, succeeded)`, and as many
    /// sessions and users as the tests need.
    fn side(release: &str, features: &[(&str, i64, i64)]) -> Side {
        Side {
            release: release.into(),
            users: 400,
            sessions: 1000,
            completion: true,
            features: features
                .iter()
                .map(|(k, n, ok)| FeatureUse {
                    feature: (*k).into(),
                    sessions: *n,
                    succeeded: *ok,
                })
                .collect(),
            ..Side::default()
        }
    }

    fn judged(
        map: &str,
        before: &[(&str, i64, i64)],
        after: &[(&str, i64, i64)],
    ) -> super::super::Report {
        let m = openlens_featuremap::parse(map).map.unwrap_or_default();
        let p = side("v1", before);
        let mut c = side("v2", after);
        set_stages(&mut c, &m);
        compare_for(Audience::Normal, "production", &c, Some(&p), 48, &[])
    }

    const MAP: &str = "features:\n  - key: core\n    name: Core\n    success: done\n  - key: lab\n    name: Lab\n    success: tried\n    stage: beta\n  - key: old\n    name: Old\n    success: used\n    stage: retiring\n";

    #[test]
    fn the_map_names_its_beta_and_retiring_features() {
        let m = openlens_featuremap::parse(MAP).map.unwrap_or_default();
        let mut s = Side::default();
        set_stages(&mut s, &m);
        assert_eq!(
            (s.beta, s.retiring),
            (vec!["lab".to_owned()], vec!["old".to_owned()])
        );
    }

    #[test]
    fn a_drop_on_a_beta_feature_alone_is_low_confidence() {
        let before = [("core", 400, 300), ("lab", 400, 300), ("old", 400, 300)];
        let beta = judged(
            MAP,
            &before,
            &[("core", 400, 300), ("lab", 400, 120), ("old", 400, 300)],
        );
        assert_eq!(
            beta.verdict,
            Some(Verdict::RegressedLowConfidence),
            "{:?}",
            beta.reasons
        );
        assert!(
            beta.reasons.iter().any(|r| r == BETA_ONLY),
            "{:?}",
            beta.reasons
        );
        // The value number is the board's, every feature in it, and its
        // drop came from the beta alone: shown, not judged.
        let value = beta.checks.iter().find(|x| x.key == "task_completion");
        assert!(value.is_some_and(|x| !x.judged), "{value:?}");
        // The same drop on a live feature fails the release.
        let core = judged(
            MAP,
            &before,
            &[("core", 400, 120), ("lab", 400, 300), ("old", 400, 300)],
        );
        assert_eq!(core.verdict, Some(Verdict::Regressed), "{:?}", core.reasons);
        // On a retiring feature, it is shown and fails nothing.
        let old = judged(
            MAP,
            &before,
            &[("core", 400, 300), ("lab", 400, 300), ("old", 400, 120)],
        );
        assert_ne!(old.verdict, Some(Verdict::Regressed), "{:?}", old.reasons);
        assert_ne!(
            old.verdict,
            Some(Verdict::RegressedLowConfidence),
            "{:?}",
            old.reasons
        );
        let check = old.checks.iter().find(|x| x.key == "old");
        assert!(
            check.is_some_and(|x| !x.judged && x.outcome == Outcome::Worse),
            "{check:?}"
        );
        // Without stages in the map, the beta's drop fails the release.
        let plain = MAP
            .replace("    stage: beta\n", "")
            .replace("    stage: retiring\n", "");
        let r = judged(
            &plain,
            &before,
            &[("core", 400, 300), ("lab", 400, 120), ("old", 400, 300)],
        );
        assert_eq!(r.verdict, Some(Verdict::Regressed), "{:?}", r.reasons);
    }
}
