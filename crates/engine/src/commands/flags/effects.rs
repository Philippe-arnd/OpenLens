//! `flags.effects` (#1395): what changes with each flag of the project.
//! `GET /api/projects/{id}/flag-effects`, `openlens-cli flag-effects` and the
//! MCP `flag_effects` tool run it. The board does not: it compares a few
//! flags by itself.

use openlens_flags::Flag;
use serde::{Deserialize, Serialize};

use crate::commands::{Access, Caller, Command, Error, Host};
use crate::insights::{CohortStats, FlagCohort, flag_effects};
use crate::{Filters, TaskValue};

/// Days compared when none are asked.
pub const DEFAULT_DAYS: i64 = 30;
/// Days compared at most.
pub const MAX_DAYS: i64 = 90;

/// The input of `flags.effects`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EffectsInput {
    /// Project id.
    pub project: String,
    /// The last days compared, 1 to 90 (30 when absent).
    #[serde(default)]
    pub days: Option<i64>,
    /// The environment; production when absent.
    #[serde(default)]
    pub environment: Option<String>,
}

/// Why a flag has no difference in finished tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoEffect {
    /// It has variants: they are compared with each other, not with one
    /// number.
    Variants,
    /// No session had it in the period.
    NobodyWith,
    /// Every session had it.
    NobodyWithout,
    /// On one side, no task was started or no session is over yet.
    NothingToCompare,
    /// Too much to read at once: nothing is known of it.
    Unread,
}

/// The sessions of one side.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Side {
    /// Sessions.
    pub sessions: i64,
    /// Finished tasks: of those started when the map declares success
    /// events (`completion`), else the sessions with a feature use.
    pub finished: TaskValue,
    /// Share of the sessions with an error.
    pub error_rate: f64,
}

impl From<&CohortStats> for Side {
    fn from(s: &CohortStats) -> Self {
        Self {
            sessions: s.sessions,
            finished: s.value,
            error_rate: s.error_rate,
        }
    }
}

/// A share with the flag less the share without it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Difference {
    /// The difference, -1 to 1.
    pub by: f64,
    /// The low end of its 95% range.
    pub low: f64,
    /// The high end.
    pub high: f64,
}

impl Difference {
    fn new(with: f64, without: f64, range: Option<(f64, f64)>) -> Option<Self> {
        range.map(|(low, high)| Self {
            by: with - without,
            low,
            high,
        })
    }
}

/// One flag.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Effect {
    /// Its key.
    pub flag: String,
    /// It is on now.
    pub enabled: bool,
    /// Its rollout now, 0 to 100.
    pub rollout: u8,
    /// How many variants it has; 0 for a plain flag.
    pub variants: usize,
    /// Chance alone chooses who gets it now. False as soon as it names
    /// roles, accounts, people or rules: the two sides may then differ for
    /// another reason than the flag.
    pub random_split: bool,
    /// The sessions with it; absent for a flag with variants, or not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<Side>,
    /// The others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub without: Option<Side>,
    /// The difference in finished tasks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<Difference>,
    /// The difference in sessions with an error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<Difference>,
    /// Why `finished` is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why_none: Option<NoEffect>,
}

/// Every flag of the project.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Effects {
    /// The days compared.
    pub days: i64,
    /// The environment.
    pub environment: String,
    /// What is compared: always `sessions`. With people measured
    /// anonymously, a person has another id each day, so people cannot be
    /// (D-195).
    pub compares: &'static str,
    /// The sessions of the period.
    pub sessions: i64,
    /// The flags, by key.
    pub flags: Vec<Effect>,
}

fn effect(f: &Flag, measured: Option<FlagCohort>) -> Effect {
    let mut out = Effect {
        flag: f.key.clone(),
        enabled: f.enabled,
        rollout: f.rollout,
        variants: f.variants.len(),
        random_split: f.roles.is_empty()
            && f.accounts.is_empty()
            && f.rules.is_empty()
            && f.users.is_empty(),
        with: None,
        without: None,
        finished: None,
        errors: None,
        why_none: None,
    };
    if !f.variants.is_empty() {
        out.why_none = Some(NoEffect::Variants);
        return out;
    }
    let Some(c) = measured else {
        out.why_none = Some(NoEffect::Unread);
        return out;
    };
    let share = |s: &CohortStats| s.value.rate.unwrap_or(0.0);
    out.finished = Difference::new(share(&c.with), share(&c.without), c.value_interval());
    out.errors = Difference::new(c.with.error_rate, c.without.error_rate, c.errors_interval());
    if out.finished.is_none() {
        out.why_none = Some(match (c.with.sessions, c.without.sessions) {
            (0, _) => NoEffect::NobodyWith,
            (_, 0) => NoEffect::NobodyWithout,
            _ => NoEffect::NothingToCompare,
        });
    }
    out.with = Some((&c.with).into());
    out.without = Some((&c.without).into());
    out
}

/// `flags.effects`: each flag against the sessions without it.
pub struct GetEffects;

impl Command for GetEffects {
    const NAME: &'static str = "flags.effects";
    const ACCESS: Access = Access::Read;
    type Input = EffectsInput;
    type Output = Effects;

    async fn run<H: Host>(host: &H, _: &Caller, input: EffectsInput) -> Result<Effects, Error> {
        let days = input.days.unwrap_or(DEFAULT_DAYS);
        if !(1..=MAX_DAYS).contains(&days) {
            return Err(Error::Invalid(format!(
                "days must be between 1 and {MAX_DAYS}"
            )));
        }
        let environment = input
            .environment
            .map(|e| e.trim().to_owned())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| crate::releases::PRODUCTION.to_owned());
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let mut flags = super::read(host.meta(), &p.id)?;
        flags.sort_by(|a, b| a.key.cmp(&b.key));
        let map = host.feature_map(&p.id).await;
        let f = Filters {
            environment: environment.clone(),
            ..Filters::default()
        };
        let keys: Vec<&str> = flags
            .iter()
            .filter(|f| f.variants.is_empty())
            .map(|f| f.key.as_str())
            .collect();
        let map = map.as_ref().map(|(m, _)| m);
        let measured = flag_effects(host.query(), &p.id, map, &f, days, &keys)
            .await
            .map_err(|e| match e {
                crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
                _ => Error::Unavailable(e.to_string()),
            })?;
        Ok(Effects {
            days,
            environment,
            compares: "sessions",
            sessions: measured.sessions,
            flags: flags
                .iter()
                .map(|f| effect(f, measured.of(&f.key)))
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag(json: serde_json::Value) -> Flag {
        let mut f = serde_json::json!({"key": "new", "enabled": true, "rollout": 50});
        for (k, v) in json.as_object().unwrap() {
            f[k] = v.clone();
        }
        serde_json::from_value(f).unwrap()
    }

    fn cohort(with: (i64, i64), without: (i64, i64)) -> FlagCohort {
        let side = |(started, completed): (i64, i64)| CohortStats {
            sessions: started,
            value: TaskValue::new(started, completed, true),
            ..CohortStats::default()
        };
        FlagCohort {
            flag: "new".into(),
            with: side(with),
            without: side(without),
            p_errors: None,
            p_tasks: None,
            p_value: None,
        }
    }

    #[test]
    fn a_flag_says_its_difference_or_why_there_is_none() {
        let plain = flag(serde_json::json!({}));
        let e = effect(&plain, Some(cohort((40, 30), (40, 20))));
        let d = e.finished.unwrap();
        assert!(d.low <= d.by && d.by <= d.high && d.by > 0.0);
        assert!(e.why_none.is_none() && e.random_split);
        let why = |f: &Flag, c| effect(f, c).why_none;
        let none = |with, without| why(&plain, Some(cohort(with, without)));
        assert_eq!(none((0, 0), (9, 1)), Some(NoEffect::NobodyWith));
        assert_eq!(none((9, 1), (0, 0)), Some(NoEffect::NobodyWithout));
        assert_eq!(why(&plain, None), Some(NoEffect::Unread));
        let mut open = cohort((9, 1), (0, 0));
        open.without.sessions = 3;
        assert_eq!(why(&plain, Some(open)), Some(NoEffect::NothingToCompare));
    }

    #[test]
    fn a_flag_with_variants_gives_their_number_and_no_effect() {
        let f = flag(serde_json::json!({"variants": [
            {"key": "a", "weight": 50}, {"key": "b", "weight": 50}
        ]}));
        let e = effect(&f, Some(cohort((40, 30), (40, 20))));
        assert_eq!((e.variants, e.why_none), (2, Some(NoEffect::Variants)));
        assert!(e.finished.is_none() && e.with.is_none());
    }

    #[test]
    fn a_flag_that_names_people_is_not_a_random_split() {
        for chosen in [
            serde_json::json!({"roles": ["admin"]}),
            serde_json::json!({"accounts": ["acme"]}),
            serde_json::json!({"users": ["ann"]}),
            serde_json::json!({"rules": [{"property": "plan", "op": "in", "values": ["pro"]}]}),
        ] {
            assert!(!effect(&flag(chosen), None).random_split);
        }
    }
}
