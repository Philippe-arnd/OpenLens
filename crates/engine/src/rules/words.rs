//! A rule in plain words (`No event for 2 h, Mon to Fri, 8 to 19`): what
//! its page, its alert and the agent read.

use super::hours::DAYS;
use super::{Against, Condition, Measure, Rule};
use crate::shares;

/// The days in words, Monday first.
const DAY_WORDS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// Minutes in words: `45 min`, `2 h`, `1 h 30 min`, `3 days`.
#[must_use]
pub fn duration(minutes: u32) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    if minutes >= 2880 && minutes % 1440 == 0 {
        format!("{} days", minutes / 1440)
    } else if m == 0 && h > 0 {
        format!("{h} h")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

/// A number without a useless fraction.
#[must_use]
pub fn number(v: f64) -> String {
    if v.fract().abs() < 1e-9 && v.abs() < 1e15 {
        format!("{v:.0}")
    } else if v.abs() < 1.0 {
        format!("{v:.3}").trim_end_matches('0').to_owned()
    } else {
        format!("{v:.1}")
    }
}

impl Measure {
    /// A value of this measure with its unit.
    #[must_use]
    pub fn show(self, v: f64, subject: Option<&str>) -> String {
        let n = number(v);
        match self {
            Self::ErrorSessions
            | Self::Route5xx
            | Self::DependencyFailures
            | Self::JobGap
            | Self::JobTime
            | Self::Completion
            | Self::ErrorFreeSessions => format!("{n}%"),
            Self::RouteP95 | Self::FeatureLcp | Self::FeatureInp => format!("{n} ms"),
            Self::Rating => format!("{n} of 5"),
            Self::WebVital if subject != Some("CLS") => format!("{n} ms"),
            Self::ErrorBudget if n == "1" => "1 day".into(),
            Self::ErrorBudget => format!("{n} days"),
            _ => n,
        }
    }

    /// A measured value with its unit: a share by the rounding rule of
    /// every page, beside the rule's `limit` when it is compared with one.
    #[must_use]
    pub fn read(self, v: f64, limit: Option<f64>, subject: Option<&str>) -> String {
        if !self.percent() {
            return self.show(v, subject);
        }
        limit.map_or_else(
            || shares::words(v / 100.0),
            |l| shares::beside(v / 100.0, l / 100.0),
        )
    }

    /// What it measures, of `subject`, in words.
    #[must_use]
    pub fn words(self, subject: Option<&str>) -> String {
        let s = subject.unwrap_or("…");
        match self {
            Self::Events => "Events".into(),
            Self::ActiveUsers => "Active users".into(),
            Self::ErrorSessions => "Sessions with an error".into(),
            Self::FailedRequests => "People who met a failed request or an error".into(),
            Self::Route5xx => subject.map_or_else(
                || "Requests answered 5xx on any route".into(),
                |s| format!("Requests answered 5xx on {s}"),
            ),
            Self::RouteP95 => subject.map_or_else(
                || "Response time (p95) of any route".into(),
                |s| format!("Response time (p95) of {s}"),
            ),
            Self::RouteRequests => format!("Requests to {s}"),
            Self::DependencyFailures => subject.map_or_else(
                || "Failed calls to any external host".into(),
                |s| format!("Failed calls to {s}"),
            ),
            Self::SuccessEvent => format!("Successes of {s}"),
            Self::WebVital => format!("{s} at p75"),
            Self::ErrorBudget => "Error budget left at the last day's rate".into(),
            Self::NewError => "People who meet a new error".into(),
            Self::JobGap => format!(
                "Time since the last check-in of {}",
                subject.unwrap_or("any job")
            ),
            Self::JobTime => format!("Last run of {}", subject.unwrap_or("any job")),
            Self::Completion => format!("Task completion of {s}"),
            Self::ErrorFreeSessions => format!("Sessions without an error on {s}"),
            Self::FeatureLcp => format!("Main content shown (LCP, p75) on the slowest page of {s}"),
            Self::FeatureInp => {
                format!("Response to a click (INP, p75) on the slowest page of {s}")
            }
            Self::Rating => format!("Mean rating of {s}"),
        }
    }

    /// `No event`, `No success of checkout`: the words of silence.
    fn nothing(self, subject: Option<&str>) -> String {
        let s = subject.unwrap_or("…");
        match self {
            Self::Events => "No event".into(),
            Self::ActiveUsers => "No active user".into(),
            Self::RouteRequests => format!("No request to {s}"),
            Self::SuccessEvent => format!("No success of {s}"),
            _ => format!("{}: nothing", self.words(subject)),
        }
    }
}

impl Against {
    /// The period, in words.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::Previous => "the period just before",
            Self::Day => "the same time the day before",
            Self::Week => "the same time a week before",
        }
    }
}

/// `Mon to Fri`, `Sat, Sun`: the days in words.
pub(super) fn days(list: &[String]) -> String {
    let on: Vec<usize> = DAYS
        .iter()
        .enumerate()
        .filter(|(_, d)| list.iter().any(|x| x.as_str() == **d))
        .map(|(i, _)| i)
        .collect();
    let word = |i: &usize| DAY_WORDS.get(*i).copied().unwrap_or_default();
    match (on.first(), on.last()) {
        (Some(a), Some(b)) if on.len() > 2 && b - a + 1 == on.len() => {
            format!("{} to {}", word(a), word(b))
        }
        _ => on.iter().map(word).collect::<Vec<_>>().join(", "),
    }
}

impl Rule {
    /// The rule in plain words, without its wait and its sample.
    #[must_use]
    pub fn words(&self) -> String {
        let subject = self.subject.as_deref();
        let over = duration(self.window_minutes);
        let value = || match self.value {
            Some(v) => self.measure.show(v, subject),
            None => "a value to choose".to_owned(),
        };
        let share = || match self.value {
            Some(v) => format!("{}%", number(v)),
            None => "a share to choose".to_owned(),
        };
        let what = self.measure.words(subject);
        let mut out = match (self.measure, self.condition) {
            (Measure::ErrorBudget, _) => format!("{what} below {}", value()),
            (Measure::NewError, _) => format!("{what}: more than {}", value()),
            (Measure::JobGap, _) => format!("{what} above {} of its usual gap", value()),
            (Measure::JobTime, _) => format!("{what} above {} of its usual time", value()),
            (m, Condition::Nothing) => format!("{} for {over}", m.nothing(subject)),
            (_, Condition::Above) => format!("{what} above {} over {over}", value()),
            (_, Condition::Below) => format!("{what} below {} over {over}", value()),
            (_, Condition::Rises) => format!(
                "{what} up by more than {} over {over}, against {}",
                share(),
                self.against.words()
            ),
            (_, Condition::Falls) => format!(
                "{what} down by more than {} over {over}, against {}",
                share(),
                self.against.words()
            ),
        };
        if !self.days.is_empty() {
            out.push_str(&format!(", {}", days(&self.days)));
        }
        if let (Some(a), Some(b)) = (self.from_hour, self.to_hour) {
            out.push_str(&format!(", {a} to {b}"));
        }
        if let Some(tz) = &self.tz
            && (!self.days.is_empty() || self.from_hour.is_some())
        {
            out.push_str(&format!(" ({tz})"));
        }
        out
    }
}
