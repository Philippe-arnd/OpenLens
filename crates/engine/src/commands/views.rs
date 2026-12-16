//! The trimmed reads the agent tools return (#690, rule 10): the map's
//! overview, its suggested changes and the relations of one feature, the
//! board's insights and the KPI report. Each picks or filters fields of a
//! read that exists already (map health, relations, the board, the
//! breakdown). They were computed inside the MCP tools; moved here as is,
//! so the REST API, the CLI and MCP give the same answer.

use openlens_featuremap::FeatureMap;
use openlens_meta::Project;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::explore::{Breakdown, BreakdownInput, breakdown_report};
use super::{Access, Caller, Command, Error, Host};
use crate::{EngineError, Filters, Window};

/// The suggestions `featuremap.suggestions` lists when no limit is asked.
pub const DEFAULT_SUGGESTIONS: u64 = 10;
/// The most suggestions it lists.
pub const MAX_SUGGESTIONS: u64 = 50;

/// What the commands of the map say when the project has none.
pub const NO_MAP: &str = "no feature map yet: push one (openlens-cli features push)";

/// A project read with filters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilteredInput {
    /// Project id.
    pub project: String,
    /// The filters, as the board and map health take them.
    pub filters: Filters,
}

/// The input of `featuremap.suggestions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestionsInput {
    /// Project id.
    pub project: String,
    /// The filters, as map health takes them.
    pub filters: Filters,
    /// Suggestions listed, 1 to [`MAX_SUGGESTIONS`]
    /// ([`DEFAULT_SUGGESTIONS`] when absent).
    #[serde(default)]
    pub limit: Option<u64>,
}

/// The input of `featuremap.relations`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelationsInput {
    /// Project id.
    pub project: String,
    /// The filters, as map health takes them.
    pub filters: Filters,
    /// Only the relations this feature key is part of.
    #[serde(default)]
    pub feature: Option<String>,
}

/// The input of `board.kpi_report`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KpiInput {
    /// Project id.
    pub project: String,
    /// The board's filters and window.
    pub filters: Filters,
    /// Also the breakdown by this dimension (`role`, `plan`, `account`,
    /// `environment`, `release`, `page` or `feature`).
    #[serde(default)]
    pub by: Option<String>,
}

fn unavailable(e: EngineError) -> Error {
    Error::Unavailable(e.to_string())
}

fn as_value<T: Serialize>(v: &T) -> Result<Value, Error> {
    serde_json::to_value(v).map_err(|e| Error::Unavailable(e.to_string()))
}

async fn project<H: Host>(host: &H, id: &str) -> Result<Project, Error> {
    host.project(id).await.ok_or(Error::NotFound)
}

/// The project and its map in force, with its version.
async fn with_map<H: Host>(host: &H, id: &str) -> Result<(Project, FeatureMap, i64), Error> {
    let p = project(host, id).await?;
    let (m, version) = host
        .feature_map(&p.id)
        .await
        .ok_or_else(|| Error::Invalid(NO_MAP.into()))?;
    Ok((p, m, version))
}

/// Map health as JSON, as `GET …/feature-map/health` answers it.
async fn health<H: Host>(host: &H, project: &str, f: &Filters) -> Result<Value, Error> {
    let (p, m, version) = with_map(host, project).await?;
    let h = crate::map_health_in(host.query(), &p.id, &m, Some(version), f)
        .await
        .map_err(unavailable)?;
    as_value(&h)
}

/// The board as JSON, as `GET …/board` answers it.
async fn board<H: Host>(host: &H, project_id: &str, f: &Filters) -> Result<Value, Error> {
    let p = project(host, project_id).await?;
    let map = host.feature_map(&p.id).await;
    let b = host
        .board(&p.id, f, map.as_ref().map(|(m, v)| (m, *v)))
        .await
        .map_err(unavailable)?;
    as_value(&b)
}

/// The overview of map health `h`: score, coverage, features, areas and
/// the adoption ladder.
#[must_use]
pub fn overview(h: &Value) -> Value {
    json!({
        "audience": h["audience"],
        "audience_note": h["audience_note"],
        "score": h["score"],
        "coverage": h["coverage"],
        "features": h["features"],
        "areas": h["areas"],
        "ladder": h["ladder"],
    })
}

/// The findings of map health `h` that come with a fix, at most `limit`
/// of them (see [`SuggestionsInput::limit`]), each as a change to make.
#[must_use]
pub fn suggestions(h: &Value, limit: Option<u64>) -> Value {
    let limit = limit.unwrap_or(DEFAULT_SUGGESTIONS);
    let limit = usize::try_from(limit.clamp(1, MAX_SUGGESTIONS)).unwrap_or(10);
    let picks: Vec<Value> = h["findings"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|f| !f["fix"].is_null())
                .take(limit)
                .map(|f| json!({ "change": f["message"], "evidence": f["evidence"], "patch": f["fix"], "feature": f["feature"], "impact": f["impact"] }))
                .collect()
        })
        .unwrap_or_default();
    json!({ "score": h["score"], "suggestions": picks, "apply": "edit openlens.features.yaml, then push_feature_map" })
}

/// The board `b`'s audience, insights, paths to value, readiness and
/// role gaps. With a solo audience (#1002, D-160) the readiness is null,
/// not enough people to tell, and `audience_note` says why.
#[must_use]
pub fn insights(b: &Value) -> Value {
    let solo = b["audience"] == "solo";
    let (note, readiness) = if solo {
        (crate::audience::Audience::Solo.note(), Value::Null)
    } else {
        (None, b["readiness"].clone())
    };
    json!({
        "audience": b["audience"],
        "audience_note": note,
        "insights": b["insights"],
        "paths_to_value": b["journeys"],
        "readiness": readiness,
        "role_gaps": b["role_gaps"],
        "feature_map_version": b["map_version"],
    })
}

/// The KPI report of board `b`: its headline numbers, the top features,
/// roles and releases, the plans when the map declares them, and the
/// `breakdown` (as `GET …/breakdown` answers it, or null).
#[must_use]
pub fn kpi_report(b: &Value, breakdown: Value) -> Value {
    let top = |k: &str, n: usize| {
        json!(
            b[k].as_array()
                .map(|a| a.iter().take(n).cloned().collect::<Vec<_>>())
        )
    };
    let mut report = json!({
        "role_rule": "role at event time",
        "breakdown": breakdown,
        "filters": b["filters"],
        "users": b["users"],
        "sessions": b["sessions"],
        "vitals": b["vitals"],
        "features": top("features", 8),
        "roles": top("roles", 8),
        "releases": top("releases", 2),
        "total_events": b["total_events"],
    });
    // Plans (#712, D-113): only when the map declares them.
    if !b["plans"].is_null() {
        report["plans"] = b["plans"].clone();
        report["plan_rule"] = json!("plan at event time");
    }
    report
}

/// `featuremap.overview`: map health's score, coverage, features, areas
/// and adoption ladder.
pub struct MapOverview;

impl Command for MapOverview {
    const NAME: &'static str = "featuremap.overview";
    const ACCESS: Access = Access::Read;
    type Input = FilteredInput;
    type Output = Value;

    async fn run<H: Host>(host: &H, _: &Caller, input: FilteredInput) -> Result<Value, Error> {
        Ok(overview(
            &health(host, &input.project, &input.filters).await?,
        ))
    }
}

/// `featuremap.suggestions`: the changes to the map that map health
/// suggests, each with its evidence and patch.
pub struct MapSuggestions;

impl Command for MapSuggestions {
    const NAME: &'static str = "featuremap.suggestions";
    const ACCESS: Access = Access::Read;
    type Input = SuggestionsInput;
    type Output = Value;

    async fn run<H: Host>(host: &H, _: &Caller, input: SuggestionsInput) -> Result<Value, Error> {
        let h = health(host, &input.project, &input.filters).await?;
        Ok(suggestions(&h, input.limit))
    }
}

/// `featuremap.relations`: the relations inferred between features
/// (#483), or only those of one feature, after the project's audience.
pub struct MapRelations;

impl Command for MapRelations {
    const NAME: &'static str = "featuremap.relations";
    const ACCESS: Access = Access::Read;
    type Input = RelationsInput;
    type Output = Value;

    async fn run<H: Host>(host: &H, _: &Caller, input: RelationsInput) -> Result<Value, Error> {
        if let Some(k) = input
            .feature
            .as_deref()
            .filter(|k| !openlens_featuremap::valid_key(k))
        {
            return Err(Error::Invalid(format!("`{k}` is not a feature key")));
        }
        let (p, m, version) = with_map(host, &input.project).await?;
        let mut r =
            crate::feature_relations(host.query(), &p.id, &m, Some(version), &input.filters)
                .await
                .map_err(unavailable)?;
        if let Some(k) = input.feature.as_deref() {
            r.retain(|x| x.first == k || x.then == k);
        }
        // A solo audience (#1002, D-160): no lift, no value claimed.
        let audience = crate::audience::read(host.query(), &p.id, chrono::Utc::now())
            .await
            .map_err(unavailable)?;
        crate::audience::hide(audience, &mut r);
        Ok(json!({ "audience": audience, "audience_note": audience.note(), "relations": r }))
    }
}

/// `board.insights`: the board's insights, paths to value, readiness and
/// role gaps.
pub struct Insights;

impl Command for Insights {
    const NAME: &'static str = "board.insights";
    const ACCESS: Access = Access::Read;
    type Input = FilteredInput;
    type Output = Value;

    async fn run<H: Host>(host: &H, _: &Caller, input: FilteredInput) -> Result<Value, Error> {
        let mut v = insights(&board(host, &input.project, &input.filters).await?);
        // Frictions across recorded sessions (#961, D-155): the top groups
        // as `friction` cards, subject `<page>:<element>`, ranked with
        // the board's.
        let p = project(host, &input.project).await?;
        let extra = super::frictions::cards(host, &p, input.filters.release.as_deref()).await;
        if !extra.is_empty()
            && let Some(cards) = v["insights"].as_array_mut()
        {
            cards.extend(extra.iter().filter_map(|c| serde_json::to_value(c).ok()));
            cards.sort_by(|a, b| {
                let score = |c: &Value| c["score"].as_f64().unwrap_or(0.0);
                score(b).total_cmp(&score(a))
            });
        }
        Ok(v)
    }
}

/// `board.kpi_report`: the board's KPIs, trimmed for an agent, and a
/// breakdown by one dimension when asked.
pub struct KpiReport;

impl Command for KpiReport {
    const NAME: &'static str = "board.kpi_report";
    const ACCESS: Access = Access::Read;
    type Input = KpiInput;
    type Output = Value;

    async fn run<H: Host>(host: &H, caller: &Caller, input: KpiInput) -> Result<Value, Error> {
        let b = board(host, &input.project, &input.filters).await?;
        let breakdown = match input.by {
            Some(by) => {
                // The breakdown reads its own fixed windows, whatever the
                // board's window (as `GET …/breakdown` does).
                let filters = Filters {
                    window: Window::Fixed,
                    ..input.filters
                };
                let rows = Breakdown::run(
                    host,
                    caller,
                    BreakdownInput {
                        project: input.project,
                        filters,
                        by: by.clone(),
                    },
                )
                .await?;
                breakdown_report(&by, &rows)
            }
            None => Value::Null,
        };
        Ok(kpi_report(&b, breakdown))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A finding without a fix is not a suggestion, and the limit holds
    /// within its bounds.
    #[test]
    fn suggestions_keep_the_findings_with_a_fix_within_the_limit() {
        let finding = |fix: Value| json!({"message": "m", "fix": fix, "feature": "a"});
        let mut findings = vec![finding(Value::Null)];
        findings.extend((0..60).map(|i| finding(json!(format!("patch {i}")))));
        let total = findings.len();
        let h = json!({"score": 70, "findings": findings});
        let n = |limit| {
            suggestions(&h, limit)["suggestions"]
                .as_array()
                .map(Vec::len)
        };
        assert!(n(None) < n(Some(MAX_SUGGESTIONS + 10)));
        assert!(n(Some(0)) > Some(0), "at least one");
        assert!(n(Some(MAX_SUGGESTIONS + 10)) < Some(total));
        assert!(
            suggestions(&h, Some(1))["suggestions"][0]["patch"] == json!("patch 0"),
            "the finding without a fix is skipped"
        );
    }

    /// A solo audience (#1002, D-160) leads the insights, and its
    /// readiness is null, not "1 user of 16": not enough people to tell.
    #[test]
    fn a_solo_audience_has_no_readiness() {
        let b = |a: &str| json!({"audience": a, "readiness": {"judged_users": 1, "needed": 16}});
        let solo = insights(&b("solo"));
        assert!(solo["readiness"].is_null(), "{solo}");
        assert!(
            solo["audience_note"]
                .as_str()
                .is_some_and(|n| n.contains("not enough people"))
        );
        let normal = insights(&b("normal"));
        assert_eq!(normal["readiness"], b("normal")["readiness"]);
        assert!(normal["audience_note"].is_null());
    }
}
