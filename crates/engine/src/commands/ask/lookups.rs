//! Three more lookups of Ask (#1435, D-431): one measure a day, the clicks
//! and the frictions of a page, and the counts of the feedback. They return
//! numbers and the names of the app: no person, no session, and no text that
//! a user wrote.

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::commands::{Access, Caller, Command, Error, Host, feedback, frictions, pages};
use crate::feedback_themes as themes;
use crate::releases::PRODUCTION;
use crate::session_digest::Kind;
use crate::trend::{DAYS, DailyTrend, Measure};
use crate::{EngineError, Filters};

/// The days read for the frictions of a page: the most the recordings give.
pub const FRICTION_DAYS: i64 = 14;
/// Clicked elements and kinds of friction a page lists, at most.
const LISTED: usize = 20;
/// The name of an element is given when this many people clicked it, as the
/// `sql` tool gives a value (D-021).
const MIN_PEOPLE: i64 = openlens_query::MIN_USERS;

fn failed(e: EngineError) -> Error {
    match e {
        EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
        _ => Error::Unavailable(e.to_string()),
    }
}

/// The input of `ask.trend`: a measure, or a feature.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrendInput {
    /// Project id.
    pub project: String,
    /// `people`, `sessions`, `errors` or `finished`.
    #[serde(default)]
    pub measure: Option<String>,
    /// The key of a feature, whose users are counted instead.
    #[serde(default)]
    pub feature: Option<String>,
}

/// What `ask.trend` returns.
#[derive(Debug, Clone, Serialize)]
pub struct Trend {
    /// The feature counted, by its current key and its name.
    pub feature: Option<(String, String)>,
    /// The measure, when it is not a feature.
    pub measure: Option<String>,
    /// The days.
    #[serde(flatten)]
    pub trend: DailyTrend,
}

/// `ask.trend`: one measure or one feature a day, over 28 days and the 28
/// before them, with the releases.
pub struct GetTrend;

impl Command for GetTrend {
    const NAME: &'static str = "ask.trend";
    const ACCESS: Access = Access::Read;
    type Input = TrendInput;
    type Output = Trend;

    async fn run<H: Host>(host: &H, _: &Caller, input: TrendInput) -> Result<Trend, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&p.id).await;
        let given = |s: &Option<String>| {
            let s = s.as_deref().map(str::trim).filter(|s| !s.is_empty());
            s.map(str::to_owned)
        };
        let (measure, feature, name) = if let Some(key) = given(&input.feature) {
            let found = map.as_ref().and_then(|(m, _)| {
                let key = m.current_key(&key)?;
                m.features.iter().find(|f| f.key == key)
            });
            let f = found.ok_or_else(|| Error::Invalid(format!("no feature `{key}`")))?;
            let feature = (f.key.clone(), f.name.clone());
            (Measure::Feature(f.key.clone()), Some(feature), None)
        } else {
            let name = given(&input.measure).unwrap_or_default();
            let measure = match name.as_str() {
                "people" => Measure::People,
                "sessions" => Measure::Sessions,
                "errors" => Measure::Errors,
                "finished" => Measure::Finished,
                _ => {
                    return Err(Error::Invalid(
                        "give a feature, or a measure: people, sessions, errors or finished".into(),
                    ));
                }
            };
            (measure, None, Some(name))
        };
        let map = map.as_ref().map(|(m, v)| (m, *v));
        let f = Filters::default();
        let trend = crate::trend::read(host.query(), &p.id, map, &measure, &f, Utc::now())
            .await
            .map_err(failed)?;
        Ok(Trend {
            feature,
            measure: name,
            trend,
        })
    }
}

/// The input of `ask.page`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PageInput {
    /// Project id.
    pub project: String,
    /// The path of the page.
    pub path: String,
}

/// A clicked element of a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Clicked {
    /// Its feature, its label or its text.
    pub name: String,
    /// Clicks over the days.
    pub clicks: i64,
    /// Of them, fast clicks one after the other.
    pub rage: i64,
}

/// One kind of friction on a page, on one element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Friction {
    /// What happened.
    pub kind: Kind,
    /// On what; none when it is not said, or when fewer than 5 people had it.
    pub element: Option<String>,
    /// The recorded sessions with it.
    pub sessions: usize,
    /// The recorded sessions that saw the page.
    pub of: usize,
}

/// What `ask.page` returns.
#[derive(Debug, Clone, Serialize)]
pub struct Page {
    /// The path asked for.
    pub path: String,
    /// The most clicked elements of the last 28 whole days, most first.
    pub clicked: Vec<Clicked>,
    /// Elements left out: fewer than 5 people clicked each.
    pub few: usize,
    /// The frictions of the recorded sessions of the last
    /// [`FRICTION_DAYS`] days, as `frictions.list` orders them. None when
    /// they could not be read.
    pub frictions: Option<Vec<Friction>>,
}

/// `ask.page`: what is clicked on one page, and where people struggle there.
///
/// The text of a button can be somebody's name: an element is named when at
/// least 5 people clicked it, or when it is a feature of the map.
pub struct GetPage;

impl Command for GetPage {
    const NAME: &'static str = "ask.page";
    const ACCESS: Access = Access::Read;
    type Input = PageInput;
    type Output = Page;

    async fn run<H: Host>(host: &H, caller: &Caller, input: PageInput) -> Result<Page, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let path = input.path.trim();
        if path.is_empty() || path.len() > pages::MAX_PATH {
            return Err(Error::Invalid("give the path of a page".into()));
        }
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let src = crate::source(map.as_ref());
        let daily = host.query().daily(&p.id).await;
        let daily = daily.map_err(|e| Error::Unavailable(e.to_string()))?;
        let known = |name: &str| map.as_ref().is_some_and(|m| m.current_key(name).is_some());
        let (f, span) = (Filters::default(), crate::trend::span(Utc::now()));
        let all = crate::pages::clicked(host.query(), &p.id, &src, &f, path, span)
            .await
            .map_err(failed)?;
        let found = all.len();
        let mut clicked: Vec<Clicked> = all
            .into_iter()
            .filter(|x| x.people >= MIN_PEOPLE || (x.is_feature && known(&x.spot.label)))
            .map(|x| Clicked {
                name: x.spot.label,
                clicks: x.spot.clicks,
                rage: x.spot.rage,
            })
            .collect();
        let few = found - clicked.len();
        clicked.truncate(LISTED);

        let list = frictions::ListInput {
            project: p.id.clone(),
            days: Some(FRICTION_DAYS),
            path: Some(path.to_owned()),
            environment: Some(PRODUCTION.to_owned()),
            limit: Some(LISTED),
            ..frictions::ListInput::default()
        };
        let read = Box::pin(frictions::List::run(host, caller, list)).await;
        // The people of a group have another id every day when they are
        // anonymous: five of them can be one person.
        let named =
            |users: usize| !daily.on() && i64::try_from(users).unwrap_or(i64::MAX) >= MIN_PEOPLE;
        let frictions = read.ok().map(|r| {
            r.groups
                .into_iter()
                .map(|g| Friction {
                    kind: g.kind,
                    element: g.element.filter(|name| {
                        named(g.users) || (g.feature.as_ref() == Some(name) && known(name))
                    }),
                    sessions: g.sessions,
                    of: g.page_sessions,
                })
                .collect()
        });
        Ok(Page {
            path: path.to_owned(),
            clicked,
            few,
            frictions,
        })
    }
}

/// The input of `ask.feedback`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FeedbackInput {
    /// Project id.
    pub project: String,
    /// One feature only, by its key.
    #[serde(default)]
    pub feature: Option<String>,
}

/// The feedback about one feature, counted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FeedbackOf {
    /// The feature's key; none for the feedback about none.
    pub feature: Option<String>,
    /// Its name.
    pub name: Option<String>,
    /// Feedbacks.
    pub total: i64,
    /// `(rating, feedbacks)`, 1 to 5.
    pub by_rating: Vec<(i64, i64)>,
    /// Feedbacks without a rating.
    pub unrated: i64,
    /// Texts of the mood check after *Not great*.
    pub not_great: i64,
    /// What agents recorded.
    pub recorded: i64,
    /// `(theme, texts in it)`, the most first.
    pub themes: Vec<(String, usize)>,
}

/// Whether the themes are given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Themes {
    /// They are off for the project.
    #[default]
    Off,
    /// Only admins see them (D-184).
    Admins,
    /// They could not be read.
    Unread,
    /// Somebody was erased lately: they are made again without them.
    Renewed,
    /// They are given.
    Given,
}

/// What `ask.feedback` returns.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Feedback {
    /// The days counted, ending now.
    pub days: i64,
    /// Feedbacks.
    pub total: i64,
    /// `(rating, feedbacks)`, 1 to 5.
    pub by_rating: Vec<(i64, i64)>,
    /// The mean of those with a rating.
    pub mean: Option<f64>,
    /// There was more than the most that is read: the oldest are left out.
    pub capped: bool,
    /// Whether the themes are given.
    pub themes: Themes,
    /// Per feature, the most first.
    pub features: Vec<FeedbackOf>,
}

/// `ask.feedback`: how much feedback each feature got and its ratings, with
/// the name and the size of its themes for an admin. Never a text.
pub struct GetFeedback;

impl Command for GetFeedback {
    const NAME: &'static str = "ask.feedback";
    const ACCESS: Access = Access::Read;
    type Input = FeedbackInput;
    type Output = Feedback;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: FeedbackInput,
    ) -> Result<Feedback, Error> {
        let list = feedback::ListInput {
            project: input.project.clone(),
            feature: input.feature,
            days: Some(DAYS),
            environment: None,
            limit: Some(1),
            theme: None,
            cursor: None,
        };
        // As somebody who may read no text: the report then holds none.
        let r = feedback::List::run(host, &Caller::default(), list).await?;
        let map = host.feature_map(&input.project).await.map(|(m, _)| m);
        // A name can echo what somebody erased wrote, until the next pass.
        let lately = (Utc::now() - chrono::Duration::hours(1)).timestamp();
        let erased = host.meta().forgotten_since(&input.project, lately);
        let (state, kept) = match themes::switched(host.meta(), &input.project) {
            Err(_) => (Themes::Unread, None),
            Ok(false) => (Themes::Off, None),
            Ok(true) if !caller.detail => (Themes::Admins, None),
            Ok(true) if erased.as_ref().is_ok_and(|gone| !gone.is_empty()) => {
                (Themes::Renewed, None)
            }
            Ok(true) if erased.is_err() => (Themes::Unread, None),
            Ok(true) => match themes::read(host.meta(), &input.project) {
                Ok(s) => (Themes::Given, Some(s)),
                Err(_) => (Themes::Unread, None),
            },
        };
        let since = (Utc::now() - chrono::Duration::days(DAYS))
            .date_naive()
            .to_string();
        let themes_of = |key: &str| {
            let of = kept.as_ref().and_then(|s| s.features.get(key));
            let mut all: Vec<(String, usize)> = of
                .into_iter()
                .flat_map(|x| &x.themes)
                .map(|t| {
                    let n = t.texts.iter().filter(|x| x.day >= since).count();
                    (t.name.clone(), n)
                })
                .filter(|(_, n)| *n > 0)
                .collect();
            all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            all
        };
        let name_of = |key: &str| {
            let of = map.as_ref()?.features.iter().find(|f| f.key == key)?;
            Some(of.name.clone())
        };
        let features = r
            .groups
            .into_iter()
            .map(|g| FeedbackOf {
                name: g.feature.as_deref().and_then(name_of),
                themes: g.feature.as_deref().map(themes_of).unwrap_or_default(),
                feature: g.feature,
                total: g.total,
                by_rating: g.by_rating,
                unrated: g.unrated,
                not_great: g.not_great,
                recorded: g.recorded,
            })
            .collect();
        Ok(Feedback {
            days: r.days,
            total: r.total,
            by_rating: r.by_rating,
            mean: r.mean_rating,
            capped: r.capped,
            themes: state,
            features,
        })
    }
}
