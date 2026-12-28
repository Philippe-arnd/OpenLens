//! The value number: task completion, or the share of sessions with a
//! completed task.

use serde::Serialize;

use crate::ranges;

/// The value number of a period or a release (#1034, D-165).
///
/// With success events in the map, it is the **task completion rate**: a
/// task is started by a session that uses a feature with a success event
/// (one per session and feature), and completed when that session reaches
/// the feature's success event. Without success events, it is the **share
/// of sessions with a completed task** (any feature use), the release
/// verdict's unit. Both leave out a session still open (D-252), and both
/// are proportions, judged with the two-proportion test.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct TaskValue {
    /// Tasks started, or sessions that are over without success events.
    pub started: i64,
    /// Of those, completed (sessions with a completed task without success
    /// events).
    pub completed: i64,
    /// Whether this is the task completion rate (the map declares success
    /// events) rather than the share of sessions with a completed task.
    pub completion: bool,
    /// `completed / started`; none with nothing started.
    pub rate: Option<f64>,
    /// The 95% range of `rate` (#1097, D-240).
    pub rate_range: Option<ranges::Range>,
}

impl TaskValue {
    /// From its counts.
    #[must_use]
    pub fn new(started: i64, completed: i64, completion: bool) -> Self {
        let started = started.max(0);
        let completed = completed.clamp(0, started);
        Self {
            started,
            completed,
            completion,
            rate: (started > 0).then_some(completed as f64 / started as f64),
            rate_range: ranges::Range::of(completed, started),
        }
    }

    /// What it is, as a tile or a check names it.
    #[must_use]
    pub fn label(&self) -> &'static str {
        if self.completion {
            "Task completion"
        } else {
            "Sessions with a completed task"
        }
    }
}
