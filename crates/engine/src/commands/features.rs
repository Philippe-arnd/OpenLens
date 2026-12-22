//! Feature health as a command (#1062, D-169): `features.health`, one
//! verdict in words for a feature (Healthy, Used but painful, Unused,
//! Broken, or Not enough data) from its adoption, the errors on its pages,
//! where people struggle on it, the speed of its pages and its feedback.
//! The feature page, `GET /api/projects/{id}/features/{key}/health`,
//! `openlens-cli feature-health` and the MCP `feature_health` tool run it.
//! The rules are in [`crate::feature_health`].
//!
//! `features.handbook` (#1081, D-174) is the product handbook: every
//! feature of the map with its facts, its health as the feature page
//! judges it (read by the host in the background), the releases that
//! touched its code and the tickets that name it. Written in
//! [`crate::handbook`].
//!
//! `features.subtraction` (#1082, D-176) is the subtraction review: what
//! each feature costs against what it gives, the features to retire or
//! simplify first. Written in [`crate::subtraction`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::feature_health::{
    self, DAYS, FRICTION_DAYS, FeatureHealth, Measures, NOT_READ, PageHealth, Said, Struggle,
    Unread, read,
};
use crate::frictions::Filter;
use crate::session_digest::Kind;

/// The longest key or environment taken, in bytes.
const MAX_TEXT: usize = 200;
/// The longest feedback text quoted, in characters.
const MAX_QUOTE: usize = 80;

/// The input of `features.health`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HealthInput {
    /// Project id.
    pub project: String,
    /// The feature's key (an old key counts as the feature renamed from it).
    pub key: String,
    /// The environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// `features.health`: a feature's health in words.
pub struct Health;

impl Command for Health {
    const NAME: &'static str = "features.health";
    const ACCESS: Access = Access::Read;
    type Input = HealthInput;
    type Output = FeatureHealth;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: HealthInput,
    ) -> Result<FeatureHealth, Error> {
        let asked = input.key.trim();
        if asked.is_empty() || asked.len() > MAX_TEXT {
            return Err(Error::Invalid(format!(
                "key must be a feature key of 1 to {MAX_TEXT} bytes"
            )));
        }
        let env = match input.environment.as_deref().map(str::trim) {
            None | Some("") => crate::releases::PRODUCTION.to_owned(),
            Some(e) if e.len() > MAX_TEXT => {
                return Err(Error::Invalid(format!(
                    "environment is longer than {MAX_TEXT} bytes"
                )));
            }
            Some(e) => e.to_owned(),
        };
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let Some((map, _)) = host.feature_map(&p.id).await else {
            return Err(Error::Invalid(
                "no feature map: declare the features first".to_owned(),
            ));
        };
        let Some(feature) = map
            .current_key(asked)
            .and_then(|k| map.features.iter().find(|x| x.key == k))
        else {
            return Err(Error::Invalid(format!(
                "no feature `{asked}` in the feature map"
            )));
        };
        let key = feature.key.clone();
        let f = crate::Filters {
            environment: env.clone(),
            ..crate::Filters::default()
        };
        let src = crate::source(Some(&map));
        let q = host.query();
        // Each measure degrades on its own: one that cannot be read is
        // said under *Not checked*, and the others still judge.
        let mut unread = Vec::new();
        let pages = read::pages(q, &p.id, &src, &f, &key, false)
            .await
            .unwrap_or_else(|_| {
                unread.push(Unread::Pages);
                Vec::new()
            });
        let paths: Vec<String> = pages.iter().map(|(x, _)| x.clone()).collect();
        let only = Filter {
            feature: Some(key.clone()),
            pages: paths.clone(),
            environment: Some(env.clone()),
            ..Filter::default()
        };
        // Its tasks (D-165), for a completion target and its draft: only
        // with a success event declared.
        let completion = async {
            match feature.success.as_deref() {
                Some(ok) => Some(read::completion(q, &p.id, &src, &f, &key, ok).await),
                None => None,
            }
        };
        let (usage, errors, roles, speed, found, said, completion, mood) = futures::join!(
            read::usage(q, &p.id, &src, &f, &key, feature.success.as_deref()),
            read::errors(q, &p.id, &src, &f, &key, &paths),
            read::roles(q, &p.id, &src, &f, &key),
            read::speed(q, &p.id, &src, &f, &pages),
            super::frictions::compute(host, &p, FRICTION_DAYS, &only, false),
            crate::feedback::feedback(
                q,
                &p.id,
                Some(&map),
                &f,
                Some(key.as_str()),
                DAYS,
                caller.detail,
                1,
                None
            ),
            completion,
            // How people feel on its pages (#1120): said, never weighed.
            crate::mood_score::feature(q, &p.id, &src, &f, &key, DAYS),
        );
        let (mut pages, speed) = speed.unwrap_or_else(|_| {
            unread.push(Unread::Speed);
            let pages = pages
                .iter()
                .map(|(path, events)| PageHealth {
                    path: path.clone(),
                    events: *events,
                    rating: NOT_READ,
                    ..PageHealth::default()
                })
                .collect();
            (pages, None)
        });
        // Frictions and feedback are signals among others: without them
        // the verdict says what it could not check.
        let struggle = found.ok().map(|r| {
            for page in &mut pages {
                for g in r
                    .groups
                    .iter()
                    .filter(|g| g.page.as_ref() == Some(&page.path))
                {
                    if matches!(g.kind, Kind::Error | Kind::FailedRequest) {
                        page.errors += 1;
                    } else {
                        page.frictions += 1;
                    }
                }
            }
            let mut note = r.note;
            if unread.contains(&Unread::Pages) {
                note.push_str(super::frictions::PAGES_UNREAD);
            }
            Struggle {
                seen: r.seen,
                touched: r.touched,
                touched_before: r.touched_before,
                kinds: r.kinds,
                groups: r.groups,
                note,
            }
        });
        let said = said.ok().map(|x| Said {
            total: x.total,
            rated: x.total - x.unrated,
            mean: x.mean_rating,
            latest: x
                .latest
                .iter()
                .find(|i| !i.text.trim().is_empty())
                .map(|i| i.text.trim().chars().take(MAX_QUOTE).collect()),
        });
        let use_ = usage.unwrap_or_else(|_| {
            unread.push(Unread::Adoption);
            feature_health::Use::default()
        });
        let errors = errors.unwrap_or_else(|_| {
            unread.push(Unread::Errors);
            feature_health::Errors::default()
        });
        let roles = roles.unwrap_or_else(|_| {
            unread.push(Unread::Roles);
            Vec::new()
        });
        let completion = match completion {
            Some(Ok(c)) => Some(c),
            Some(Err(_)) => {
                unread.push(Unread::Completion);
                None
            }
            None => None,
        };
        let m = Measures {
            use_,
            errors,
            struggle,
            pages,
            speed,
            said,
            roles,
            unread,
            retiring: feature.is_retiring(),
            completion,
            targets: feature.targets,
            mood: mood.ok().flatten(),
        };
        Ok(feature_health::judge(&key, &feature.name, &env, m))
    }
}

/// The input of `features.handbook`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HandbookInput {
    /// Project id.
    pub project: String,
    /// The environment the health is read in (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// `features.handbook`: the product handbook (#1081, D-174).
pub struct Handbook;

impl Command for Handbook {
    const NAME: &'static str = "features.handbook";
    const ACCESS: Access = Access::Read;
    type Input = HandbookInput;
    type Output = crate::handbook::Handbook;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: HandbookInput,
    ) -> Result<crate::handbook::Handbook, Error> {
        let env = environment(input.environment.as_deref())?;
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let Some((map, version)) = host.feature_map(&p.id).await else {
            return Err(no_map());
        };
        let health = host.handbook_health(&p.id, &env, version).await;
        let tickets = super::tickets::load(host.meta(), &p.id);
        let history = crate::inforce::History::load(host.meta(), &p.id, &env);
        let users = host.meta().users().unwrap_or_default();
        Ok(crate::handbook::build(&crate::handbook::Sources {
            project: &p.id,
            environment: &env,
            map: &map,
            version,
            health: health.as_ref(),
            tickets: &tickets,
            history: &history,
            users: &users,
        }))
    }
}

/// The environment asked for: production when absent.
fn environment(asked: Option<&str>) -> Result<String, Error> {
    match asked.map(str::trim) {
        None | Some("") => Ok(crate::releases::PRODUCTION.to_owned()),
        Some(e) if e.len() > MAX_TEXT => Err(Error::Invalid(format!(
            "environment is longer than {MAX_TEXT} bytes"
        ))),
        Some(e) => Ok(e.to_owned()),
    }
}

fn no_map() -> Error {
    Error::Invalid("no feature map: declare the features first".to_owned())
}

/// `features.subtraction`: the subtraction review (#1082, D-176). Takes
/// the handbook's input.
pub struct Subtraction;

impl Command for Subtraction {
    const NAME: &'static str = "features.subtraction";
    const ACCESS: Access = Access::Read;
    type Input = HandbookInput;
    type Output = crate::subtraction::Subtraction;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: HandbookInput,
    ) -> Result<crate::subtraction::Subtraction, Error> {
        let env = environment(input.environment.as_deref())?;
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let Some((map, version)) = host.feature_map(&p.id).await else {
            return Err(no_map());
        };
        crate::subtraction::read(host, &p.id, &env, &map, version)
            .await
            .map_err(|e| match e {
                crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
                crate::EngineError::Query(_) => Error::Unavailable(e.to_string()),
            })
    }
}
