//! The value of a KPI in each release, with the name of the release: two of
//! them can come on the same day.

use serde::Serialize;

use super::Weekly;
use crate::{FullBoard, ReleaseRow};

/// The value of a KPI in one release.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReleasePoint {
    /// Release name.
    pub release: String,
    /// The day it first came (YYYY-MM-DD), in the zone of the reader.
    pub day: String,
    /// In KPI units.
    pub value: f64,
}

/// The value of `kpi` in each release, the oldest first; empty for a KPI that
/// is not read by release.
#[must_use]
pub fn release_points(b: &FullBoard, w: &Weekly, kpi: &str) -> Vec<ReleasePoint> {
    if kpi == "performance" {
        return w.home.releases.clone();
    }
    of_board(b, kpi)
}

/// Those that the board gives.
pub(super) fn of_board(b: &FullBoard, kpi: &str) -> Vec<ReleasePoint> {
    let value = |r: &ReleaseRow| match kpi {
        "task_completion" => r.value.rate.filter(|_| r.value.completion),
        _ if r.sessions <= 0 => None,
        "error_rate" => Some(r.error_rate),
        "bounce_rate" => Some(r.bounce_rate),
        "avg_secs" => Some(r.avg_secs),
        "tasks_per_session" => Some(r.tasks_per_session),
        _ => None,
    };
    let point = |r: &ReleaseRow| {
        Some(ReleasePoint {
            release: r.release.clone(),
            day: r.first_seen.get(..10).unwrap_or(&r.first_seen).to_owned(),
            value: value(r)?,
        })
    };
    b.detail.releases.iter().rev().filter_map(point).collect()
}

/// The points as (day, value).
pub(super) fn series(points: Vec<ReleasePoint>) -> Vec<(String, f64)> {
    points.into_iter().map(|p| (p.day, p.value)).collect()
}
