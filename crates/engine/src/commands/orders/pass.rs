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
use super::{PREFIX, Reaction, State, blocked, state};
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
    let after = objects::switch(meta, &p.id, reaction, &o.target, false)
        .and_then(|()| objects::fingerprint(meta, &p.id, reaction, &o.target));
    let where_to = format!(
        "{}/p/{}/actions",
        host.public_url().unwrap_or_default(),
        p.id
    );
    let name = format!("{PREFIX}{}", o.id);
    let fired = format!("The alert rule `{}` fired: {cause}.", o.rule);
    let (title, body, done) = match after {
        Ok(Some(hash)) => {
            // Not written: the change stays, and *Undo* is not offered.
            let _ = meta.standing_order_done(&p.id, run, &hash);
            (
                format!("{}: OpenLens {}", p.name, reaction.done(&o.target)),
                format!(
                    "{fired}\nA standing order an admin switched on allows it. Undo it in Next actions: {where_to}"
                ),
                true,
            )
        }
        Ok(None) | Err(_) => {
            let _ = meta.audit(ACTOR, Some(&p.id), "orders.failed", &detail);
            (
                format!(
                    "{}: OpenLens could not {}",
                    p.name,
                    reaction.words(&o.target)
                ),
                format!(
                    "{fired}\nA standing order asks for it, but the change failed. Do it by hand; the order is in Next actions: {where_to}"
                ),
                false,
            )
        }
    };
    Box::pin(notify(host, &p.id, &title, &body, &name, false)).await;
    done
}
