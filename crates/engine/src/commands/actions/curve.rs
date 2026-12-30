//! `actions.curve` (#1321): the curve of one card, read apart from the list.
//! One that cannot be read is an error for it alone, and the card stays.

use openlens_featuremap::FeatureMap;

use super::*;
use crate::card_curves::{self, CardCurve, Drawn};
use crate::commands::goals;
use crate::findings::{self, Kind};

/// The input of `actions.curve`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CurveInput {
    /// Project id.
    pub project: String,
    /// The action's id.
    pub id: String,
}

/// What `actions.curve` gives.
#[derive(Debug, Clone, Serialize)]
pub struct ActionCurve {
    /// The action's id.
    pub id: String,
    /// Its curve; none when what it is about has no value a day.
    pub curve: Option<CardCurve>,
}

/// The finding behind the action `id`, as its kind and its subject.
fn behind(meta: &Meta, project: &str, id: &str) -> Result<(String, String), Error> {
    let is = |kind: &str, subject: &str| id_of(project, kind, subject) == id;
    let open = findings::open(meta, project).map_err(Error::Storage)?;
    if let Some(f) = open
        .iter()
        .find(|f| f.calls_for_action() && is(noted::KIND, &f.id.to_string()))
    {
        return Ok((noted::KIND.into(), f.id.to_string()));
    }
    if let Some(g) = goals::stored(meta, project)?
        .iter()
        .find(|g| is("goal", &g.id))
    {
        return Ok(("goal".into(), g.id.clone()));
    }
    // Acted on, and closed since.
    if let Some(t) = read(meta, project)?.into_iter().find(|t| t.id == id) {
        return Ok((t.finding.kind, t.finding.subject));
    }
    tickets::read(meta, project)?
        .into_iter()
        .find(|t| t.fp == id)
        .map(|t| (t.kind, t.subject))
        .ok_or_else(|| Error::Invalid("No such action (see next_actions).".into()))
}

/// What the curve of the action `id` draws, when it has one.
fn drawn(meta: &Meta, project: &str, id: &str) -> Result<Option<Drawn>, Error> {
    let (kind, subject) = behind(meta, project, id)?;
    if kind == "goal" {
        let goals = goals::stored(meta, project)?;
        let goal = goals.into_iter().find(|g| g.id == subject);
        return Ok(goal.map(|g| Drawn::Kpi(g.kpi)));
    }
    let Some(n) = subject.parse().ok().filter(|_| kind == noted::KIND) else {
        return Ok(None);
    };
    let f = findings::one(meta, project, n).map_err(Error::Storage)?;
    Ok(f.filter(|f| f.kind == Kind::Feature)
        .map(|f| Drawn::Feature(f.subject)))
}

/// `actions.curve`: the users a day of the feature that a finding is about,
/// or the KPI of a missed goal, over 28 days and the 28 before.
pub struct Curve;

impl Command for Curve {
    const NAME: &'static str = "actions.curve";
    const ACCESS: Access = Access::Read;
    type Input = CurveInput;
    type Output = ActionCurve;

    async fn run<H: Host>(host: &H, _: &Caller, input: CurveInput) -> Result<ActionCurve, Error> {
        let p = project(host, &input.project).await?;
        let map = host.feature_map(&p.id).await;
        let map = map.as_ref().map(|(m, v)| (m, *v));
        let curve = of_action(host, &p.id, map, &input.id).await?;
        Ok(ActionCurve {
            id: input.id,
            curve,
        })
    }
}

/// The curve of the action `id`, with the feature `map` of the project.
async fn of_action<H: Host>(
    host: &H,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    id: &str,
) -> Result<Option<CardCurve>, Error> {
    // The feature may have another key now, or none.
    let what = drawn(host.meta(), project, id)?.and_then(|d| match d {
        Drawn::Feature(key) => map
            .and_then(|(m, _)| m.current_key(&key))
            .map(|k| Drawn::Feature(k.to_owned())),
        kpi @ Drawn::Kpi(_) => Some(kpi),
    });
    let Some(what) = what else {
        return Ok(None);
    };
    card_curves::read(host.query(), project, map, &what, chrono::Utc::now())
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))
}

/// The curves of the cards of a page.
#[derive(Debug, Clone, Default)]
pub struct Curves {
    /// By the id of the action: its curve, or why it could not be read.
    pub of: BTreeMap<String, Result<Option<CardCurve>, String>>,
    /// The releases of production: their first day (YYYY-MM-DD) and name.
    pub releases: Vec<(String, String)>,
    /// The releases could not be read.
    pub releases_unread: bool,
}

/// The curves of the actions `ids`, those of a page ([`INBOX`] at most), read
/// side by side from the daily tables: no event, and not the list again. One
/// that cannot be read says so for itself; without the releases, the curves
/// show without their marks.
pub async fn curves<H: Host>(host: &H, project: &str, ids: &[&str]) -> Curves {
    let mut out = Curves::default();
    if ids.is_empty() {
        return out;
    }
    let map = host.feature_map(project).await;
    let map = map.as_ref().map(|(m, v)| (m, *v));
    let mut reads = Vec::with_capacity(ids.len());
    for id in ids {
        reads.push(of_action(host, project, map, id));
    }
    let reads = futures::future::join_all(reads).await;
    for (id, read) in ids.iter().zip(reads) {
        out.of
            .insert((*id).to_owned(), read.map_err(|e| e.to_string()));
    }
    if out.of.values().any(|c| matches!(c, Ok(Some(_)))) {
        match crate::board_filters::releases_seen(host.query(), project).await {
            Ok(all) => {
                out.releases = all
                    .into_iter()
                    .filter_map(|r| Some((r.first_seen.get(..10)?.to_owned(), r.release)))
                    .collect();
            }
            Err(_) => out.releases_unread = true,
        }
    }
    out
}
