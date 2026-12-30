//! The pass that carries the standing orders out (#1090, D-234), right
//! after the alert rules were checked and at the same time of day.
//!
//! An order acts when its rule fired in that very pass and its incident,
//! opened after the order was switched on, was announced: the wait and
//! the planned maintenance of the rule hold the order too. Whatever could
//! not be read, was not measured, or changed since an admin allowed it,
//! runs nothing.

use chrono::{DateTime, Utc};
use openlens_meta::standing_orders::StandingOrder;
use openlens_meta::{Meta, Project};

use super::super::alerts::notify;
use super::objects::{self, Found};
use super::{Error, PREFIX, Reaction, State, blocked, state};
use crate::commands::Host;
use crate::rules::pass::{Check, Outcome};
use crate::rules::{Measure, Rule, incident, key_of};

/// Who the audit log names for a run.
pub const ACTOR: &str = "OpenLens (standing order)";

/// When the incident that lets the order act now started (Unix seconds),
/// and what the rule measured; none when it must not act.
fn condition(
    meta: &Meta,
    project: &str,
    o: &StandingOrder,
    rule: &Rule,
    check: Option<&str>,
    now: i64,
) -> Option<(i64, String)> {
    let check: Check = serde_json::from_str(check?).ok()?;
    if check.at != now || check.outcome != Outcome::Firing {
        return None;
    }
    let started = if rule.measure == Measure::NewError {
        // A new error opens and closes its incident in one pass.
        meta.incidents_by_rule(project, &format!("{}:", incident(&o.rule)))
            .ok()?
            .into_iter()
            .filter(|(name, at, _)| key_of(name) == Some(o.rule.as_str()) && *at == now)
            .map(|(_, at, _)| at)
            .max()?
    } else {
        let (_, started, announced) = meta.open_incident(project, &incident(&o.rule)).ok()??;
        if !announced {
            return None;
        }
        started
    };
    (started >= o.created_at).then_some((started, check.text))
}

/// Carry out the project's orders whose rule fired in the pass of `now`,
/// the time the rules were checked at. Returns how many acted.
pub async fn run<H: Host>(host: &H, p: &Project, now: DateTime<Utc>) -> usize {
    let meta = host.meta();
    let at = now.timestamp();
    let Ok(orders) = meta.standing_orders(&p.id) else {
        return 0;
    };
    let open: Vec<StandingOrder> = orders
        .into_iter()
        .filter(|o| o.closed_at.is_none() && o.ends_at > at)
        .collect();
    if open.is_empty() {
        return 0;
    }
    let (Ok(rules), Ok(runs)) = (meta.alert_rules(&p.id), meta.standing_order_runs(&p.id)) else {
        return 0;
    };
    let mut acted = 0;
    for o in &open {
        let Some(row) = rules.iter().find(|r| r.key == o.rule) else {
            continue;
        };
        let Some(rule) = Rule::parse(&row.json) else {
            continue;
        };
        let used = runs.iter().filter(|r| r.order == o.id).count();
        let why = blocked(Some(&rule), o, at);
        let used = i64::try_from(used).unwrap_or(i64::MAX);
        if state(o, used, why.is_some(), at) != State::On {
            continue;
        }
        let Some((incident_at, cause)) = condition(meta, &p.id, o, &rule, row.check.as_deref(), at)
        else {
            continue;
        };
        if Box::pin(act(host, p, o, incident_at, &cause, at)).await {
            acted += 1;
        }
    }
    acted
}

/// What a run did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Did {
    /// The change, and a person can undo it.
    Undoable,
    /// The change, but what it left could not be read or written down:
    /// *Undo* is not offered, since nothing tells whether someone changed
    /// the object after it.
    Kept,
    /// Nothing: the change failed.
    Nothing,
}

impl Did {
    /// What OpenLens did, after its name, and what the person can do, up
    /// to the address of Alert rules.
    fn says(self, reaction: Reaction, target: &str) -> (String, &'static str) {
        match self {
            Self::Undoable => (
                reaction.done(target),
                "A standing order an admin switched on allows it. Undo it in Alert rules:",
            ),
            Self::Kept => (
                reaction.done(target),
                "A standing order an admin switched on allows it. This run has no Undo, because OpenLens could not write down what it left: to go back, switch it on again on its own page. The order is in Alert rules:",
            ),
            Self::Nothing => (
                format!("could not {}", reaction.words(target)),
                "A standing order asks for it, but the change failed. Do it by hand; the order is in Alert rules:",
            ),
        }
    }
}

/// Write down that the run `run` made its change, which left the object as
/// `after`.
fn done(meta: &Meta, project: &str, run: i64, after: Result<Option<String>, Error>) -> Did {
    // An empty fingerprint is no object's: the run is never undone.
    let hash = after.ok().flatten().unwrap_or_default();
    match meta.standing_order_done(project, run, &hash) {
        Ok(()) if !hash.is_empty() => Did::Undoable,
        _ => Did::Kept,
    }
}

/// Carry one order out: claim the run, write it to the audit log, make
/// the change, say so. The change is not made when the run cannot be
/// claimed or written down.
async fn act<H: Host>(
    host: &H,
    p: &Project,
    o: &StandingOrder,
    incident_at: i64,
    cause: &str,
    at: i64,
) -> bool {
    let meta = host.meta();
    let Some(reaction) = Reaction::parse(&o.reaction) else {
        return false;
    };
    // Off already: nothing to do, and no run is spent.
    if !matches!(
        objects::find(meta, &p.id, reaction, &o.target),
        Ok(Found::On)
    ) {
        return false;
    }
    let Ok(Some(run)) = meta.claim_standing_order(&p.id, &o.id, incident_at, at, cause) else {
        return false;
    };
    let detail = format!(
        "order {}: {}, because the alert rule `{}` fired ({cause})",
        o.id,
        reaction.words(&o.target),
        o.rule
    );
    if meta
        .audit(ACTOR, Some(&p.id), "orders.run", &detail)
        .is_err()
    {
        return false;
    }
    let switched = objects::switch(meta, &p.id, reaction, &o.target, false);
    let did = switched.map_or(Did::Nothing, |()| {
        let after = objects::fingerprint(meta, &p.id, reaction, &o.target);
        done(meta, &p.id, run, after)
    });
    if did == Did::Nothing {
        let _ = meta.audit(ACTOR, Some(&p.id), "orders.failed", &detail);
    }
    let where_to = format!(
        "{}/p/{}/rules#orders",
        host.public_url().unwrap_or_default(),
        p.id
    );
    let name = format!("{PREFIX}{}", o.id);
    let fired = format!("The alert rule `{}` fired: {cause}.", o.rule);
    let (what, next) = did.says(reaction, &o.target);
    let title = format!("{}: OpenLens {what}", p.name);
    let body = format!("{fired}\n{next} {where_to}");
    Box::pin(notify(host, &p.id, &title, &body, &name, false)).await;
    did != Did::Nothing
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project whose order just turned its flag off, and the run.
    fn acted() -> (Meta, String, i64) {
        let meta = Meta::in_memory().unwrap();
        let p = meta.create_project("shop", None).unwrap().id;
        let flag = r#"{"key":"editor","enabled":false,"rollout":50}"#;
        meta.save_flag(&p, "editor", flag).unwrap();
        let o = StandingOrder {
            id: "o1".into(),
            rule: "silence".into(),
            rule_seen: String::new(),
            reaction: Reaction::FlagOff.as_str().into(),
            target: "editor".into(),
            note: String::new(),
            created_at: 1,
            ends_at: i64::MAX,
            max_runs: 1,
            closed_at: None,
            closed_why: None,
        };
        assert!(meta.add_standing_order(&p, &o, 1).unwrap());
        let run = meta.claim_standing_order(&p, "o1", 2, 2, "silence");
        let run = run.unwrap().unwrap();
        (meta, p, run)
    }

    #[test]
    fn a_change_made_is_said_to_be_even_when_it_cannot_be_undone() {
        let run_of = |meta: &Meta, p: &str| {
            let orders = super::super::list(meta, p, 3).unwrap();
            orders[0].runs[0].clone()
        };
        let (meta, p, run) = acted();
        let after = objects::fingerprint(&meta, &p, Reaction::FlagOff, "editor");
        assert_eq!(done(&meta, &p, run, after), Did::Undoable);
        let r = run_of(&meta, &p);
        assert!(r.done && r.can_undo);

        // The read after the change failed, or found nothing.
        for after in [Err(Error::Storage("locked".into())), Ok(None)] {
            let (meta, p, run) = acted();
            assert_eq!(done(&meta, &p, run, after), Did::Kept);
            let r = run_of(&meta, &p);
            assert!(r.done && !r.can_undo);
        }

        let of = |d: Did| d.says(Reaction::FlagOff, "editor");
        assert_eq!(of(Did::Kept).0, of(Did::Undoable).0);
        assert!(!of(Did::Kept).1.contains("by hand"));
        assert!(of(Did::Nothing).0.starts_with("could not"));
    }
}
