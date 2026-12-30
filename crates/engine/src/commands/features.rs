//! Feature health as a command (#1062, D-215): `features.health`, the
//! numbers of a feature: its adoption, the errors on its pages, where
//! people struggle on it, the speed of its pages and its feedback, each
//! with its sample, and its targets met, missed or not checked.
//! The feature page, `GET /api/projects/{id}/features/{key}/health`,
//! `openlens-cli feature-health` and the MCP `feature_health` tool run it.
//! What they say is in [`crate::feature_health`].
//!
//! `features.trend` (#1362) is a feature day by day over a period, with as
//! many days before. Written in [`crate::feature_trend`].
//!
//! `features.handbook` (#1081, D-174) is the product handbook: every
//! feature of the map with its facts, its health as the feature page
//! says it (read by the host in the background), the releases that
//! touched its code and the tickets that name it. Written in
//! [`crate::handbook`].
//!
//! `features.subtraction` (#1082, D-176) is the subtraction review: what
//! each feature costs against what it gives, with the finding on it. Written in [`crate::subtraction`].
//!
//! `features.brief` (#1088, D-188) is the change brief: what a coding
//! agent reads before it touches a feature or a set of files. Written in
//! [`crate::brief`].
//!
//! `features.set_churn_window` (D-420) changes one value of the map.

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::feature_health::{
    self, DAYS, FRICTION_DAYS, FeatureHealth, Measures, NOT_READ, PageHealth, Said, Struggle,
    Unread, read,
};
use crate::frictions::Filter;
use crate::mapdays::MapDays;
use crate::maphealth::route_for;
use crate::session_digest::Kind;

mod churn_window;
pub use churn_window::{ChurnWindow, ChurnWindowInput, SetChurnWindow};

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
        let Some((map, version)) = host.feature_map(&p.id).await else {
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
        // The closed days that have their daily tables, for the reads of a
        // month of people or of sessions.
        let days = MapDays::load(q, &p.id, Some(version))
            .await
            .map_err(|e| Error::Unavailable(e.to_string()))?;
        // Each measure degrades on its own: one that cannot be read is
        // said under *Not checked*, and the others still answer.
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
                Some(ok) => Some(read::completion(q, &p.id, &map, &days, &f, &key, ok).await),
                None => None,
            }
        };
        let ask = crate::feedback::Ask {
            feature: Some(key.as_str()),
            days: DAYS,
            texts: caller.detail,
            latest: 1,
            ..Default::default()
        };
        let (usage, errors, roles, speed, visits, found, said, completion, mood, ai) = futures::join!(
            read::usage(q, &p.id, &map, &days, &f, &key, feature.success.as_deref()),
            read::errors(q, &p.id, &map, &days, &f, &key, &paths),
            read::roles(q, &p.id, &map, &days, &f, &key),
            read::speed(q, &p.id, &src, &f, &pages),
            read::performance(q, &p.id, &src, &f, &pages),
            super::frictions::compute(host, &p, FRICTION_DAYS, &only, false),
            crate::feedback::feedback(q, &p.id, Some(&map), &f, &ask),
            completion,
            // How people feel on its pages (#1120): said, never weighed.
            crate::mood_score::feature(q, &p.id, &src, &f, &key, DAYS),
            // What becomes of its AI answers (#1101): said, never weighed.
            crate::ai_outcomes::outcomes(q, &p.id, Some(&map), &f, Some(key.as_str()), DAYS),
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
        let performance = match visits {
            // Without its pages, no visit is known to have been there.
            Ok((mut by, all)) if !unread.contains(&Unread::Pages) => {
                for page in &mut pages {
                    page.performance = Some(by.remove(&page.path).unwrap_or_default());
                }
                Some(all)
            }
            Ok(_) => None,
            Err(_) => {
                unread.push(Unread::Performance);
                None
            }
        };
        // Frictions and feedback are signals among others: without them
        // the answer says what it could not check.
        let struggle = found.ok().map(|r| {
            for page in &mut pages {
                for g in r
                    .groups
                    .iter()
                    .filter(|g| g.page.as_deref().is_some_and(|x| route_for(x) == page.path))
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
            texts: x.all() - x.total,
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
            performance,
            said,
            roles,
            unread,
            retiring: feature.is_retiring(),
            completion,
            targets: feature.targets,
            mood: mood.ok().flatten(),
            ai: ai.ok().and_then(|r| r.features.into_iter().next()),
        };
        Ok(feature_health::describe(&key, &feature.name, &env, m))
    }
}

/// The input of `features.trend`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrendInput {
    /// Project id.
    pub project: String,
    /// The feature's key (an old key counts as the feature renamed from it).
    pub key: String,
    /// The environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
    /// Only this role.
    #[serde(default)]
    pub role: Option<String>,
    /// Only this release.
    #[serde(default)]
    pub release: Option<String>,
    /// First day of the period (`YYYY-MM-DD`, the caller's days); the last
    /// [`crate::feature_trend::DAYS`] whole days when absent.
    #[serde(default)]
    pub from: Option<String>,
    /// Last day; today when only `from` is given.
    #[serde(default)]
    pub to: Option<String>,
}

/// `features.trend` (#1362): a feature's users, their share, who finishes
/// its sessions with an error and its performance, per day over a period and
/// as many days before, each with its range and against its goal. Written in
/// [`crate::feature_trend`].
pub struct Trend;

impl Command for Trend {
    const NAME: &'static str = "features.trend";
    const ACCESS: Access = Access::Read;
    type Input = TrendInput;
    type Output = crate::feature_trend::Trend;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: TrendInput,
    ) -> Result<crate::feature_trend::Trend, Error> {
        let failed = |e: crate::EngineError| match e {
            crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
            crate::EngineError::Query(_) | crate::EngineError::Unread(_) => {
                Error::Unavailable(e.to_string())
            }
        };
        let some = |v: Option<String>| v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let asked = input.key.trim();
        if asked.is_empty() || asked.len() > MAX_TEXT {
            return Err(Error::Invalid(format!(
                "key must be a feature key of 1 to {MAX_TEXT} bytes"
            )));
        }
        let tz = caller.tz.clone().unwrap_or_else(|| "UTC".to_owned());
        let window = crate::Window::asked(
            None,
            input.from.as_deref(),
            input.to.as_deref(),
            &tz,
            chrono::Utc::now(),
        )
        .map_err(failed)?;
        let f = crate::Filters {
            environment: environment(input.environment.as_deref())?,
            role: some(input.role),
            release: some(input.release),
            tz,
            window: window.unwrap_or_default(),
            ..crate::Filters::default()
        };
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let Some((map, version)) = host.feature_map(&p.id).await else {
            return Err(no_map());
        };
        let goals = super::goals::stored(host.meta(), &p.id).ok();
        crate::feature_trend::read(
            host.query(),
            &p.id,
            (&map, version),
            asked,
            &f,
            goals.as_deref(),
        )
        .await
        .map_err(failed)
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
        let tickets = super::tickets::read(host.meta(), &p.id)?;
        let history = crate::inforce::History::load(host.meta(), &p.id, &env);
        let users = host.meta().users().unwrap_or_default();
        let findings = crate::analysed::on_features(host.meta(), &p.id, chrono::Utc::now());
        // Each part that cannot be read says so, and the rest answers.
        let goals = super::goals::open(host.meta(), &p.id).ok();
        let waiting = super::actions::waiting_on_features(host.meta(), &p.id, &map).ok();
        Ok(crate::handbook::build(&crate::handbook::Sources {
            project: &p.id,
            environment: &env,
            map: &map,
            version,
            health: health.as_ref(),
            goals: goals.as_deref(),
            waiting: waiting.as_ref(),
            tickets: &tickets,
            findings: &findings,
            history: &history,
            users: &users,
            digest_to: &super::digest::addresses(
                host.meta(),
                host.digest_mail(),
                host.digest_to(),
                &p.id,
            ),
        }))
    }
}

/// The environment asked for: production when absent.
pub(super) fn environment(asked: Option<&str>) -> Result<String, Error> {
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

/// The input of `features.subtraction`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubtractionInput {
    /// Project id.
    pub project: String,
    /// The environment to review (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
    /// Days of releases the effort is read over, 1 to
    /// [`crate::subtraction::MAX_EFFORT_DAYS`]
    /// ([`crate::subtraction::EFFORT_DAYS`] when absent).
    #[serde(default)]
    pub days: Option<i64>,
}

/// `features.subtraction`: the subtraction review (#1082, D-176).
pub struct Subtraction;

impl Command for Subtraction {
    const NAME: &'static str = "features.subtraction";
    const ACCESS: Access = Access::Read;
    type Input = SubtractionInput;
    type Output = crate::subtraction::Subtraction;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: SubtractionInput,
    ) -> Result<crate::subtraction::Subtraction, Error> {
        use crate::subtraction::{EFFORT_DAYS, MAX_EFFORT_DAYS};
        let env = environment(input.environment.as_deref())?;
        let days = input.days.unwrap_or(EFFORT_DAYS);
        if !(1..=MAX_EFFORT_DAYS).contains(&days) {
            return Err(Error::Invalid(format!(
                "days must be between 1 and {MAX_EFFORT_DAYS}"
            )));
        }
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let Some((map, version)) = host.feature_map(&p.id).await else {
            return Err(no_map());
        };
        crate::subtraction::read(host, &p.id, &env, &map, version, days)
            .await
            .map_err(|e| match e {
                crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
                crate::EngineError::Query(_) | crate::EngineError::Unread(_) => {
                    Error::Unavailable(e.to_string())
                }
            })
    }
}

/// The input of `features.brief`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BriefInput {
    /// Project id.
    pub project: String,
    /// A feature's key (an old key counts as the feature renamed from it).
    #[serde(default)]
    pub feature: Option<String>,
    /// The files the change touches, from the repository root.
    #[serde(default)]
    pub paths: Vec<String>,
    /// The environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
}

/// `features.brief`: the change brief (#1088, D-188). A feature, a list
/// of files, or both.
pub struct Brief;

impl Command for Brief {
    const NAME: &'static str = "features.brief";
    const ACCESS: Access = Access::Read;
    type Input = BriefInput;
    type Output = crate::brief::Brief;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: BriefInput,
    ) -> Result<crate::brief::Brief, Error> {
        use crate::brief::{self, MAX_FEATURES, MAX_UNMATCHED};
        let asked = input
            .feature
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty());
        if asked.is_some_and(|k| k.len() > MAX_TEXT) {
            return Err(Error::Invalid(format!(
                "feature must be a feature key of 1 to {MAX_TEXT} bytes"
            )));
        }
        let files: Vec<String> = input
            .paths
            .iter()
            .map(|f| f.trim().to_owned())
            .filter(|f| !f.is_empty())
            .collect();
        if asked.is_none() && files.is_empty() {
            return Err(Error::Invalid(
                "give a feature, the files the change touches, or both".to_owned(),
            ));
        }
        if let Some(f) = files
            .iter()
            .find(|f| f.len() > openlens_featuremap::MAX_FILE_PATH_LEN)
        {
            return Err(Error::Invalid(format!(
                "a file path is {} bytes at most: `{}…`",
                openlens_featuremap::MAX_FILE_PATH_LEN,
                f.chars().take(40).collect::<String>()
            )));
        }
        let env = environment(input.environment.as_deref())?;
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let Some((map, _)) = host.feature_map(&p.id).await else {
            return Err(no_map());
        };
        let r = brief::resolve(&map, asked, &files).map_err(Error::Invalid)?;
        let full: Vec<(&openlens_featuremap::Feature, usize)> = r
            .features
            .iter()
            .take(MAX_FEATURES)
            .filter_map(|(k, n)| Some((map.features.iter().find(|f| &f.key == k)?, *n)))
            .collect();
        // Each feature's health and flags, two features at a time, as the
        // handbook reads them.
        let f = crate::Filters {
            environment: env.clone(),
            ..crate::Filters::default()
        };
        let caller = Caller::default();
        let mut read = Vec::new();
        for chunk in full.chunks(crate::handbook::READ_AT_ONCE) {
            let runs = chunk.iter().map(|(feat, _)| {
                let input = HealthInput {
                    project: p.id.clone(),
                    key: feat.key.clone(),
                    environment: Some(env.clone()),
                };
                let (caller, f, map, pid) = (&caller, &f, &map, p.id.as_str());
                async move {
                    futures::join!(
                        Health::run(host, caller, input),
                        brief::flags(host.query(), pid, map, f, &feat.key)
                    )
                }
            });
            read.extend(futures::future::join_all(runs).await);
        }
        let tickets = super::tickets::read(host.meta(), &p.id)?;
        let history = crate::inforce::History::load(host.meta(), &p.id, &env);
        let goals = super::goals::open(host.meta(), &p.id);
        let goals_unread = goals.is_err();
        let goals = goals.unwrap_or_default();
        let users = host.meta().users().unwrap_or_default();
        let findings = crate::analysed::on_features(host.meta(), &p.id, chrono::Utc::now());
        let findings_unread = findings.is_err();
        let findings = findings.unwrap_or_default();
        let shared = brief::Shared {
            project: &p.id,
            map: &map,
            tickets: &tickets,
            findings: &findings,
            history: &history,
            goals: &goals,
            users: &users,
        };
        let mut unread = Vec::new();
        let mut features = Vec::new();
        for ((feat, n), (health, flags)) in full.iter().zip(read) {
            let health = match health {
                Ok(h) => Some(h),
                Err(e) => {
                    unread.push((feat.key.clone(), e.to_string()));
                    None
                }
            };
            let parts = brief::Parts {
                feature: feat,
                files: *n,
                health: health.as_ref(),
                flags: flags.unwrap_or_default(),
            };
            features.push(brief::feature(&shared, parts));
        }
        let mut notes = brief::notes(&r, files.len(), &unread);
        if findings_unread {
            notes.push(format!("{}.", crate::analysed::UNREAD));
        }
        if goals_unread {
            notes.push("The goals could not be read now.".to_owned());
        }
        Ok(brief::Brief {
            project: p.id.clone(),
            environment: env,
            features,
            also: r.features.iter().skip(MAX_FEATURES).cloned().collect(),
            unmatched: r.unmatched.iter().take(MAX_UNMATCHED).cloned().collect(),
            unmatched_more: r.unmatched.len().saturating_sub(MAX_UNMATCHED),
            notes,
        })
    }
}
