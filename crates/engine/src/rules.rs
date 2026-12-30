//! Alert rules (#1139, D-201): what the owner and their agent want to be
//! told about, in values they chose. OpenLens measures and runs the rules;
//! it holds no threshold of its own (D-200).
//!
//! A [`Rule`] names a [`Measure`] of a closed list, a [`Condition`], a
//! window, and optionally hours, days and their time zone ([`hours`]).
//! There is no SQL in a rule: [`read`] builds one read per measure from
//! the rules due, [`pass`] runs them every five minutes and opens or
//! closes the incident `rule:<key>`. [`replay`] says how often a rule would
//! have fired over the history, and [`drafts`] proposes rules from it.
//! [`upgrade`] turned the alerts of before the rules into drafts. The
//! commands are [`crate::commands::rules`].

use serde::{Deserialize, Serialize};

pub mod drafts;
pub mod features;
pub mod gauge;
pub mod hours;
mod jobs;
pub mod pass;
pub mod points;
pub(crate) mod read;
pub mod replay;
pub mod upgrade;
pub mod words;

#[cfg(test)]
mod tests;

/// Rules a project may have, drafts and paused ones included.
pub const MAX_RULES: usize = 50;
/// The shortest window, in minutes: rules run every five.
pub const MIN_WINDOW: u32 = 5;
/// The longest window, in minutes: seven days.
pub const MAX_WINDOW: u32 = 7 * 1440;
/// The longest wait before announcing, in minutes: a day.
pub const MAX_WAIT: u32 = 1440;
/// The longest key, subject and title.
pub const MAX_KEY: usize = 80;
/// The longest subject, in bytes (the longest value a query binds).
pub const MAX_SUBJECT: usize = openlens_sqlgen::MAX_VALUE;
/// The prefix of a rule's incident.
pub const PREFIX: &str = "rule:";

/// What a rule measures: production only, over its window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// Events received.
    #[default]
    Events,
    /// People who used the app, counted as on the board.
    ActiveUsers,
    /// Percent of the sessions that met an error.
    ErrorSessions,
    /// People who met a failed request or an error.
    FailedRequests,
    /// Percent of a route's requests answered 5xx.
    #[serde(rename = "route_5xx")]
    Route5xx,
    /// A route's 95th percentile, in milliseconds.
    RouteP95,
    /// Requests a route received.
    RouteRequests,
    /// Percent of the calls to an external host that failed.
    DependencyFailures,
    /// Success events of a feature of the map.
    SuccessEvent,
    /// A Web Vital at p75 (milliseconds; CLS has no unit).
    WebVital,
    /// Days before the error budget of production is spent, at the last
    /// day's rate.
    ErrorBudget,
    /// People hit by an error group never seen before.
    NewError,
    /// Time since a job's last check-in, in percent of its gap: the one it
    /// declared, or its usual one.
    JobGap,
    /// A job's last run, in percent of its usual duration.
    JobTime,
    /// Share of the sessions that used a feature and reached its success
    /// event, in percent. Read 30 minutes late: a session counts once it is
    /// over (D-252).
    Completion,
    /// Share of the sessions that used a feature and met no error on its
    /// pages, in percent.
    ErrorFreeSessions,
    /// p75 of the main content time (LCP) on the slowest page of a
    /// feature.
    #[serde(rename = "feature_lcp_p75")]
    FeatureLcp,
    /// p75 of the response time to an interaction (INP) on the slowest
    /// page of a feature.
    #[serde(rename = "feature_inp_p75")]
    FeatureInp,
    /// Mean rating of a feature by its users, 1 to 5.
    Rating,
}

/// Every measure, in the order lists show them.
pub const MEASURES: &[Measure] = &[
    Measure::Events,
    Measure::ActiveUsers,
    Measure::ErrorSessions,
    Measure::FailedRequests,
    Measure::Route5xx,
    Measure::RouteP95,
    Measure::RouteRequests,
    Measure::DependencyFailures,
    Measure::SuccessEvent,
    Measure::WebVital,
    Measure::ErrorBudget,
    Measure::NewError,
    Measure::JobGap,
    Measure::JobTime,
    Measure::Completion,
    Measure::ErrorFreeSessions,
    Measure::FeatureLcp,
    Measure::FeatureInp,
    Measure::Rating,
];

/// What a measure's subject is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// It takes none.
    None,
    /// `METHOD /route`; none given: each route, and the worst one counts.
    AnyRoute,
    /// `METHOD /route`, required.
    Route,
    /// A host; none given: each host, and the worst one counts.
    AnyHost,
    /// A job; none given: each job, and the worst one counts.
    AnyJob,
    /// A feature key of the map, required.
    Feature,
    /// `LCP`, `INP`, `CLS`, `FCP` or `TTFB`, required.
    Vital,
}

/// The Web Vitals a rule may name.
pub const VITALS: [&str; 5] = ["LCP", "INP", "CLS", "FCP", "TTFB"];

impl Measure {
    /// What its subject is.
    #[must_use]
    pub fn subject(self) -> Subject {
        match self {
            Self::Events
            | Self::ActiveUsers
            | Self::ErrorSessions
            | Self::FailedRequests
            | Self::ErrorBudget
            | Self::NewError => Subject::None,
            Self::Route5xx | Self::RouteP95 => Subject::AnyRoute,
            Self::RouteRequests => Subject::Route,
            Self::DependencyFailures => Subject::AnyHost,
            Self::JobGap | Self::JobTime => Subject::AnyJob,
            Self::SuccessEvent
            | Self::Completion
            | Self::ErrorFreeSessions
            | Self::FeatureLcp
            | Self::FeatureInp
            | Self::Rating => Subject::Feature,
            Self::WebVital => Subject::Vital,
        }
    }

    /// It is one of a feature's `targets` in the map, read with the map's
    /// rules ([`features`]).
    #[must_use]
    pub fn by_feature(self) -> bool {
        matches!(
            self,
            Self::Completion
                | Self::ErrorFreeSessions
                | Self::FeatureLcp
                | Self::FeatureInp
                | Self::Rating
        )
    }

    /// It is a count of things that happen, so it can be nothing.
    #[must_use]
    pub fn counts(self) -> bool {
        matches!(
            self,
            Self::Events | Self::ActiveUsers | Self::RouteRequests | Self::SuccessEvent
        )
    }

    /// What its sample is (`sessions`, `requests`…); none for a measure
    /// that is itself the count.
    #[must_use]
    pub fn sample(self) -> Option<&'static str> {
        match self {
            Self::ErrorSessions | Self::Completion | Self::ErrorFreeSessions => Some("sessions"),
            Self::FailedRequests => Some("people"),
            Self::Route5xx | Self::RouteP95 => Some("requests"),
            Self::DependencyFailures => Some("calls"),
            Self::WebVital | Self::FeatureLcp | Self::FeatureInp => Some("measurements"),
            Self::Rating => Some("ratings"),
            Self::JobGap | Self::JobTime => Some("check-ins"),
            Self::Events
            | Self::ActiveUsers
            | Self::RouteRequests
            | Self::SuccessEvent
            | Self::ErrorBudget
            | Self::NewError => None,
        }
    }

    /// It is read from what OpenLens keeps, as it stands at the check: the
    /// rule's window does not matter.
    #[must_use]
    pub fn at_once(self) -> bool {
        matches!(self, Self::ErrorBudget | Self::JobGap | Self::JobTime)
    }

    /// Its value is a percentage, 100 at most.
    #[must_use]
    pub fn percent(self) -> bool {
        matches!(
            self,
            Self::ErrorSessions
                | Self::Route5xx
                | Self::DependencyFailures
                | Self::Completion
                | Self::ErrorFreeSessions
        )
    }

    /// Its name in a rule (`route_5xx`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Events => "events",
            Self::ActiveUsers => "active_users",
            Self::ErrorSessions => "error_sessions",
            Self::FailedRequests => "failed_requests",
            Self::Route5xx => "route_5xx",
            Self::RouteP95 => "route_p95",
            Self::RouteRequests => "route_requests",
            Self::DependencyFailures => "dependency_failures",
            Self::SuccessEvent => "success_event",
            Self::WebVital => "web_vital",
            Self::ErrorBudget => "error_budget",
            Self::NewError => "new_error",
            Self::JobGap => "job_gap",
            Self::JobTime => "job_time",
            Self::Completion => "completion",
            Self::ErrorFreeSessions => "error_free_sessions",
            Self::FeatureLcp => "feature_lcp_p75",
            Self::FeatureInp => "feature_inp_p75",
            Self::Rating => "rating",
        }
    }
}

/// When a rule fires.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    /// The measure is above `value`.
    #[default]
    Above,
    /// The measure is below `value`.
    Below,
    /// Nothing happened during the window.
    Nothing,
    /// The measure is more than `value` percent above the period named by
    /// `against`.
    Rises,
    /// The measure is more than `value` percent below it.
    Falls,
}

impl Condition {
    /// It compares with another period.
    #[must_use]
    pub fn compares(self) -> bool {
        matches!(self, Self::Rises | Self::Falls)
    }

    /// Its name in a rule.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Above => "above",
            Self::Below => "below",
            Self::Nothing => "nothing",
            Self::Rises => "rises",
            Self::Falls => "falls",
        }
    }
}

/// The period a change is measured against.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Against {
    /// The same length just before.
    Previous,
    /// The same time the day before.
    Day,
    /// The same time and weekday, a week before.
    #[default]
    Week,
}

impl Against {
    /// Its name in a rule.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Previous => "previous",
            Self::Day => "day",
            Self::Week => "week",
        }
    }
}

/// Where a rule stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Proposed: never evaluated, never sends.
    #[default]
    Draft,
    /// Evaluated.
    Active,
    /// Not evaluated, until `paused_until` when it is given.
    Paused,
    /// A draft someone refused.
    Dismissed,
}

impl State {
    /// Its name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Dismissed => "dismissed",
        }
    }
}

/// One rule, as stored and as the API takes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    /// Where it stands.
    pub state: State,
    /// What it measures.
    pub measure: Measure,
    /// Of what: a route, a host, a feature, a Web Vital.
    pub subject: Option<String>,
    /// When it fires.
    pub condition: Condition,
    /// The value of the condition. None: to complete with the owner; such
    /// a rule stays a draft.
    pub value: Option<f64>,
    /// What a change is measured against.
    pub against: Against,
    /// The window measured, in minutes.
    pub window_minutes: u32,
    /// The least sample a verdict needs (sessions, requests, calls…);
    /// 0: none asked.
    pub min_sample: u32,
    /// First hour of the day it watches (0 to 23), in `tz`.
    pub from_hour: Option<u8>,
    /// End of the hours it watches (1 to 24, not included); at or before
    /// `from_hour`, the hours go past midnight.
    pub to_hour: Option<u8>,
    /// Days it watches (`mon` to `sun`); empty: every day.
    pub days: Vec<String>,
    /// The time zone of its hours and days: a project owns none (D-137).
    pub tz: Option<String>,
    /// Minutes it must keep firing before it is announced.
    pub wait_minutes: u32,
    /// Quiet hours never hold it.
    pub urgent: bool,
    /// End of the pause (Unix seconds); none: until resumed.
    pub paused_until: Option<i64>,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            state: State::Draft,
            measure: Measure::Events,
            subject: None,
            condition: Condition::Above,
            value: None,
            against: Against::Week,
            window_minutes: 60,
            min_sample: 0,
            from_hour: None,
            to_hour: None,
            days: Vec::new(),
            tz: None,
            wait_minutes: 0,
            urgent: false,
            paused_until: None,
        }
    }
}

/// The incident of the rule `key`.
#[must_use]
pub fn incident(key: &str) -> String {
    format!("{PREFIX}{key}")
}

/// The key of a rule's incident (`rule:<key>`, or `rule:<key>:<error>`
/// for a new error).
#[must_use]
pub fn key_of(incident: &str) -> Option<&str> {
    let rest = incident.strip_prefix(PREFIX)?;
    Some(rest.split_once(':').map_or(rest, |(k, _)| k))
}

/// Check a key: lower-case letters, digits, `-`, `_` and `.`.
///
/// # Errors
/// What is wrong, for the person.
pub fn check_key(key: &str) -> Result<(), String> {
    let ok = !key.is_empty()
        && key.len() <= MAX_KEY
        && key.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.')
        });
    if ok {
        Ok(())
    } else {
        Err(format!(
            "a rule's key is 1 to {MAX_KEY} of a-z, 0-9, -, _ and ."
        ))
    }
}

impl Rule {
    /// The rule stored as `json`.
    #[must_use]
    pub fn parse(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }

    /// Where it stands at `now`: a pause that ended makes it active again.
    #[must_use]
    pub fn state_at(&self, now: i64) -> State {
        match self.state {
            State::Paused if self.paused_until.is_some_and(|t| t <= now) => State::Active,
            s => s,
        }
    }

    /// Trim its texts and put its days in the order of the week.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        let clean = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        self.subject = clean(self.subject);
        if self.measure.subject() == Subject::Vital {
            self.subject = self.subject.map(|s| s.to_ascii_uppercase());
        }
        self.tz = clean(self.tz);
        let given: Vec<String> = self
            .days
            .iter()
            .map(|d| d.trim().to_ascii_lowercase())
            .collect();
        // An unknown day is kept, for `validate` to name it.
        let mut days: Vec<String> = hours::DAYS
            .iter()
            .filter(|d| given.iter().any(|g| g.as_str() == **d))
            .map(|d| (*d).to_owned())
            .collect();
        days.extend(
            given
                .into_iter()
                .filter(|g| !g.is_empty() && !hours::DAYS.contains(&g.as_str())),
        );
        self.days = if days.len() == 7 { Vec::new() } else { days };
        if self.state != State::Paused {
            self.paused_until = None;
        }
        self
    }

    /// Check a normalized rule before it is stored. A draft may miss its
    /// value; an active or a paused rule is complete.
    ///
    /// # Errors
    /// What is wrong, for the person.
    pub fn validate(&self) -> Result<(), String> {
        self.check_subject()?;
        self.check_condition()?;
        self.check_window()?;
        if self.wait_minutes > MAX_WAIT {
            return Err(format!("wait_minutes: at most {MAX_WAIT} (a day)"));
        }
        if self.wait_minutes > 0 && self.measure == Measure::NewError {
            return Err("wait_minutes: a new error is announced at once".into());
        }
        if self.min_sample > 0 && self.measure.sample().is_none() && !self.condition.compares() {
            return Err(format!(
                "min_sample: {} is a count, it has no sample; leave it at 0",
                self.measure.as_str()
            ));
        }
        if self.min_sample > 1_000_000 {
            return Err("min_sample: at most 1000000".into());
        }
        Ok(())
    }

    fn check_subject(&self) -> Result<(), String> {
        let given = self.subject.as_deref();
        if let Some(s) = given
            && openlens_sqlgen::checked(s).is_err()
        {
            return Err(format!("subject: one line of at most {MAX_SUBJECT} bytes"));
        }
        let name = self.measure.as_str();
        match (self.measure.subject(), given) {
            (Subject::None, Some(_)) => Err(format!("subject: {name} takes none")),
            (Subject::Route, None) => Err(format!(
                "subject: name the route of {name}, as in `POST /api/orders`"
            )),
            (Subject::Route | Subject::AnyRoute, Some(s))
                if s.split_once(' ').is_none_or(|(m, r)| {
                    m.is_empty()
                        || !m.bytes().all(|b| b.is_ascii_uppercase())
                        || !r.starts_with('/')
                }) =>
            {
                Err("subject: a route is its method and its path, as in `POST /api/orders`".into())
            }
            (Subject::AnyHost, Some(s))
                if !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._:[]-".contains(&b)) =>
            {
                Err("subject: a host name only, as in `api.stripe.com`".into())
            }
            (Subject::AnyRoute | Subject::AnyHost, None) if self.condition.compares() => {
                Err("subject: name the route or the host to compare over time".into())
            }
            (Subject::AnyJob, Some(s)) if crate::commands::jobs::valid_slug(s).is_err() => {
                Err("subject: a job, by the name it checks in with".into())
            }
            (Subject::Feature, None) => {
                Err("subject: name the feature, by its key in the feature map".into())
            }
            (Subject::Vital, s) if !s.is_some_and(|s| VITALS.contains(&s)) => {
                Err(format!("subject: one of {}", VITALS.join(", ")))
            }
            _ => Ok(()),
        }
    }

    fn check_condition(&self) -> Result<(), String> {
        let name = self.measure.as_str();
        match (self.measure, self.condition) {
            (m, Condition::Nothing) if !m.counts() => {
                return Err(format!(
                    "condition: nothing is for a count (events, active_users, route_requests, success_event), not {name}"
                ));
            }
            (Measure::ErrorBudget, c) if c != Condition::Below => {
                return Err("condition: error_budget is `below` a number of days left".into());
            }
            (Measure::JobGap | Measure::JobTime, c) if c != Condition::Above => {
                return Err(format!(
                    "condition: {name} is `above` a percentage of what is usual"
                ));
            }
            (Measure::NewError, c) if c != Condition::Above => {
                return Err("condition: new_error is `above` a number of people".into());
            }
            _ => {}
        }
        match self.value {
            _ if self.condition == Condition::Nothing => {
                if self.value.is_some() {
                    return Err("value: nothing takes none; its duration is window_minutes".into());
                }
            }
            None if matches!(self.state, State::Active | State::Paused) => {
                return Err(
                    "value: this rule has none yet; ask the owner what counts for this app".into(),
                );
            }
            None => {}
            Some(v) if !v.is_finite() || !(0.0..=1e12).contains(&v) => {
                return Err("value: a number from 0 up".into());
            }
            Some(v) if self.measure.percent() && !self.condition.compares() && v > 100.0 => {
                return Err(format!("value: {name} is a percentage, 0 to 100"));
            }
            Some(v) if self.measure == Measure::Rating && !self.condition.compares() && v > 5.0 => {
                return Err("value: a mean rating is from 1 to 5".into());
            }
            Some(v) if self.condition == Condition::Falls && v >= 100.0 => {
                return Err("value: nothing falls by 100 percent or more; use `nothing`".into());
            }
            Some(_) => {}
        }
        Ok(())
    }

    fn check_window(&self) -> Result<(), String> {
        let timed = self.from_hour.is_some() || self.to_hour.is_some();
        if self.from_hour.is_some() != self.to_hour.is_some() {
            return Err("hours: give from_hour and to_hour, or neither".into());
        }
        if self.from_hour.is_some_and(|h| h > 23)
            || self.to_hour.is_some_and(|h| h == 0 || h > 24)
            || (timed && self.from_hour == self.to_hour)
        {
            return Err("hours: from_hour 0 to 23, to_hour 1 to 24, not the same".into());
        }
        if let Some(d) = self
            .days
            .iter()
            .find(|d| !hours::DAYS.contains(&d.as_str()))
        {
            return Err(format!(
                "days: `{}` is not one of {}",
                d.chars().take(20).collect::<String>(),
                hours::DAYS.join(", ")
            ));
        }
        if let Some(tz) = &self.tz
            && tz.parse::<chrono_tz::Tz>().is_err()
        {
            return Err("tz: an IANA time zone, as in Europe/Paris".into());
        }
        if (timed || !self.days.is_empty()) && self.tz.is_none() {
            return Err(
                "tz: hours and days need their time zone (a project owns none), as in Europe/Paris"
                    .into(),
            );
        }
        if !(MIN_WINDOW..=MAX_WINDOW).contains(&self.window_minutes) {
            return Err(format!(
                "window_minutes: {MIN_WINDOW} to {MAX_WINDOW} (seven days)"
            ));
        }
        if self.measure == Measure::NewError && self.window_minutes > 1440 {
            return Err("window_minutes: at most 1440 (a day) for a new error".into());
        }
        let h = hours::Hours::of(self);
        if self.condition == Condition::Nothing || self.measure == Measure::NewError {
            if i64::from(self.window_minutes) * 60 > h.weekly_seconds() {
                return Err("window_minutes: longer than the time watched in a week".into());
            }
        } else if !self.measure.at_once()
            && self.window_minutes < 1440
            && i64::from(self.window_minutes) * 60 > h.daily_seconds()
        {
            return Err(
                "window_minutes: longer than the hours watched in a day; shorten it, or use 1440 or more"
                    .into(),
            );
        }
        Ok(())
    }
}
