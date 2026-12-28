//! The slow pages card. Moved out of `insights.rs` as is (file length).

use super::{Insight, MIN_GROUP};

/// Slow pages, from the vitals already on the board. The next step is the
/// vital's first action (#408), that of its heaviest part when known.
pub(crate) fn slow_pages(vitals: &[crate::Vital], why: &[crate::VitalReport]) -> Option<Insight> {
    let v = vitals
        .iter()
        .find(|v| v.rating == "poor" && v.samples >= MIN_GROUP)?;
    let report = why.iter().find(|r| r.name == v.name);
    let first = report
        .and_then(crate::VitalReport::first_action)
        .or_else(|| {
            crate::vitals_guide(&v.name)
                .and_then(|g| g.causes.first())
                .and_then(|c| c.actions.first().copied())
        })
        .unwrap_or("Trim images, scripts and blocking requests.");
    // The guilty element and its page when the SDK named one (#467), else
    // the worst page.
    let worst = match report.and_then(|r| r.elements.first()) {
        Some(c) => format!(" Start with {} on {}.", c.element, c.path),
        None => report
            .and_then(|r| r.worst_pages.first())
            .map_or_else(String::new, |p| format!(" Start with {}.", p.path)),
    };
    // Where the slow first bytes went (#958), in numbers.
    let where_ = report
        .and_then(|r| r.ttfb.as_ref())
        .map_or_else(String::new, |t| format!(". {}", t.sentence()));
    Some(Insight {
        kind: "slow_pages",
        title: format!(
            "Pages feel slow: {} p75 is {}",
            v.name,
            crate::vitals::show(&v.name, v.p75)
        ),
        evidence: format!(
            "{} measurements in the last 7 days, rated poor{where_}",
            v.samples
        ),
        next_step: format!("{first}{worst}"),
        score: (v.samples as f64).sqrt() * 0.5,
        subject: v.name.clone(),
        figure: None,
        app_outcomes: Vec::new(),
        sessions: Vec::new(),
    })
}
