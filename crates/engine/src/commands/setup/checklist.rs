//! One checklist per project (#799, point 12): the single source of a
//! project's setup steps. `setup.status` returns it for each project
//! (what the MCP tool `onboarding` answers), `verify` reports it, the
//! project's setup card and its *Setup progress* page render it. Each
//! step says who does it: the coding agent, or the human.

use serde::Serialize;

use super::{How, InstanceFacts, PROJECT_STEPS};
use crate::commands::Host;

/// Who does a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    /// The coding agent, from the app's code and deploy.
    Agent,
    /// The person, in the dashboard.
    Human,
}

/// One step of a project's setup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectStep {
    /// Stable key: `app_url`, `map`, `events`, `roles`, `release`
    /// (required, in this order, #857), `alerts`, `rules` (#1142), `deploys` (#864),
    /// `source_maps`, `s3`, `smtp`, `ai` (optional).
    pub key: &'static str,
    /// What it is, for a person.
    pub label: &'static str,
    /// Who does it.
    pub by: By,
    /// It counts towards "set up".
    pub required: bool,
    /// It is done.
    pub done: bool,
    /// Where it stands, in a few words ("Version 3 · 82% of pages and clicks covered, 4 warnings").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Where it is explained, while an agent step is not done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub how: Option<How>,
}

/// A project's setup: its checklist, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectSetup {
    /// Project id.
    pub id: String,
    /// Project name.
    pub name: String,
    /// Its steps, the required ones first.
    pub steps: Vec<ProjectStep>,
    /// Required steps done.
    pub done: usize,
    /// Required steps in all.
    pub total: usize,
    /// The *Setup progress* page, where the person follows the agent
    /// (`/p/{id}/setup`; `GET /api/setup` makes it absolute).
    pub watch_url: String,
    /// The percentage of pages and clicks the feature map covers (0–100,
    /// rounded down), when it was asked for
    /// (`setup.status` with `project`) and a map is pushed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_coverage: Option<u8>,
    /// The warnings of its map health, asked for with `map_coverage`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_warnings: Option<usize>,
}

impl ProjectSetup {
    /// Every required step is done.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.done == self.total
    }

    /// A required step the agent does is not done yet.
    #[must_use]
    pub fn waiting_on_agent(&self) -> bool {
        self.steps
            .iter()
            .any(|s| s.required && s.by == By::Agent && !s.done)
    }
}

/// The project setting that says a release was seen in the project's
/// events (#834, the SDK's `release`, D-044): `{unix seconds} {release}`,
/// written once by ingestion, so `setup.status` never scans events.
pub const RELEASE_SEEN: &str = "release_seen";

/// When a release was first seen in `project`'s events, and its name
/// (the time is 0 when unreadable).
pub(super) fn release_seen(meta: &openlens_meta::Meta, project: &str) -> Option<(i64, String)> {
    let v = meta.project_setting(project, RELEASE_SEEN).ok().flatten()?;
    let (at, name) = v.split_once(' ').unwrap_or((v.as_str(), ""));
    Some((at.parse().unwrap_or(0), name.to_owned()))
}

/// What a project has of its setup, read from the stores.
#[derive(Debug, Clone, Default)]
pub(super) struct Facts {
    pub(super) events: bool,
    pub(super) app_url: Option<String>,
    /// Somebody was identified with a role.
    pub(super) roles: bool,
    /// Since when people sign in and are measured anonymously (#1236,
    /// D-332), in Unix seconds: the app names nobody on purpose.
    pub(super) anonymous_since: Option<i64>,
    pub(super) map_version: Option<i64>,
    /// The SDK sends a release (#834, #864): what the verdicts need.
    pub(super) release: bool,
    /// A deploy is recorded (deploy hook, `openlens-cli release`,
    /// `record_release`): optional, it adds deploy times and release
    /// notes (#864).
    pub(super) deploys: bool,
    pub(super) alerts: bool,
    pub(super) alerts_inherited: bool,
    /// Alert channels serving the project that failed their last 5
    /// messages (#800): their label or masked target.
    pub(super) alerts_failing: Vec<String>,
    /// Alert rules someone set (#1142): active, or paused.
    pub(super) rules: usize,
    /// The owner said that they want no rule (#1142, D-203), and who
    /// recorded it.
    pub(super) rules_declined: Option<String>,
    pub(super) source_maps: bool,
    /// The mood check is on (#1083, D-177): a person approved it.
    pub(super) mood: bool,
    pub(super) instance: InstanceFacts,
}

impl Facts {
    /// What deserves an alert was decided: a rule, or none at all (#1142).
    pub(super) fn rules_settled(&self) -> bool {
        self.rules > 0 || self.rules_declined.is_some()
    }

    /// The app says who signs in: identified with a role, or anonymously.
    pub(super) fn people(&self) -> bool {
        self.roles || self.anonymous_since.is_some()
    }
}

/// Read a project's facts.
pub(super) fn facts<H: Host>(host: &H, project: &str) -> Facts {
    let meta = host.meta();
    let instance = host.instance_facts();
    let dir = |kind: &str| {
        std::fs::read_dir(
            host.data_dir()
                .join(kind)
                .join(format!("project={project}")),
        )
        .is_ok_and(|mut d| d.next().is_some())
    };
    let roles = meta.role_counts(project).is_ok_and(|r| {
        r.iter()
            .any(|(role, n)| *n > 0 && role.as_deref().is_some_and(|s| !s.is_empty()))
    });
    let a = crate::commands::alerts::Settings::load(meta, project);
    let own = !meta.alert_channels(project).unwrap_or_default().is_empty();
    let served = !crate::commands::alert_channels::effective(meta, project).is_empty();
    Facts {
        events: dir("events"),
        app_url: meta
            .project_setting(project, "app_url")
            .ok()
            .flatten()
            .filter(|u| !u.is_empty()),
        roles,
        anonymous_since: meta.anonymous_users_since(project).ok().flatten(),
        map_version: meta.feature_map(project).ok().flatten().map(|(v, _)| v),
        // #864: the required step is the SDK's release tag (#834); a
        // recorded deploy is its own, optional step.
        release: release_seen(meta, project).is_some(),
        deploys: meta.deploys(project, 0).is_ok_and(|d| !d.is_empty()),
        alerts: (a.email && instance.smtp) || served,
        alerts_inherited: served && !own,
        alerts_failing: crate::commands::alert_channels::routing::failing(meta, project),
        rules: crate::commands::rules::agreed(meta, project),
        rules_declined: crate::commands::rules::declined(meta, project).map(|d| d.by),
        source_maps: dir("sourcemaps"),
        mood: crate::commands::mood::is_on(meta, project),
        instance,
    }
}

/// The how of an agent step, while it is not done.
fn how(key: &str, done: bool) -> Option<How> {
    if done {
        return None;
    }
    if key == "source_maps" || key == "deploys" {
        return Some(How {
            tool: "record_release",
            section: "5d. Record each release from the deploy step",
        });
    }
    if key == "rules" {
        return Some(How {
            tool: "alert_rules",
            section: "8h. Alert rules, with your user",
        });
    }
    PROJECT_STEPS
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|&(_, h, _)| h)
}

/// The alert step's detail: inherited from the instance, and the channels
/// that failed their last messages (#800), which the person should fix.
fn alerts_detail(f: &Facts) -> Option<String> {
    let mut parts = Vec::new();
    if f.alerts_inherited {
        parts.push("Inherited from the instance".to_owned());
    }
    if !f.alerts_failing.is_empty() {
        parts.push(format!(
            "Failing: {} ({} messages in a row not delivered; see its delivery log)",
            f.alerts_failing.join(", "),
            crate::commands::alert_channels::FLAG_AFTER
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// What was seen of the people who sign in, when they are measured
/// anonymously (#1236).
fn people_detail(f: &Facts) -> Option<String> {
    let since = chrono::DateTime::from_timestamp(f.anonymous_since?, 0)?;
    Some(format!(
        "Measured anonymously since {}: the app names nobody, {}",
        since.format("%-d %b %Y"),
        if f.roles {
            "except the people measured in detail"
        } else {
            "and nothing more is needed"
        }
    ))
}

/// Where the alert rules stand (#1142): how many are set, or who said that
/// none is wanted.
fn rules_detail(f: &Facts) -> Option<String> {
    match (f.rules, &f.rules_declined) {
        (0, Some(by)) => Some(format!("None wanted, recorded by {by}")),
        (0, None) => None,
        (1, _) => Some("1 rule".to_owned()),
        (n, _) => Some(format!("{n} rules")),
    }
}

/// The checklist of project `id` from its facts.
pub(super) fn checklist(id: &str, name: &str, f: &Facts) -> ProjectSetup {
    let step = |key, label, by, required, done: bool, detail: Option<String>| ProjectStep {
        key,
        label,
        by,
        required,
        done,
        detail,
        how: if by == By::Agent {
            how(key, done)
        } else {
            None
        },
    };
    // #857: the required steps in the order things happen: the person
    // gives the app address (*Connect an app*), then the agent's steps in
    // the order it does them. It pushes the map before the first page
    // load is confirmed; the roles come from `identify` in the events, so
    // they are only seen after the first event. An alert channel is
    // optional, first of the optional ones.
    let steps = vec![
        step(
            "app_url",
            "App address (your production site)",
            By::Human,
            true,
            f.app_url.is_some(),
            f.app_url.clone(),
        ),
        step(
            "map",
            "Feature map pushed",
            By::Agent,
            true,
            f.map_version.is_some(),
            f.map_version.map(|v| format!("Version {v}")),
        ),
        step(
            "events",
            "First event received",
            By::Agent,
            true,
            f.events,
            None,
        ),
        step(
            "roles",
            if f.anonymous_since.is_some() {
                "Signed-in people counted"
            } else {
                "Users identified, with their role"
            },
            By::Agent,
            true,
            f.people(),
            people_detail(f),
        ),
        step(
            "release",
            "Release tagged",
            By::Agent,
            true,
            f.release,
            None,
        ),
        step(
            "alerts",
            "An alert channel (email, webhook or ntfy)",
            By::Human,
            false,
            f.alerts,
            alerts_detail(f),
        ),
        step(
            "rules",
            "Alert rules agreed with your agent",
            By::Agent,
            false,
            f.rules_settled(),
            rules_detail(f),
        ),
        step(
            "deploys",
            "Deploys recorded",
            By::Agent,
            false,
            f.deploys,
            None,
        ),
        step(
            "source_maps",
            "Source maps uploaded",
            By::Agent,
            false,
            f.source_maps,
            None,
        ),
        step(
            "mood",
            "Mood check on (approved by a person)",
            By::Human,
            false,
            f.mood,
            None,
        ),
        step(
            "s3",
            "S3 copy configured",
            By::Human,
            false,
            f.instance.s3,
            None,
        ),
        step(
            "smtp",
            "SMTP for emails",
            By::Human,
            false,
            f.instance.smtp,
            None,
        ),
        step(
            "ai",
            "AI key for Ask",
            By::Human,
            false,
            f.instance.ai,
            None,
        ),
    ];
    let req = steps.iter().filter(|s| s.required);
    let total = req.clone().count();
    let done = req.filter(|s| s.done).count();
    ProjectSetup {
        id: id.to_owned(),
        name: name.to_owned(),
        steps,
        done,
        total,
        watch_url: format!("/p/{id}/setup"),
        map_coverage: None,
        map_warnings: None,
    }
}

/// What the map covers, in words: "82% of pages and clicks covered, 4
/// warnings".
pub(super) fn covered(s: &ProjectSetup) -> Option<String> {
    let (coverage, warnings) = (s.map_coverage?, s.map_warnings.unwrap_or(0));
    Some(format!(
        "{coverage}% of pages and clicks covered, {warnings} {}",
        if warnings == 1 { "warning" } else { "warnings" }
    ))
}

/// Add what the feature map covers to `s`, when a map is pushed: the map
/// step's detail then ends with [`covered`]. Measured on
/// the project's events, so asked for one project at a time.
pub async fn with_map_coverage<H: Host>(host: &H, s: &mut ProjectSetup) {
    if !s.steps.iter().any(|st| st.key == "map" && st.done) {
        return;
    }
    let Some((m, _)) = host.feature_map(&s.id).await else {
        return;
    };
    let Ok(h) = crate::map_health(host.query(), &s.id, &m, &crate::Filters::default()).await else {
        return;
    };
    // Without one of its parts, the warnings are not all counted.
    if !h.unread.is_empty() {
        return;
    }
    // Rounded down: 99.6% is not all of them.
    s.map_coverage = Some((h.coverage.clamp(0.0, 1.0) * 100.0).floor() as u8);
    s.map_warnings = Some(h.warnings);
    let words = covered(s);
    if let Some(st) = s.steps.iter_mut().find(|st| st.key == "map") {
        st.detail = match (st.detail.take(), words) {
            (Some(d), Some(w)) => Some(format!("{d} · {w}")),
            (d, w) => d.or(w),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The map and identified users are required agent steps (#799).
    #[test]
    fn the_map_and_identified_users_are_required_agent_steps() {
        let mut f = Facts {
            events: true,
            ..Facts::default()
        };
        let s = checklist("a", "Shop", &f);
        let of = |s: &ProjectSetup, key: &str| s.steps.iter().find(|st| st.key == key).cloned();
        for key in ["map", "roles"] {
            let st = of(&s, key);
            assert!(st.is_some_and(|st| st.required && st.by == By::Agent && st.how.is_some()));
        }
        assert!(s.waiting_on_agent() && !s.complete());
        f.map_version = Some(3);
        f.roles = true;
        f.release = true;
        let s = checklist("a", "Shop", &f);
        assert!(!s.waiting_on_agent());
        assert!(of(&s, "map").is_some_and(
            |m| m.how.is_none() && m.detail.as_deref().is_some_and(|d| d.contains('3'))
        ));
        // What is left is the human's.
        assert!(
            s.steps
                .iter()
                .filter(|st| st.required && !st.done)
                .all(|st| st.by == By::Human)
        );
        assert!(s.done < s.total);
    }

    /// #1236, D-332: people measured anonymously on purpose do that step
    /// too, and it says what was seen.
    #[test]
    fn anonymous_people_need_no_role() {
        let mut f = Facts {
            anonymous_since: Some(1_798_502_400),
            ..Facts::default()
        };
        let people = |f: &Facts| {
            let s = checklist("a", "Shop", f);
            s.steps.into_iter().find(|st| st.key == "roles")
        };
        let said = |f: &Facts, words: &str| {
            people(f).is_some_and(|st| {
                st.done && st.how.is_none() && st.detail.is_some_and(|d| d.contains(words))
            })
        };
        assert!(said(&f, "anonymously since 29 Dec 2026") && said(&f, "nothing more"));
        f.roles = true;
        assert!(said(&f, "in detail"));
        assert!(people(&Facts::default()).is_some_and(|st| !st.done && st.detail.is_none()));
    }

    /// #857: the required steps come in the order things happen (the
    /// person's app address, then the agent's steps as it does them), and
    /// an alert channel is optional: the setup is complete without one.
    #[test]
    fn required_steps_follow_the_wiring_order_and_alerts_are_optional() {
        let s = checklist("a", "Shop", &Facts::default());
        let at = |key: &str| s.steps.iter().position(|st| st.key == key);
        let req: Vec<&ProjectStep> = s.steps.iter().filter(|st| st.required).collect();
        assert_eq!(req.first().map(|st| st.key), Some("app_url"));
        assert_eq!(req.last().map(|st| st.key), Some("release"));
        assert!(at("map") < at("events") && at("events") < at("roles"));
        // The required ones come first, the alert channel leads the rest.
        let first_optional = s.steps.iter().position(|st| !st.required);
        assert!(first_optional == Some(req.len()) && first_optional == at("alerts"));
        let wired = Facts {
            events: true,
            app_url: Some("https://shop.example.com".into()),
            roles: true,
            map_version: Some(1),
            release: true,
            ..Facts::default()
        };
        let s = checklist("a", "Shop", &wired);
        assert!(s.complete() && s.steps.iter().any(|st| st.key == "alerts" && !st.done));
    }

    /// #1142: the alert rules are an optional step of the agent: a wired
    /// project stays set up without it, and an owner who wants no rule
    /// finishes it.
    #[test]
    fn the_rules_step_is_optional_and_a_refusal_finishes_it() {
        let mut f = Facts {
            events: true,
            app_url: Some("https://shop.example.com".into()),
            roles: true,
            map_version: Some(1),
            release: true,
            ..Facts::default()
        };
        let rules = |f: &Facts| {
            let s = checklist("a", "Shop", f);
            assert!(s.complete() && !s.waiting_on_agent());
            s.steps.into_iter().find(|st| st.key == "rules")
        };
        assert!(rules(&f).is_some_and(|st| {
            !st.required && !st.done && st.how.is_some_and(|h| h.section.starts_with("8h."))
        }));
        f.rules_declined = Some("Ada".into());
        assert!(rules(&f).is_some_and(|st| {
            st.done && st.how.is_none() && st.detail.is_some_and(|d| d.contains("Ada"))
        }));
        f.rules = 2;
        assert!(rules(&f).is_some_and(|st| st.detail.as_deref() == Some("2 rules")));
    }

    /// #864: the SDK's release tag is the required step; a recorded
    /// deploy is optional and never changes `done/total`, so a project
    /// whose deploys are never recorded is still set up.
    #[test]
    fn a_release_tag_is_required_and_recorded_deploys_are_optional() {
        let tagged = Facts {
            events: true,
            app_url: Some("https://shop.example.com".into()),
            roles: true,
            map_version: Some(1),
            release: true,
            ..Facts::default()
        };
        let s = checklist("a", "Shop", &tagged);
        let of = |s: &ProjectSetup, key: &str| s.steps.iter().find(|st| st.key == key).cloned();
        assert!(of(&s, "release").is_some_and(|st| st.required && st.done));
        assert!(of(&s, "deploys").is_some_and(|st| !st.required && !st.done && st.how.is_some()));
        assert!(s.complete());
        let deployed = checklist(
            "a",
            "Shop",
            &Facts {
                deploys: true,
                ..tagged.clone()
            },
        );
        assert_eq!((deployed.done, deployed.total), (s.done, s.total));
        // A deploy recorded without the SDK's tag does not tick the tag.
        let untagged = checklist(
            "a",
            "Shop",
            &Facts {
                release: false,
                deploys: true,
                ..tagged
            },
        );
        assert!(!untagged.complete() && untagged.done < s.done);
    }
}
