//! The next action of a recorded finding (#1144, #1091): a conclusion
//! whose author gave a priority or a next step asks for a decision. Its
//! place in the list is the priority its author gave, not a judgement of
//! OpenLens (D-200).

use openlens_featuremap::FeatureMap;
use openlens_meta::Meta;

use super::{Fact, Finding};
use crate::app_text::{code, inert, one_line};
use crate::commands::tickets::Parts;
use crate::findings::{self, Kind};
use crate::release_git::segment;

/// The kind of these actions.
pub(crate) const KIND: &str = "finding";
/// Numbers of the finding an action repeats at most.
const NUMBERS: usize = 5;
/// Longest release name a ticket repeats, in characters.
const NAME: usize = 200;

/// What an action or a ticket says of it. An account is not named: the
/// text stays after the account no longer has enough people (D-117).
fn said(f: &findings::Finding) -> (String, Vec<String>) {
    // Never a person's name: the agent files this text as an issue, and the
    // repository may be public.
    let by = format!("Recorded {}", f.public_byline());
    if f.kind == Kind::Account {
        return (
            format!("An account: {}", findings::words(&f.latest.said.conclusion)),
            vec![format!("Finding {} names it and says why.", f.id), by],
        );
    }
    let s = &f.latest.said;
    let evidence = std::iter::once(s.reason.clone())
        .chain(s.next_step.as_ref().map(|n| format!("Next step: {n}")))
        .chain(s.numbers.iter().take(NUMBERS).map(findings::Number::line))
        .chain(std::iter::once(by))
        .collect();
    (f.headline(), evidence)
}

/// Its numbers, to draw. None for an account: a label can name it.
fn numbers(f: &findings::Finding) -> Vec<Fact> {
    if f.kind == Kind::Account {
        return Vec::new();
    }
    let kept = f.latest.said.numbers.iter().take(NUMBERS);
    kept.cloned().map(Fact::of).collect()
}

/// The page a finding is best read next to, as a path of the app.
fn page(pid: &str, f: &findings::Finding) -> String {
    match f.kind {
        Kind::Release => format!("/p/{pid}/releases"),
        Kind::Ticket => format!("/p/{pid}/actions/{}", f.subject),
        Kind::Feature => format!("/p/{pid}/features/{}", f.subject),
        Kind::Account | Kind::App => format!("/p/{pid}"),
    }
}

fn outcomes(map: Option<&FeatureMap>, f: &findings::Finding) -> Vec<crate::outcomes::Named> {
    match (map, f.kind) {
        (Some(m), Kind::Feature) => crate::outcomes::of_feature(m, &f.subject),
        _ => Vec::new(),
    }
}

/// The actions of the open findings that ask for something.
pub(super) fn all(
    meta: &Meta,
    pid: &str,
    map: Option<&FeatureMap>,
) -> Result<Vec<Finding>, String> {
    Ok(findings::open(meta, pid)?
        .iter()
        .filter(|f| f.calls_for_action())
        .map(|f| {
            let (title, evidence) = said(f);
            Finding {
                kind: KIND.into(),
                subject: f.id.to_string(),
                title,
                evidence,
                numbers: numbers(f),
                links: vec![page(pid, f)],
                priority: f.latest.said.priority,
                written: Some(f.latest.at.clone()),
                app_outcomes: outcomes(map, f),
            }
        })
        .collect())
}

/// The feature the finding `id` is about, when it is about one.
pub(crate) fn feature(meta: &Meta, pid: &str, id: &str) -> Option<String> {
    let f = findings::one(meta, pid, id.parse().ok()?).ok()??;
    (f.kind == Kind::Feature).then_some(f.subject)
}

/// What `tickets.draft` writes for release `release` of `env`, from the
/// open finding that says it regressed: any release, the newest or not.
pub(crate) fn regressed(
    meta: &Meta,
    pid: &str,
    base: &str,
    (env, release): (&str, &str),
) -> Result<Parts, String> {
    let all = findings::open(meta, pid)?;
    let f = findings::on(&all, Kind::Release, release, env).ok_or(
        "No open finding is about this release. Record what you conclude with `record_finding` (kind `release`, conclusion `regressed`), then draft again.",
    )?;
    if f.latest.said.conclusion != "regressed" {
        return Err(format!(
            "The open finding on this release says {}, not regressed. Draft it with kind `finding` and subject {}, or revise it first.",
            findings::words(&f.latest.said.conclusion),
            f.id
        ));
    }
    let (headline, evidence) = said(f);
    let step = f.latest.said.next_step.as_deref();
    Ok((
        format!("Fix the regression of {}", one_line(release)),
        inert(&headline),
        evidence.iter().map(|e| inert(e)).collect(),
        vec![
            format!("Releases: {base}/releases?env={}", segment(env)),
            format!("Home: {base}"),
        ],
        None,
        format!(
            "If we fix what {} broke{}, the finding no longer holds and can be closed.",
            code(release, NAME),
            step.map_or_else(String::new, |s| format!(" ({})", inert(s)))
        ),
    ))
}

/// What `tickets.draft` writes for the finding `id`: title, problem,
/// evidence, links, metric and hypothesis. `base` is the project's
/// address.
pub(crate) fn draft(
    meta: &Meta,
    pid: &str,
    map: &Option<(FeatureMap, i64)>,
    base: &str,
    id: &str,
) -> Result<Parts, String> {
    let gone = || "This finding is not open any more.".to_owned();
    let f = findings::one(meta, pid, id.parse().map_err(|_| gone())?)?
        .filter(|f| f.closed.is_none())
        .ok_or_else(gone)?;
    let (title, evidence) = said(&f);
    let metric = map
        .as_ref()
        .filter(|_| f.kind == Kind::Feature)
        .and_then(|(m, _)| m.features.iter().find(|x| x.key == f.subject))
        .filter(|x| x.success.is_some())
        .map(|x| format!("success:{}", x.key));
    let step = f
        .latest
        .said
        .next_step
        .as_deref()
        .filter(|_| f.kind != Kind::Account)
        .unwrap_or("the finding's cause");
    let at = page(pid, &f);
    let at = at.strip_prefix(&format!("/p/{pid}")).unwrap_or("");
    Ok((
        one_line(&title),
        inert(&title),
        evidence.iter().map(|e| inert(e)).collect(),
        vec![format!("Where to look: {base}{at}")],
        metric,
        format!(
            "If we act on it ({}), the finding no longer holds and can be closed.",
            inert(step)
        ),
    ))
}
