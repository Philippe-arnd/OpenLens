//! Feature flags: rules and deterministic rollout evaluation.
//!
//! A flag is on for a user when it is enabled, the user's canonical role
//! and account pass its targeting, every property rule matches (#279), and
//! the user falls inside the rollout percentage. The percentage bucket is a hash of `flag key + user id`, so a
//! user keeps the same answer across sessions and devices, and widening a
//! rollout only adds users (nobody flips from on to off).
//!
//! Layer: L2 (see `docs/architecture.md`).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A flag definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flag {
    /// Key used in code: `openlens.isEnabled("new-editor")`.
    pub key: String,
    /// What it is for (shown to the PM).
    #[serde(default)]
    pub description: String,
    /// Master switch.
    pub enabled: bool,
    /// Share of eligible users who get it, 0–100.
    pub rollout: u8,
    /// Only these canonical roles (empty: every role).
    #[serde(default)]
    pub roles: Vec<String>,
    /// Always on for these accounts, whatever the rollout.
    #[serde(default)]
    pub accounts: Vec<String>,
    /// Optional variants for an experiment (#252): 2 to 6, weights summing
    /// to 100. Users who get the flag are split between them; without
    /// variants the flag is a plain on/off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<Variant>,
    /// Property rules (#279): all must match. A rule on a property the
    /// user did not send fails, for `in` and `not_in` alike.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
    /// Only these users (#269, e.g. the users at risk of churning, frozen
    /// when the flag was made). Empty: everyone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub users: Vec<String>,
    /// Share of the eligible users kept off as a control group (0–50),
    /// deterministic per user, so a nudge can be measured (#269).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub holdout: u8,
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

/// Most users in a flag's list.
pub const MAX_USERS: usize = 5000;

/// Most rules on a flag.
pub const MAX_RULES: usize = 10;
/// Most values in one rule.
pub const MAX_RULE_VALUES: usize = 100;
/// Longest property value accepted (rules and `/flags`).
pub const MAX_VALUE_LEN: usize = 100;
/// Most properties accepted on one `/flags` call.
pub const MAX_PROPERTIES: usize = 20;

/// `plan in pro, team` (#279).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// `plan`, `country`, `role`, `account`, or any key the app passes to
    /// `identify`.
    pub property: String,
    /// `in` or `not_in`.
    pub op: RuleOp,
    /// Values compared without regard to case.
    pub values: Vec<String>,
}

/// How a rule compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleOp {
    /// The property is one of the values.
    In,
    /// The property is set and is none of the values.
    NotIn,
}

/// Is this a valid property key: 1–40 of `[a-z0-9_.$-]`?
pub fn valid_property(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 40
        && k.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'$' | b'-')
        })
}

impl Rule {
    /// Parse `plan in pro, team` or `country not in FR, DE`; with a colon,
    /// the values are a JSON list, which can hold a comma (D-350):
    /// `account in: ["Acme, Inc"]`.
    pub fn parse(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if let Some((property, op, list)) = Self::listed(s) {
            let values = serde_json::from_str(list.trim()).map_err(|_| {
                format!(
                    "`{s}`: after the colon, write the values as a JSON list: [\"a, b\", \"c\"]"
                )
            })?;
            let r = Self {
                property,
                op,
                values,
            };
            r.check()?;
            return Ok(r);
        }
        let (property, op, rest) = if let Some((p, r)) = s.split_once(" not in ") {
            (p, RuleOp::NotIn, r)
        } else if let Some((p, r)) = s.split_once(" in ") {
            (p, RuleOp::In, r)
        } else {
            return Err(format!(
                "`{s}`: write `property in a, b` or `property not in a, b`"
            ));
        };
        let r = Self {
            property: property.trim().to_lowercase(),
            op,
            values: rest
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .collect(),
        };
        r.check()?;
        Ok(r)
    }

    /// The parts of `s` when its values are written as a JSON list. No rule
    /// of the plain form is read so: a colon right after the operator would
    /// have to be in the name of its property, where none is accepted.
    fn listed(s: &str) -> Option<(String, RuleOp, &str)> {
        [(" not in:", RuleOp::NotIn), (" in:", RuleOp::In)]
            .into_iter()
            .find_map(|(word, op)| {
                let (property, list) = s.split_once(word)?;
                let property = property.trim().to_lowercase();
                valid_property(&property).then_some((property, op, list))
            })
    }

    fn check(&self) -> Result<(), String> {
        if !valid_property(&self.property) {
            return Err(format!(
                "`{}`: properties are 1-40 chars of lowercase letters, digits, _ . $ or -",
                self.property
            ));
        }
        if self.values.is_empty() || self.values.len() > MAX_RULE_VALUES {
            return Err(format!(
                "`{}`: 1 to {MAX_RULE_VALUES} values",
                self.property
            ));
        }
        if self
            .values
            .iter()
            .any(|v| v.trim().is_empty() || v.len() > MAX_VALUE_LEN)
        {
            return Err(format!(
                "`{}`: values are 1-{MAX_VALUE_LEN} chars",
                self.property
            ));
        }
        Ok(())
    }

    /// Does the subject pass the rule?
    pub fn matches(&self, s: &Subject<'_>) -> bool {
        let value = match self.property.as_str() {
            "role" => s.role,
            "account" => s.account,
            k => s
                .properties
                .iter()
                .find(|(p, _)| p == k)
                .map(|(_, v)| v.as_str()),
        };
        let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            return false;
        };
        let hit = self.values.iter().any(|x| x.trim().eq_ignore_ascii_case(v));
        match self.op {
            RuleOp::In => hit,
            RuleOp::NotIn => !hit,
        }
    }
}

/// The names of a box: separated by commas, or a JSON list, which can hold a
/// comma (D-350).
#[must_use]
pub fn names_of(text: &str) -> Vec<String> {
    let text = text.trim();
    let listed = text
        .starts_with('[')
        .then(|| serde_json::from_str::<Vec<String>>(text).ok())
        .flatten();
    listed
        .unwrap_or_else(|| text.split(',').map(str::to_owned).collect())
        .iter()
        .map(|x| x.trim().to_owned())
        .filter(|x| !x.is_empty())
        .collect()
}

/// The text that [`names_of`] reads back as the same names: the plain form
/// when it can say them, else the list.
#[must_use]
pub fn names_text(names: &[String]) -> String {
    let plain = names.join(", ");
    if names_of(&plain) == names {
        plain
    } else {
        serde_json::to_string(names).unwrap_or(plain)
    }
}

/// The text that [`Rule::parse`] reads back as the same rule, on one line:
/// the plain form when it can say it, else the one with a JSON list.
impl std::fmt::Display for Rule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let op = match self.op {
            RuleOp::In => "in",
            RuleOp::NotIn => "not in",
        };
        let plain = format!("{} {op} {}", self.property, self.values.join(", "));
        if !plain.contains(['\n', '\r']) && Self::parse(&plain).as_ref() == Ok(self) {
            return f.write_str(&plain);
        }
        let list = serde_json::to_string(&self.values).map_err(|_| std::fmt::Error)?;
        write!(f, "{} {op}: {list}", self.property)
    }
}

/// One arm of an experiment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    /// Key used in code: `openlens.variant("checkout") === "short"`.
    pub key: String,
    /// Share of the flag's users, in percent.
    pub weight: u8,
}

/// Who is asking.
#[derive(Debug, Clone, Default)]
pub struct Subject<'a> {
    /// User id.
    pub distinct_id: &'a str,
    /// Canonical role, if known.
    pub role: Option<&'a str>,
    /// Account, if known.
    pub account: Option<&'a str>,
    /// Other properties (`plan`, `country`, anything from `identify`).
    pub properties: &'a [(String, String)],
}

/// Bucket of a user for a flag, in 0..10_000 (0.01% steps).
pub fn bucket(flag_key: &str, distinct_id: &str) -> u32 {
    let h = Sha256::digest(format!("{flag_key}:{distinct_id}").as_bytes());
    let n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
    n % 10_000
}

impl Flag {
    /// Is the flag on for this subject?
    pub fn is_on(&self, s: &Subject<'_>) -> bool {
        if !self.enabled {
            return false;
        }
        if self.always_on(s.account) {
            return true;
        }
        if !self.roles.is_empty() && !s.role.is_some_and(|r| self.roles.iter().any(|x| x == r)) {
            return false;
        }
        if !self.rules.iter().all(|r| r.matches(s)) {
            return false;
        }
        if !self.users.is_empty() && !self.users.iter().any(|u| u == s.distinct_id) {
            return false;
        }
        self.reaches(s.distinct_id, s.account)
    }

    /// Validate a definition; the message says how to fix it.
    pub fn validate(&self) -> Result<(), String> {
        let k = &self.key;
        if k.is_empty()
            || k.len() > 64
            || !k
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        {
            return Err(format!(
                "`{k}`: flag keys are 1-64 chars of lowercase letters, digits, - or _"
            ));
        }
        if self.rollout > 100 {
            return Err("rollout is a percentage, 0-100".into());
        }
        if self.description.len() > 500 || self.roles.len() > 50 || self.accounts.len() > 1000 {
            return Err("description ≤ 500 chars, ≤ 50 roles, ≤ 1000 accounts".into());
        }
        if self.users.len() > MAX_USERS || self.users.iter().any(|u| u.is_empty() || u.len() > 200)
        {
            return Err(format!("at most {MAX_USERS} users, ids of 1-200 chars"));
        }
        if self.holdout > 50 {
            return Err("holdout is a percentage, 0-50".into());
        }
        if self.rules.len() > MAX_RULES {
            return Err(format!("at most {MAX_RULES} rules"));
        }
        for r in &self.rules {
            r.check()?;
        }
        if !self.variants.is_empty() {
            if !(2..=6).contains(&self.variants.len()) {
                return Err("variants: 2 to 6".into());
            }
            if self
                .variants
                .iter()
                .map(|v| u32::from(v.weight))
                .sum::<u32>()
                != 100
            {
                return Err("variant weights add up to 100".into());
            }
            let mut keys: Vec<&str> = self.variants.iter().map(|v| v.key.as_str()).collect();
            keys.sort_unstable();
            keys.dedup();
            if keys.len() != self.variants.len()
                || self.variants.iter().any(|v| {
                    v.key.is_empty()
                        || v.key.len() > 40
                        || !v.key.bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'
                        })
                })
            {
                return Err(
                    "variant keys: distinct, 1-40 chars of lowercase letters, digits, - or _"
                        .into(),
                );
            }
        }
        Ok(())
    }
}

impl Flag {
    /// Whether the flag is on for the whole account, whatever the rollout
    /// and the control group.
    fn always_on(&self, account: Option<&str>) -> bool {
        account.is_some_and(|a| self.accounts.iter().any(|x| x == a))
    }

    /// Whether everyone gets the flag: it is on, at 100%, and no role, rule,
    /// list of users or control group leaves somebody out. The accounts that
    /// always have it take nothing from the others.
    #[must_use]
    pub fn for_everyone(&self) -> bool {
        self.enabled
            && self.rollout >= 100
            && self.roles.is_empty()
            && self.rules.is_empty()
            && self.users.is_empty()
            && self.holdout == 0
    }

    /// Whether the rollout gives the flag to this user, of `account` when it
    /// is known. The other targeting ([`Flag::is_on`]) is not looked at.
    pub fn reaches(&self, distinct_id: &str, account: Option<&str>) -> bool {
        self.always_on(account)
            || (!self.held_out(distinct_id, account)
                && bucket(&self.key, distinct_id) < u32::from(self.rollout.min(100)) * 100)
    }

    /// Is this user in the control group the flag keeps off (#269)? Nobody
    /// of an always-on account is.
    pub fn held_out(&self, distinct_id: &str, account: Option<&str>) -> bool {
        self.holdout > 0
            && !self.always_on(account)
            && bucket(&format!("{}:holdout", self.key), distinct_id)
                < u32::from(self.holdout.min(50)) * 100
    }

    /// The variant this subject gets, when the flag is on and has variants.
    /// Independent of the rollout bucket, so raising the rollout keeps each
    /// user's variant.
    pub fn variant(&self, s: &Subject<'_>) -> Option<&str> {
        if self.variants.is_empty() || !self.is_on(s) {
            return None;
        }
        let b = bucket(&format!("{}:variant", self.key), s.distinct_id) / 100;
        let mut acc = 0u32;
        for v in &self.variants {
            acc += u32::from(v.weight);
            if b < acc {
                return Some(&v.key);
            }
        }
        self.variants.last().map(|v| v.key.as_str())
    }
}

/// `flag key → variant` for the flags with variants that are on for `s`.
pub fn variants(flags: &[Flag], s: &Subject<'_>) -> std::collections::BTreeMap<String, String> {
    flags
        .iter()
        .filter_map(|f| f.variant(s).map(|v| (f.key.clone(), v.to_owned())))
        .collect()
}

/// Keys of the flags that are on for `s`, sorted.
pub fn evaluate(flags: &[Flag], s: &Subject<'_>) -> Vec<String> {
    let mut on: Vec<String> = flags
        .iter()
        .filter(|f| f.is_on(s))
        .map(|f| f.key.clone())
        .collect();
    on.sort();
    on
}

/// In-app micro-surveys (D-016): one short question shown right after a
/// trigger event, to a sample of users, once per user. Answers come back as
/// `$survey` events. Targeting works like flags (canonical roles, a
/// deterministic sample). A follow-up question also has a [`survey::Target`]
/// (#1131, D-186): the server offers it only to the people of that cohort.
pub mod survey {
    use serde::{Deserialize, Serialize};

    use super::{Subject, bucket};

    /// A survey definition.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    pub struct Survey {
        /// Key: `[a-z0-9_-]`, 1–64.
        pub key: String,
        /// The question, at most 200 characters.
        pub question: String,
        /// `rating` (1–5), `yes_no`, `choice` (one of `choices`) or `text`.
        pub kind: String,
        /// Options for `choice` (2–6, at most 40 characters each).
        #[serde(default)]
        pub choices: Vec<String>,
        /// Event that shows the survey (a success event, or `$pageview`).
        pub trigger: String,
        /// Master switch.
        pub enabled: bool,
        /// Share of eligible users asked, 0–100.
        pub sample: u8,
        /// Only these canonical roles (empty: every role).
        #[serde(default)]
        pub roles: Vec<String>,
        /// Only the people of a cohort chosen by behaviour (#1131, D-186):
        /// a follow-up question. Such a survey is switched on by an admin
        /// signed in, never by a token or an edit ([`Survey::held_off`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub target: Option<Target>,
    }

    /// The cohorts a follow-up question can ask (#1131, D-186).
    pub const COHORTS: [&str; 4] = ["abandoned", "at_risk", "churned", "not_great"];

    /// Who a follow-up question asks: the people of one cohort, read from
    /// their behaviour by the server.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Target {
        /// `abandoned` (left a task of `feature` unfinished), `at_risk`
        /// (a user of an account that passes `idle_days` and `min_drop`),
        /// `churned` (sent the map's
        /// churn event) or `not_great` (answered *Not great* to the mood
        /// check last).
        pub cohort: String,
        /// With `abandoned`: the feature's key in the map.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub feature: Option<String>,
        /// With `abandoned`, optionally: the step event they stopped
        /// after, instead of any use of the feature.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub step: Option<String>,
        /// With `at_risk`: the account has had no activity for this many
        /// days or more. One of this and `min_drop` is needed, since what
        /// makes an account at risk is for its owner to say (#1147,
        /// D-217); an account passes every limit given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub idle_days: Option<u8>,
        /// With `at_risk`: the account's share of active users fell by
        /// this many points or more against the 30 days before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub min_drop: Option<u8>,
    }

    impl Target {
        fn validate(&self) -> Result<(), String> {
            let abandoned = self.cohort == "abandoned";
            if !COHORTS.contains(&self.cohort.as_str()) {
                return Err("target.cohort: abandoned, at_risk, churned or not_great".into());
            }
            match (&self.feature, abandoned) {
                (Some(f), true) if valid_key(f) => {}
                (_, true) => return Err("target.feature: the key of a feature of the map".into()),
                (Some(_), false) => return Err("target.feature: only with abandoned".into()),
                (None, false) => {}
            }
            match (self.idle_days, self.min_drop) {
                (None, None) if self.cohort == "at_risk" => {
                    return Err("target.idle_days or target.min_drop: say what makes an account at risk, days without activity or points of active users lost".into());
                }
                (None, None) => {}
                _ if self.cohort != "at_risk" => {
                    return Err("target.idle_days and target.min_drop: only with at_risk".into());
                }
                (d, p) => {
                    if d.is_some_and(|d| !(1..=30).contains(&d)) {
                        return Err("target.idle_days: 1 to 30".into());
                    }
                    if p.is_some_and(|p| !(1..=100).contains(&p)) {
                        return Err("target.min_drop: 1 to 100 points".into());
                    }
                }
            }
            match &self.step {
                Some(_) if !abandoned => Err("target.step: only with abandoned".into()),
                Some(e) if !valid_event(e) => {
                    Err("target.step: an event of the feature, e.g. export_started".into())
                }
                _ => Ok(()),
            }
        }
    }

    /// What the browser receives (no targeting details).
    #[derive(Debug, Clone, Serialize)]
    pub struct Public<'a> {
        /// Key.
        pub key: &'a str,
        /// Question.
        pub question: &'a str,
        /// Kind.
        pub kind: &'a str,
        /// Choices.
        pub choices: &'a [String],
        /// Trigger event.
        pub trigger: &'a str,
    }

    fn valid_key(k: &str) -> bool {
        (1..=64).contains(&k.len())
            && k.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    }

    /// An event name: 1–100 characters, no control character or quote.
    fn valid_event(e: &str) -> bool {
        (1..=100).contains(&e.len()) && !e.chars().any(|c| c.is_control() || c == '"')
    }

    impl Survey {
        /// Check a definition; the error says what to fix.
        pub fn validate(&self) -> Result<(), String> {
            if !valid_key(&self.key) {
                return Err("key: 1–64 of [a-z0-9_-]".into());
            }
            if self.question.trim().is_empty() || self.question.chars().count() > 200 {
                return Err("question: 1–200 characters".into());
            }
            match self.kind.as_str() {
                "rating" | "yes_no" | "text" => {}
                "choice" => {
                    if !(2..=6).contains(&self.choices.len())
                        || self
                            .choices
                            .iter()
                            .any(|c| c.trim().is_empty() || c.chars().count() > 40)
                    {
                        return Err("choices: 2–6 options of 1–40 characters".into());
                    }
                }
                _ => return Err("kind: rating, yes_no, choice or text".into()),
            }
            if !valid_event(&self.trigger) {
                return Err("trigger: an event name, e.g. entry_saved".into());
            }
            if self.sample > 100 {
                return Err("sample: 0–100".into());
            }
            self.target.as_ref().map_or(Ok(()), Target::validate)
        }

        /// Whether `self` asks the same thing of the same people as `old`:
        /// the same question, kind, choices and target.
        #[must_use]
        pub fn same_ask(&self, old: &Survey) -> bool {
            self.question == old.question
                && self.kind == old.kind
                && self.choices == old.choices
                && self.target == old.target
        }

        /// `self` as saved by anyone but an admin on the Surveys page, over
        /// `old` (#1131, D-186): a targeted survey stays on only if it was
        /// on, keeps its key (answers are counted by key) and still asks the
        /// same thing of the same people, so a token or an edit never
        /// switches one on, and changing its question or target switches it
        /// off. Any other survey is left as it is.
        #[must_use]
        pub fn held_off(mut self, old: Option<&Survey>) -> Survey {
            if self.target.is_some() {
                self.enabled = self.enabled
                    && old.is_some_and(|o| o.enabled && o.key == self.key && self.same_ask(o));
            }
            self
        }

        /// Should this subject be asked?
        pub fn eligible(&self, s: &Subject<'_>) -> bool {
            self.enabled
                && (self.roles.is_empty()
                    || s.role.is_some_and(|r| self.roles.iter().any(|x| x == r)))
                && bucket(&format!("survey:{}", self.key), s.distinct_id)
                    < u32::from(self.sample) * 100
        }

        /// The browser's view of it.
        pub fn public(&self) -> Public<'_> {
            Public {
                key: &self.key,
                question: &self.question,
                kind: &self.kind,
                choices: &self.choices,
                trigger: &self.trigger,
            }
        }
    }

    #[cfg(test)]
    mod tests {
        #![allow(clippy::unwrap_used)]
        use super::*;

        fn s() -> Survey {
            Survey {
                key: "value".into(),
                question: "How useful was this?".into(),
                kind: "rating".into(),
                choices: vec![],
                trigger: "entry_saved".into(),
                enabled: true,
                sample: 100,
                roles: vec![],
                target: None,
            }
        }

        fn target(cohort: &str, feature: Option<&str>, step: Option<&str>) -> Option<Target> {
            Some(Target {
                cohort: cohort.into(),
                feature: feature.map(Into::into),
                step: step.map(Into::into),
                idle_days: None,
                min_drop: None,
            })
        }

        fn at_risk(idle_days: Option<u8>, min_drop: Option<u8>) -> Option<Target> {
            Some(Target {
                cohort: "at_risk".into(),
                feature: None,
                step: None,
                idle_days,
                min_drop,
            })
        }

        #[test]
        fn a_target_names_a_known_cohort_and_only_its_own_details() {
            let with = |t| Survey { target: t, ..s() }.validate();
            assert!(with(target("abandoned", Some("export"), None)).is_ok());
            assert!(with(target("abandoned", Some("export"), Some("export_started"))).is_ok());
            // At risk is what its author says it is (#1147).
            assert!(with(at_risk(Some(7), None)).is_ok());
            assert!(with(at_risk(None, Some(30))).is_ok());
            assert!(with(at_risk(None, None)).is_err());
            assert!(with(at_risk(Some(31), None)).is_err());
            assert!(with(at_risk(None, Some(0))).is_err());
            let mut churned = target("churned", None, None);
            if let Some(t) = churned.as_mut() {
                t.min_drop = Some(30);
            }
            assert!(with(churned).is_err());
            assert!(with(target("abandoned", None, None)).is_err());
            assert!(with(target("abandoned", Some("Export!"), None)).is_err());
            assert!(with(target("churned", Some("export"), None)).is_err());
            assert!(with(target("not_great", None, Some("x"))).is_err());
            assert!(with(target("everyone", None, None)).is_err());
            // Stored before #1131: no target, read as untargeted.
            let old = r#"{"key":"k","question":"Q?","kind":"rating","trigger":"e","enabled":true,"sample":5}"#;
            let parsed: Survey = serde_json::from_str(old).unwrap();
            assert_eq!(parsed.target, None);
            // Stored before #1147: no limit, read as it is.
            let old = r#"{"cohort":"at_risk"}"#;
            let t: Target = serde_json::from_str(old).unwrap();
            assert_eq!((t.idle_days, t.min_drop), (None, None));
            assert!(!serde_json::to_string(&parsed).unwrap().contains("target"));
        }

        #[test]
        fn only_an_admin_switches_a_targeted_survey_on() {
            let t = Survey {
                target: target("churned", None, None),
                ..s()
            };
            let off = Survey {
                enabled: false,
                ..t.clone()
            };
            // Never on from nothing or from off.
            assert!(!t.clone().held_off(None).enabled);
            assert!(!t.clone().held_off(Some(&off)).enabled);
            // On stays on while it asks the same thing of the same people.
            let fewer = Survey {
                sample: 20,
                ..t.clone()
            };
            assert!(fewer.held_off(Some(&t)).enabled);
            let reworded = Survey {
                question: "What made you leave?".into(),
                ..t.clone()
            };
            assert!(!reworded.held_off(Some(&t)).enabled);
            let others = Survey {
                target: at_risk(Some(7), None),
                ..t.clone()
            };
            assert!(!others.held_off(Some(&t)).enabled);
            // Off is always allowed; an untargeted survey is left alone.
            assert!(!off.clone().held_off(Some(&t)).enabled);
            assert!(s().held_off(None).enabled);
        }

        #[test]
        fn validation_and_targeting() {
            assert!(s().validate().is_ok());
            assert!(
                Survey {
                    kind: "essay".into(),
                    ..s()
                }
                .validate()
                .is_err()
            );
            assert!(
                Survey {
                    kind: "choice".into(),
                    choices: vec!["a".into()],
                    ..s()
                }
                .validate()
                .is_err()
            );
            assert!(
                Survey {
                    key: "Bad Key".into(),
                    ..s()
                }
                .validate()
                .is_err()
            );
            assert!(
                Survey {
                    trigger: "x\"y".into(),
                    ..s()
                }
                .validate()
                .is_err()
            );
            let who = Subject {
                distinct_id: "u1",
                role: Some("admin"),
                account: None,
                properties: &[],
            };
            assert!(s().eligible(&who));
            assert!(
                !Survey {
                    enabled: false,
                    ..s()
                }
                .eligible(&who)
            );
            assert!(
                !Survey {
                    roles: vec!["member".into()],
                    ..s()
                }
                .eligible(&who)
            );
            assert!(!Survey { sample: 0, ..s() }.eligible(&who));
            // Sampling is deterministic and roughly the share asked.
            let asked = (0..1000)
                .filter(|i| {
                    Survey { sample: 30, ..s() }.eligible(&Subject {
                        distinct_id: &format!("u{i}"),
                        role: None,
                        account: None,
                        properties: &[],
                    })
                })
                .count();
            assert!((230..370).contains(&asked), "{asked}");
        }
    }
}
