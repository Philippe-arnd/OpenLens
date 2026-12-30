//! What a goal's target, deadline and guardrails must be, when it is set
//! and when it is changed.

use chrono::NaiveDate;

use super::{Evaluated, NewGuardrail, refusal};
use crate::goals;

/// Refuse a target that its KPI cannot reach.
pub(super) fn target(v: f64, share: bool) -> Result<(), String> {
    if !v.is_finite() || v < 0.0 || (share && v > 1.0) {
        return Err("The target is out of range.".into());
    }
    Ok(())
}

/// The last day: `day`, or the one reckoned for a number of releases, from
/// the first-seen days `seen` of those before.
pub(super) fn deadline(
    releases: Option<u32>,
    day: Option<&str>,
    seen: &[String],
    today: NaiveDate,
) -> Result<NaiveDate, String> {
    let deadline = match (releases.filter(|n| *n > 0), day.filter(|d| !d.is_empty())) {
        (Some(n), _) => goals::deadline_in_releases(seen, n.min(50), today)
            .ok_or("A deadline in releases needs at least two releases seen.")?,
        (None, Some(d)) => NaiveDate::parse_from_str(d, "%Y-%m-%d")
            .map_err(|_| "The deadline is a date (YYYY-MM-DD).")?,
        (None, None) => return Err("Give a deadline, or a number of releases.".into()),
    };
    if deadline <= today || deadline > today + chrono::Duration::days(3 * 366) {
        return Err("The deadline is a date in the next three years.".into());
    }
    Ok(deadline)
}

/// The guardrails of a goal on `kpi`: three at most, one on each KPI.
pub(super) fn guardrails(
    ev: &Evaluated,
    kpi: &str,
    given: Vec<NewGuardrail>,
) -> Result<Vec<goals::Guardrail>, String> {
    let mut out: Vec<goals::Guardrail> = Vec::new();
    for NewGuardrail { kpi: k, limit } in given.into_iter().take(3) {
        if k.is_empty() || k == kpi {
            continue;
        }
        if out.iter().any(|g| g.kpi == k) {
            return Err(format!("Give one guardrail on `{k}`, with one limit."));
        }
        let Some(gc) = ev.choices.iter().find(|x| x.kpi == k) else {
            return Err(format!("The guardrail: {}", refusal(ev, &k)));
        };
        let limit =
            limit.unwrap_or_else(|| goals::Guardrail::suggested(gc.current, gc.up, gc.share));
        if !limit.is_finite() || limit < 0.0 || (gc.share && limit > 1.0) {
            return Err(format!("The limit of `{k}` is out of range."));
        }
        out.push(goals::Guardrail {
            kpi: k,
            limit,
            up: gc.up,
        });
    }
    Ok(out)
}
