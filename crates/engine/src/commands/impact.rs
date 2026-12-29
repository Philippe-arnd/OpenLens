//! The impact of a change as commands (#1089, D-247). `releases.impact`
//! reads it, for the app's CI on a pull request. `releases.arm` records
//! it against the commit the deploy step ships, so that the release of
//! that commit lists its guardrails first. Written in [`crate::impact`].

use serde::{Deserialize, Serialize};

use super::features::{Health, HealthInput, environment};
use super::{Access, Caller, Command, Error, Host};
use crate::impact::{
    self, Armed, DAYS, Impact, MAX_FEATURES, MAX_WATCHED, Matched, Reach, State, Touched,
};

/// The input of `releases.impact`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImpactInput {
    /// Project id (the REST route takes it from the path).
    #[serde(default)]
    pub project: String,
    /// The files the change touches, from the repository root.
    pub paths: Vec<String>,
    /// The environment read (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// `releases.impact`: the features a change touches, who uses them, and
/// the measures to read first once it ships.
pub struct GetImpact;

impl Command for GetImpact {
    const NAME: &'static str = "releases.impact";
    const ACCESS: Access = Access::Read;
    type Input = ImpactInput;
    type Output = Impact;

    async fn run<H: Host>(host: &H, _: &Caller, input: ImpactInput) -> Result<Impact, Error> {
        read(host, input).await
    }
}

/// The files given, trimmed: at least one, none too long.
fn files(paths: &[String]) -> Result<Vec<String>, Error> {
    let files: Vec<String> = paths
        .iter()
        .map(|f| f.trim())
        .filter(|f| !f.is_empty())
        .map(str::to_owned)
        .collect();
    if files.is_empty() {
        return Err(Error::Invalid(
            "give the files the change touches in `paths`".to_owned(),
        ));
    }
    Ok(files)
}

fn unread(e: &crate::EngineError) -> Error {
    match e {
        crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
        crate::EngineError::Query(_) | crate::EngineError::Unread(_) => {
            Error::Unavailable(e.to_string())
        }
    }
}

async fn read<H: Host>(host: &H, input: ImpactInput) -> Result<Impact, Error> {
    let files = files(&input.paths)?;
    let env = environment(input.environment.as_deref())?;
    let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
    let map = host.feature_map(&p.id).await.map(|(m, _)| m);
    let m = map
        .as_ref()
        .map_or_else(Matched::default, |m| impact::matched(m, &files));
    let state = if map.is_none() {
        State::NoMap
    } else {
        m.state()
    };
    let mut out = Impact {
        project: p.id.clone(),
        environment: env.clone(),
        days: DAYS,
        state,
        summary: String::new(),
        guardrails: Vec::new(),
        features: Vec::new(),
        features_more: m.features.len().saturating_sub(MAX_FEATURES),
        reach: Reach::default(),
        files: if map.is_none() { files.len() } else { m.files },
        unmatched: m.unmatched,
        unmatched_files: m.unmatched_files.clone(),
        skipped: m.skipped,
        notes: Vec::new(),
        markdown: String::new(),
    };
    if let Some(map) = map.as_ref().filter(|_| state == State::Touched) {
        let f = crate::Filters {
            environment: env.clone(),
            ..crate::Filters::default()
        };
        let keys: Vec<String> = m.features.iter().map(|(k, _)| k.clone()).collect();
        let (reach, each) = impact::reach(host.query(), &p.id, map, &f, &keys)
            .await
            .map_err(|e| unread(&e))?;
        out.reach = reach;
        let mut touched: Vec<Touched> = m
            .features
            .iter()
            .map(|(k, files)| {
                let (users, accounts) = each.get(k).copied().unwrap_or_default();
                Touched {
                    key: k.clone(),
                    name: map
                        .features
                        .iter()
                        .find(|x| &x.key == k)
                        .map_or_else(|| k.clone(), |x| x.name.clone()),
                    files: *files,
                    users,
                    accounts,
                }
            })
            .collect();
        // Stable: features with as many users keep the map's order.
        touched.sort_by_key(|t| std::cmp::Reverse(t.users));
        touched.truncate(MAX_FEATURES);
        watch(host, &p.id, &env, map, &touched, &mut out).await;
        out.features = touched;
        out.notes.push(
            "Counts only, before the merge. OpenLens gives the numbers; what they mean is yours to judge."
                .to_owned(),
        );
    }
    if m.skipped > 0 {
        out.notes.push(format!(
            "{} changed files were not matched: past the bounds of one call.",
            m.skipped
        ));
    }
    if m.unmatched > 0 && state != State::NoPaths {
        out.notes.push(
            "A file in no feature may be plumbing. If it serves one, add its folder to that feature's `paths`. The map read is the one pushed to OpenLens, not the one of this change."
                .to_owned(),
        );
    }
    out.summary = impact::summary(state, m.features.len(), out.files, &out.reach);
    out.markdown = impact::markdown(&out);
    Ok(out)
}

/// The guardrails of the first [`MAX_WATCHED`] features of `touched`,
/// their health read two features at a time, as the handbook does.
async fn watch<H: Host>(
    host: &H,
    project: &str,
    env: &str,
    map: &openlens_featuremap::FeatureMap,
    touched: &[Touched],
    out: &mut Impact,
) {
    let caller = Caller::default();
    let full: Vec<&openlens_featuremap::Feature> = touched
        .iter()
        .take(MAX_WATCHED)
        .filter_map(|t| map.features.iter().find(|f| f.key == t.key))
        .collect();
    for pair in full.chunks(crate::handbook::READ_AT_ONCE) {
        let runs = pair.iter().map(|f| {
            Health::run(
                host,
                &caller,
                HealthInput {
                    project: project.to_owned(),
                    key: f.key.clone(),
                    environment: Some(env.to_owned()),
                },
            )
        });
        let found = futures::future::join_all(runs).await;
        for (f, h) in pair.iter().zip(found) {
            match h {
                Ok(h) => {
                    out.guardrails.extend(impact::guardrails(f, &h));
                    if f.success.is_none() {
                        out.notes.push(format!(
                            "`{}` has no success event, so its task completion cannot be compared.",
                            f.key
                        ));
                    }
                }
                Err(_) => out.notes.push(format!(
                    "The measures of `{}` could not be read right now.",
                    f.key
                )),
            }
        }
    }
    if touched.len() > MAX_WATCHED {
        out.notes.push(format!(
            "Guardrails are those of the {MAX_WATCHED} features with the most people."
        ));
    }
}

/// The input of `releases.arm`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArmInput {
    /// Project id (the REST route takes it from the path).
    #[serde(default)]
    pub project: String,
    /// The commit that ships the change (7 to 64 hex digits), the one its
    /// release is recorded with.
    #[serde(default)]
    pub commit: String,
    /// The files the change touches, from the repository root.
    pub paths: Vec<String>,
    /// The environment it ships to (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// An impact as recorded.
#[derive(Debug, Clone, Serialize)]
pub struct Recorded {
    /// The environment.
    pub environment: String,
    /// The commit already had an impact: it is kept, and given here. Its
    /// values are from before the release.
    pub duplicate: bool,
    /// What the release of the commit lists first.
    pub armed: Armed,
}

/// `releases.arm`: record the impact of a change against its commit, once.
/// The server reads the numbers itself: the caller gives files only.
pub struct Arm;

impl Command for Arm {
    const NAME: &'static str = "releases.arm";
    const ACCESS: Access = Access::Write;
    type Input = ArmInput;
    type Output = Recorded;

    async fn run<H: Host>(host: &H, _: &Caller, input: ArmInput) -> Result<Recorded, Error> {
        let commit = crate::deploys::commit(&input.commit)
            .ok_or_else(|| Error::Invalid("commit must be 7 to 64 hex digits".to_owned()))?;
        let env = environment(input.environment.as_deref())?;
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let now = chrono::Utc::now().timestamp();
        if let Some(armed) = kept(host, &p.id, &env, &commit, now)? {
            return Ok(Recorded {
                environment: env,
                duplicate: true,
                armed,
            });
        }
        let i = read(
            host,
            ImpactInput {
                project: p.id.clone(),
                paths: input.paths,
                environment: Some(env.clone()),
            },
        )
        .await?;
        let armed = Armed::of(&i, &commit, now);
        let body = serde_json::to_string(&armed).map_err(|e| Error::Storage(e.to_string()))?;
        let added = host
            .meta()
            .record_release_impact(&p.id, &env, &commit, &body, now)
            .map_err(|e| Error::Storage(e.to_string()))?;
        // Another call recorded it meanwhile: the first one stays.
        let first = if added {
            None
        } else {
            kept(host, &p.id, &env, &commit, now)?
        };
        Ok(Recorded {
            environment: env,
            duplicate: !added,
            armed: first.unwrap_or(armed),
        })
    }
}

/// The impact kept for `commit`, when there is one that reads.
fn kept<H: Host>(
    host: &H,
    project: &str,
    env: &str,
    commit: &str,
    now: i64,
) -> Result<Option<Armed>, Error> {
    Ok(host
        .meta()
        .release_impact(project, env, commit, now)
        .map_err(|e| Error::Storage(e.to_string()))?
        .and_then(|(_, body)| serde_json::from_str(&body).ok()))
}
