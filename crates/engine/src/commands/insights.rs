//! `board.insights` (#1149, D-218): the comparisons made with the
//! board, the frictions of the recorded sessions, what the *Not great*
//! sessions met, and the server routes and outgoing hosts over the weeks.
//! Every one is a candidate with its numbers; the caller filters and
//! judges. The rules are in [`crate::candidates`].

use openlens_meta::Project;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::views::{as_value, board_of, insights};
use super::{Access, Caller, Command, Error, Host};
use crate::candidates::{Candidate, Compared, Pick, pick};
use crate::insights::found::{KINDS, PEOPLE};
use crate::{Filters, FullBoard};

/// The comparisons of `kind` ([`KINDS`]) on `subject`, over the default
/// windows of production, the least likely by chance first: `b` is its
/// board. Only what the kind comes from is read.
pub(super) async fn on<H: Host>(
    host: &H,
    p: &Project,
    b: &FullBoard,
    (kind, subject): (&str, &str),
) -> Result<Vec<Candidate>, Error> {
    let f = Filters::default();
    let all = match kind {
        "friction" => super::frictions::candidates(host, p, &f.environment, None).await?,
        "unhappy" => crate::unhappy::read::candidates(host, p, &f).await?.0,
        "route" | "dependency" => {
            crate::routes::drift::candidates(host.query(), &p.id, &f.environment)
                .await
                .map_err(|e| Error::Unavailable(e.to_string()))?
        }
        _ => b.comparisons().into_iter().cloned().collect(),
    };
    let on = |c: &Candidate| c.kind == kind && c.subject == subject;
    Ok(Compared::of(all.into_iter().filter(on).collect()).list)
}

/// The input of `board.insights`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsightsInput {
    /// Project id.
    pub project: String,
    /// The filters, as the board takes them.
    pub filters: Filters,
    /// Which candidates are listed, and in what order.
    #[serde(default)]
    pub pick: Pick,
}

/// `board.insights`: the candidates, paths to value, readiness and role
/// gaps.
pub struct Insights;

impl Command for Insights {
    const NAME: &'static str = "board.insights";
    const ACCESS: Access = Access::Read;
    type Input = InsightsInput;
    type Output = Value;

    async fn run<H: Host>(host: &H, _: &Caller, input: InsightsInput) -> Result<Value, Error> {
        input.pick.check(&KINDS).map_err(Error::Invalid)?;
        let (p, mut b) = board_of(host, &input.project, &input.filters).await?;
        let mut v = insights(&as_value(&b)?);
        let board = std::mem::take(&mut b.detail.compared);
        let f = &input.filters;
        // A recording and a route know no role, and a route's weeks span
        // the releases: read only when the filter would not lie.
        let frictions = async {
            match f.role {
                None => {
                    super::frictions::candidates(host, &p, &f.environment, f.release.as_deref())
                        .await
                }
                Some(_) => Ok(Vec::new()),
            }
        };
        let routes = async {
            if f.role.is_some() || f.release.is_some() {
                return Ok(Vec::new());
            }
            crate::routes::drift::candidates(host.query(), &p.id, &f.environment)
                .await
                .map_err(|e| Error::Unavailable(e.to_string()))
        };
        let unhappy = crate::unhappy::read::candidates(host, &p, f);
        let (frictions, unhappy, routes) =
            futures::join!(Box::pin(frictions), Box::pin(unhappy), Box::pin(routes));

        // Those three are extra: one that cannot be read is said, and
        // takes nothing down.
        let mut unavailable: Vec<String> = Vec::new();
        let mut list: Vec<Candidate> = board.list;
        for (what, read) in [("frictions", frictions), ("routes", routes)] {
            match read {
                Ok(more) => list.extend(more),
                Err(e) => unavailable.push(format!("{what}: {e}")),
            }
        }
        let ready = match unhappy {
            Ok((more, ready)) => {
                list.extend(more);
                Some(ready)
            }
            Err(e) => {
                unavailable.push(format!("unhappy: {e}"));
                None
            }
        };
        // One or two people are not two groups (#1002, D-160).
        if v["audience"] == "solo" {
            list.retain(|c| !PEOPLE.contains(&c.kind));
        }
        let mut all = Compared::of(list);
        all.not_kept += board.not_kept;
        let listed = as_value(&pick(all, &input.pick))?;
        if let (Some(out), Some(listed)) = (v.as_object_mut(), listed.as_object()) {
            // `filters` are the limits applied, under their own name.
            for (k, x) in listed {
                let k = if k == "filters" { "limits" } else { k.as_str() };
                out.insert(k.to_owned(), x.clone());
            }
        }
        if let Some(r) = v["readiness"].as_object_mut() {
            r.insert("unhappy".to_owned(), as_value(&ready)?);
        }
        if !unavailable.is_empty() {
            v["unavailable"] = as_value(&unavailable)?;
        }
        Ok(v)
    }
}
