//! Quality targets per feature (#1078, D-173): the bar a feature is held
//! to, on measures OpenLens computes for it. Feature health judges a
//! feature against its targets where it has them, and with D-169's fixed
//! rules otherwise. A target may be looser or stricter than the default:
//! a checkout and a settings page do not deserve the same bar.

use serde::{Deserialize, Serialize};

use crate::{Feature, Issue, err};

/// The slowest p75 a speed target may name, in milliseconds.
pub const MAX_TARGET_MS: f64 = 60_000.0;

/// A feature's quality targets, each optional. Shares go from 0 to 1,
/// times are milliseconds, the rating goes from 1 to 5.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Targets {
    /// At least this share of the sessions that used it reach its success
    /// event (task completion, D-165). Needs a success event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion: Option<f64>,
    /// At least this share of the sessions that used it have no error on
    /// its pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_free_sessions: Option<f64>,
    /// At most this main content time (LCP) at p75 on each of its pages,
    /// in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lcp_p75_ms: Option<f64>,
    /// At most this response time to an interaction (INP) at p75 on each
    /// of its pages, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inp_p75_ms: Option<f64>,
    /// At least this mean rating from its users, from 1 to 5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<f64>,
}

impl Targets {
    /// Whether no target is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Each target set, as its key in the map and its value, in the
    /// map's order.
    #[must_use]
    pub fn entries(&self) -> Vec<(&'static str, f64)> {
        [
            ("completion", self.completion),
            ("error_free_sessions", self.error_free_sessions),
            ("lcp_p75_ms", self.lcp_p75_ms),
            ("inp_p75_ms", self.inp_p75_ms),
            ("rating", self.rating),
        ]
        .into_iter()
        .filter_map(|(k, v)| Some((k, v?)))
        .collect()
    }
}

/// The `targets` of feature `f`, at path `p` (`features[3]`): shares
/// above 0 and at most 1, times from 1 ms to [`MAX_TARGET_MS`], a rating
/// from 1 to 5, and `completion` only with a success event.
pub(crate) fn validate(f: &Feature, p: &str, v: &mut Vec<Issue>) {
    let t = &f.targets;
    for (name, x) in [
        ("completion", t.completion),
        ("error_free_sessions", t.error_free_sessions),
    ] {
        if let Some(x) = x
            && (x.is_nan() || x <= 0.0 || x > 1.0)
        {
            v.push(err(
                format!("{p}.targets.{name}"),
                "a share above 0 and at most 1: `0.8` for 80%",
            ));
        }
    }
    for (name, x) in [("lcp_p75_ms", t.lcp_p75_ms), ("inp_p75_ms", t.inp_p75_ms)] {
        if let Some(x) = x
            && !(1.0..=MAX_TARGET_MS).contains(&x)
        {
            v.push(err(
                format!("{p}.targets.{name}"),
                "milliseconds at p75, from 1 to 60000: `2500`",
            ));
        }
    }
    if let Some(r) = t.rating
        && !(1.0..=5.0).contains(&r)
    {
        v.push(err(
            format!("{p}.targets.rating"),
            "a mean rating from 1 to 5: `4`",
        ));
    }
    if t.completion.is_some() && f.success.is_none() {
        v.push(err(
            format!("{p}.targets.completion"),
            "completion needs a success event: add the feature's `success:` or drop this target",
        ));
    }
}
