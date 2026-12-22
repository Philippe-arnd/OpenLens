//! What only the people who built a feature know (#1080, D-172): how often
//! it should serve its users (`cadence`), where it is in its life
//! (`stage`) and what users call it (`says`). Each one changes how its
//! numbers are read: a monthly report is not unused after two quiet
//! weeks, a beta does not fail a release like a core flow, and a feature
//! on its way out raises no alarm when its use falls.

use crate::{Feature, Issue, err, warn};

/// How often a feature should serve its users: the values of `cadence`.
pub const CADENCES: &[&str] = &["daily", "weekly", "monthly", "occasional"];
/// Where a feature is in its life: the values of `stage` (absent: `live`).
pub const STAGES: &[&str] = &["beta", "live", "retiring"];
/// Most entries in a feature's `says`.
pub const MAX_SAYS: usize = 10;
/// Longest entry in a feature's `says`, in characters.
pub const MAX_SAY_CHARS: usize = 40;

impl Feature {
    /// Whether it is in beta: its regressions alone give a low-confidence
    /// release verdict.
    #[must_use]
    pub fn is_beta(&self) -> bool {
        self.stage.as_deref() == Some("beta")
    }

    /// Whether it is on its way out: its fall in use is expected, and its
    /// success rate is shown in release verdicts, not judged.
    #[must_use]
    pub fn is_retiring(&self) -> bool {
        self.stage.as_deref() == Some("retiring")
    }
}

/// The `cadence`, `stage` and `says` of feature `f`, at path `p`
/// (`features[3]`). The words go into model prompts, one line each in a
/// tab-separated table, so no control character is accepted.
pub(crate) fn validate(f: &Feature, p: &str, v: &mut Vec<Issue>) {
    if let Some(c) = &f.cadence
        && !CADENCES.contains(&c.as_str())
    {
        v.push(err(
            format!("{p}.cadence"),
            format!(
                "`{c}` is not a cadence: say how often the feature should serve its users, `daily`, `weekly`, `monthly` or `occasional`"
            ),
        ));
    }
    if let Some(s) = &f.stage
        && !STAGES.contains(&s.as_str())
    {
        v.push(err(
            format!("{p}.stage"),
            format!("`{s}` is not a stage: `beta`, `live` or `retiring` (leave it out when live)"),
        ));
    }
    if f.says.len() > MAX_SAYS {
        v.push(err(
            format!("{p}.says"),
            format!("at most {MAX_SAYS} words or short phrases: keep the ones users say most"),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for (j, w) in f.says.iter().enumerate() {
        if w.trim().is_empty()
            || w.chars().count() > MAX_SAY_CHARS
            || w.chars().any(char::is_control)
        {
            v.push(err(
                format!("{p}.says[{j}]"),
                format!(
                    "a word or short phrase users say, 1-{MAX_SAY_CHARS} characters on one line: `my calendar`"
                ),
            ));
        } else if !seen.insert(w.trim().to_lowercase()) {
            v.push(warn(
                format!("{p}.says[{j}]"),
                format!("`{w}` is listed twice"),
            ));
        }
    }
}
