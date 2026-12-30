//! What users say (#718, D-116): `$feedback` events, counted per rating
//! and per feature, and their latest texts for the people allowed to read
//! them (admins and the automation token). The text is personal data:
//! viewers get the counts only, the files drop it after 90 days
//! (`openlens_storage::trim_feedback`), and neither Ask nor the digest
//! reads it.
//!
//! The texts are grouped by feature and by rating (#1126, D-182), with the
//! mood check's texts after *Not great* (#1083). A text's feature is the
//! one it names (`$about`), else the one whose routes hold the page it
//! was sent from, else the one feature whose users' words (`says`, #1080)
//! it uses. Each key is the feature's current one, so a renamed feature
//! keeps its texts. While a project admin has it on, the configured model
//! groups each feature's texts into themes ([`crate::feedback_themes`],
//! #1127, D-184), each with how its people behaved against the feature's
//! other users ([`crate::feedback_behaviour`], #1128, D-185): only the
//! callers who may read the texts see them.
//!
//! The free answers to the micro-surveys (#1398) are read with them, under
//! the same rule, when the caller of this module gives the surveys: counted
//! apart, in no rating, and in no theme.
//!
//! What agents recorded (`$feedback_recorded`, #1130, D-183) is listed
//! with its source. It is second-hand: counted apart (`recorded`), its
//! rating in no count or mean, and read from `raw_events`, since the
//! `events` view leaves it out.

use std::collections::{BTreeMap, BTreeSet};

use openlens_event::feedback::{ABOUT, NO_PERSON, RATING, SOURCE, TEXT, TEXT_DAYS};
use openlens_event::names::{FEEDBACK, FEEDBACK_RECORDED, MOOD};
use openlens_featuremap::FeatureMap;
use openlens_flags::survey::Survey;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::{Filters, Result, int, text};

/// Longest period read, in days: older feedback has no text left.
pub const MAX_DAYS: i64 = TEXT_DAYS;
/// Texts listed by default, newest first (a feature's page shows these).
pub const LATEST: usize = 20;
/// Most texts one call returns.
pub const MAX_LATEST: usize = 200;
/// Texts each group lists, newest first.
pub const GROUP_LATEST: usize = 5;
/// Most feedbacks and texts read over a period, the newest: feedback is
/// rare, and a period with more says so ([`FeedbackReport::capped`]).
pub const MAX_ROWS: usize = crate::whole::ROWS;

/// The event a micro-survey's answer is.
const SURVEY: &str = "$survey";

/// How a text's feature was found (#1126).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Found {
    /// The feedback named it (`$about`).
    Named,
    /// It was sent from one of the feature's pages.
    Page,
    /// It uses the users' words for the feature (`says`), and no other
    /// feature's.
    Words,
    /// The survey it answers is shown after one of the feature's events.
    Survey,
}

/// Where a feedback comes from (#1126).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A `$feedback` event, with a rating from 1 to 5 or none.
    #[default]
    Feedback,
    /// The mood check's text after a *Not great* answer (#1083).
    MoodCheck,
    /// Heard in a conversation and recorded by an agent (#1130).
    Conversation,
    /// Read in an email and recorded by an agent (#1130).
    Email,
    /// Read in a support thread and recorded by an agent (#1130).
    Support,
    /// The free answer to a micro-survey (#1398).
    Survey,
}

impl Source {
    /// Recorded by an agent: second-hand (#1130).
    #[must_use]
    pub fn recorded(self) -> bool {
        matches!(self, Self::Conversation | Self::Email | Self::Support)
    }
}

/// One feedback, as an admin reads it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FeedbackItem {
    /// Its event's id: what a theme refers to (#1127), never shown.
    #[serde(skip)]
    pub uuid: String,
    /// When it was sent (UTC, `YYYY-MM-DDTHH:MM:SS`).
    pub at: String,
    /// The feature it is about (its current key), when one was found.
    pub feature: Option<String>,
    /// How that feature was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<Found>,
    /// Where it comes from.
    pub source: Source,
    /// The key of the survey it answers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub survey: Option<String>,
    /// Its rating, 1 to 5, when it gave one (never for the mood check).
    pub rating: Option<i64>,
    /// What the user wrote; empty for a rating alone.
    pub text: String,
    /// Who sent it; empty for a recorded feedback that names no one.
    pub distinct_id: String,
}

/// The feedback of one feature, or of none (#1126).
#[derive(Debug, Clone, Default, Serialize)]
pub struct FeedbackGroup {
    /// The feature's current key; none: no feature was found.
    pub feature: Option<String>,
    /// Feedbacks (`$feedback`).
    pub total: i64,
    /// `(rating, feedbacks)` for each rating from 1 to 5.
    pub by_rating: Vec<(i64, i64)>,
    /// Feedbacks without a rating.
    pub unrated: i64,
    /// The mood check's texts after *Not great*.
    pub not_great: i64,
    /// What agents recorded (#1130).
    pub recorded: i64,
    /// The free answers to surveys (#1398).
    pub surveys: i64,
    /// Of all of these, those since [`FeedbackReport::release`] came
    /// (#1400); absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since_release: Option<i64>,
    /// Its latest texts, newest first, at most [`GROUP_LATEST`] (empty
    /// when the caller may not read them).
    pub latest: Vec<FeedbackItem>,
    /// What the configured model grouped its texts into (#1127), the
    /// most first; only for a caller who may read the texts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<crate::feedback_themes::ThemeView>,
}

impl FeedbackGroup {
    /// Everything in it, whatever its source.
    #[must_use]
    pub fn all(&self) -> i64 {
        self.total + self.not_great + self.recorded + self.surveys
    }
}

/// Feedback over a period.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FeedbackReport {
    /// Days read.
    pub days: i64,
    /// Environment read.
    pub environment: String,
    /// The feature asked for; none: every feedback.
    pub feature: Option<String>,
    /// The theme asked for, by its id in the feature (#1400): only its texts
    /// are counted and listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// The latest release of the environment, when it came in the period
    /// (#1400).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<crate::latest_release::LatestRelease>,
    /// The releases could not be read: one may have come.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub release_unread: bool,
    /// Feedbacks in the period.
    pub total: i64,
    /// `(rating, feedbacks)` for each rating from 1 to 5.
    pub by_rating: Vec<(i64, i64)>,
    /// Feedbacks without a rating.
    pub unrated: i64,
    /// Mean rating of those with one.
    pub mean_rating: Option<f64>,
    /// `(feature key, feedbacks)`, the most first; feedbacks no feature
    /// was found for are left out.
    pub by_feature: Vec<(String, i64)>,
    /// The mood check's texts after *Not great* in the period (#1126).
    pub not_great: i64,
    /// What agents recorded in the period (#1130): in no other count.
    pub recorded: i64,
    /// The free answers to surveys in the period (#1398): in no other count.
    pub surveys: i64,
    /// The surveys could not be read: their free answers are not counted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub surveys_unread: bool,
    /// Every feedback and mood check text grouped by feature, the most
    /// first, the group without a feature last (#1126).
    pub groups: Vec<FeedbackGroup>,
    /// The period held more than [`MAX_ROWS`]: the oldest were left out.
    pub capped: bool,
    /// The themes could not be read: a group without any may have some.
    /// Only for a caller who may read the texts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub themes_unread: bool,
    /// How many comparisons the themes' `behaviour` holds, and the false
    /// discovery cutoff of their p-values (D-109, D-253): information, it
    /// hides nothing. None without a comparison.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub behaviour_tests: Option<crate::candidates::Family>,
    /// Whether `latest` carries the texts: only for admins and the
    /// automation token.
    pub texts: bool,
    /// The latest feedbacks, newest first (empty when `texts` is false).
    pub latest: Vec<FeedbackItem>,
    /// The `cursor` for the texts after these; absent at the end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

impl FeedbackReport {
    /// Everything in it, whatever its source.
    #[must_use]
    pub fn all(&self) -> i64 {
        self.total + self.not_great + self.recorded + self.surveys
    }
}

/// Where the texts of a page start: after the one sent at this time, with
/// this event id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct After {
    at: String,
    uuid: String,
}

impl After {
    fn of(i: &FeedbackItem) -> Self {
        Self {
            at: i.at.clone(),
            uuid: i.uuid.clone(),
        }
    }

    /// The one that [`FeedbackReport::next`] says.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let (at, uuid) = s.split_once('_')?;
        chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S").ok()?;
        (!uuid.is_empty()).then(|| Self {
            at: at.to_owned(),
            uuid: uuid.to_owned(),
        })
    }

    /// How many of `items` (newest first) come before the page. When its
    /// text is gone, the page starts at the first one as old: seen twice
    /// rather than never.
    fn skips(&self, items: &[FeedbackItem]) -> usize {
        items
            .iter()
            .position(|i| i.uuid == self.uuid)
            .map(|n| n + 1)
            .or_else(|| items.iter().position(|i| i.at <= self.at))
            .unwrap_or(items.len())
    }
}

impl std::fmt::Display for After {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}_{}", self.at, self.uuid)
    }
}

/// What a report is asked for.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ask<'a> {
    /// One feature, by its current key; none: all.
    pub feature: Option<&'a str>,
    /// Days read, 1 to [`MAX_DAYS`].
    pub days: i64,
    /// The caller may read the texts.
    pub texts: bool,
    /// Texts listed, at most [`MAX_LATEST`].
    pub latest: usize,
    /// Those after this one.
    pub after: Option<&'a After>,
    /// The project's themes (#1127), with the texts only.
    pub themes: Option<&'a crate::feedback_themes::Store>,
    /// Only the texts of this theme of the feature, with the texts only.
    pub theme: Option<&'a crate::feedback_themes::Theme>,
    /// The project's surveys, whose free answers are read too (#1398).
    pub surveys: Option<&'a [Survey]>,
    /// The latest release of the period, to count what came since.
    pub release: Option<&'a crate::latest_release::LatestRelease>,
}

/// The feature a feedback names in its properties, as SQL.
pub(crate) fn about_sql() -> String {
    format!("regexp_match(properties, '\"\\{ABOUT}\":\"([A-Za-z0-9_.-]+)\"')[1]")
}

/// Its rating, from 1 to 5, as SQL.
pub(crate) fn rating_sql() -> String {
    format!("TRY_CAST(regexp_match(properties, '\"\\{RATING}\":([1-5])')[1] AS BIGINT)")
}

/// The `$feedback` rows of `f`'s environment over `days`, with their
/// feature key and rating extracted, people of the team left out unless
/// `f` keeps them.
fn base(f: &Filters, days: i64) -> Result<String> {
    let w = f.clause(days)?;
    Ok(format!(
        "SELECT {} AS about, {} AS rating, timestamp, distinct_id, properties \
         FROM events WHERE {w} AND event = '{FEEDBACK}'",
        about_sql(),
        rating_sql()
    ))
}

/// The feedbacks, the mood check's texts after *Not great* (both in
/// `src`, an event source) and what agents recorded (in `raw_events`) of
/// the events that pass `w`, newest first, one more than
/// [`MAX_ROWS`] at most: with the feature they name, their page's and
/// their rating. `also`: the condition of what else is read in `src`.
fn rows_sql(src: &str, w: &str, also: &str) -> String {
    let cols = |page: &str| {
        format!(
            "timestamp AS t, CAST(timestamp AS VARCHAR) AS ts, uuid, event, distinct_id, properties, {page} AS page, \
             {} AS about, {} AS rating",
            about_sql(),
            rating_sql()
        )
    };
    format!(
        "SELECT {said} FROM {src} WHERE {w} AND (event = '{FEEDBACK}' \
           OR (event = '{MOOD}' AND {level} = 1 AND strpos(properties, '\"{TEXT}\":') > 0){also}) \
         UNION ALL SELECT {heard} FROM raw_events WHERE {w} AND event = '{FEEDBACK_RECORDED}' \
         ORDER BY t DESC, uuid DESC LIMIT {limit}",
        said = cols("feature"),
        heard = cols("CAST(NULL AS VARCHAR)"),
        level = crate::mood_score::level(),
        limit = MAX_ROWS + 1,
    )
}

/// The feature of a text and how it was found (#1126): the one it names
/// (`about`), else its page's (`page`, from the map's routes), else the
/// one feature whose users' words `text` uses; each key the feature's
/// current one. None when no feature is found, or when the words of
/// several features are used.
#[must_use]
pub fn place(
    map: Option<&FeatureMap>,
    about: Option<&str>,
    page: Option<&str>,
    text: &str,
) -> Option<(String, Found)> {
    let current = |k: &str| map.and_then(|m| m.current_key(k)).unwrap_or(k).to_owned();
    if let Some(k) = about.filter(|k| !k.is_empty()) {
        return Some((current(k), Found::Named));
    }
    if let Some(k) = page.filter(|k| !k.is_empty()) {
        return Some((current(k), Found::Page));
    }
    let lower = text.to_lowercase();
    let mut hits = map?.features.iter().filter(|f| {
        f.says
            .iter()
            .any(|w| uses(&lower, w.trim().to_lowercase().as_str()))
    });
    match (hits.next(), hits.next()) {
        (Some(f), None) => Some((f.key.clone(), Found::Words)),
        _ => None,
    }
}

/// `text` uses `word` (both lowercase) as a whole word or phrase.
fn uses(text: &str, word: &str) -> bool {
    !word.is_empty()
        && text.match_indices(word).any(|(i, _)| {
            let before = text.get(..i).and_then(|s| s.chars().next_back());
            let after = text.get(i + word.len()..).and_then(|s| s.chars().next());
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
}

/// One row of [`rows_sql`] as a feedback, its feature placed with `map`.
fn item(map: Option<&FeatureMap>, surveys: &[Survey], r: &Map<String, Value>) -> FeedbackItem {
    let props = text(r, "properties").and_then(|p| serde_json::from_str::<Value>(&p).ok());
    let field = |k: &str| {
        props
            .as_ref()
            .and_then(|v| v.get(k).and_then(Value::as_str).map(str::to_owned))
    };
    let source = match text(r, "event").as_deref() {
        Some(MOOD) => Source::MoodCheck,
        Some(SURVEY) => Source::Survey,
        Some(FEEDBACK_RECORDED) => match field(SOURCE).as_deref() {
            Some("email") => Source::Email,
            Some("support") => Source::Support,
            _ => Source::Conversation,
        },
        _ => Source::Feedback,
    };
    let survey = (source == Source::Survey)
        .then(|| field("$survey"))
        .flatten();
    let said = match source {
        // A number typed in a text may be stored as one.
        Source::Survey => props.as_ref().and_then(|v| v.get("$answer")).map(|v| {
            let s = v.as_str().map(str::to_owned);
            s.unwrap_or_else(|| v.to_string())
        }),
        _ => field(TEXT),
    }
    .unwrap_or_default();
    let shown_after = survey
        .as_ref()
        .and_then(|k| surveys.iter().find(|s| s.key == *k))
        .and_then(|s| crate::surveys::feature_of(map, &s.trigger));
    let placed = match shown_after {
        Some(k) => Some((k, Found::Survey)),
        None => place(
            map,
            text(r, "about").as_deref(),
            text(r, "page").as_deref(),
            &said,
        ),
    };
    FeedbackItem {
        uuid: text(r, "uuid").unwrap_or_default(),
        at: text(r, "ts")
            .map(|t| t.chars().take(19).collect())
            .unwrap_or_default(),
        feature: placed.as_ref().map(|(k, _)| k.clone()),
        found: placed.map(|(_, how)| how),
        source,
        survey,
        rating: match source {
            Source::MoodCheck | Source::Survey => None,
            _ => r.get("rating").and_then(Value::as_i64),
        },
        text: said,
        distinct_id: text(r, "distinct_id")
            .filter(|id| id != NO_PERSON)
            .unwrap_or_default(),
    }
}

/// Add one feedback of `rating` to `by_rating`, or to `unrated`.
fn count(by_rating: &mut [(i64, i64)], unrated: &mut i64, rating: Option<i64>) {
    match rating.and_then(|v| by_rating.iter_mut().find(|x| x.0 == v)) {
        Some(slot) => slot.1 += 1,
        None => *unrated += 1,
    }
}

/// Every feedback, text after *Not great* and recorded text of the last
/// `days`, newest first, each placed with `map`, at most [`MAX_ROWS`]; and
/// whether the period held more. A mood check answer without a text is
/// left out. The free answers to the surveys are read when `surveys` gives
/// them (#1398).
pub async fn read_items(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    days: i64,
    surveys: Option<&[Survey]>,
) -> Result<(Vec<FeedbackItem>, bool)> {
    items_where(q, project, map, f, (&f.clause(days)?, surveys)).await
}

/// [`read_items`], of the events that pass `w`, a clause of `f`.
pub(crate) async fn items_where(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    (w, surveys): (&str, Option<&[Survey]>),
) -> Result<(Vec<FeedbackItem>, bool)> {
    let mut params = f.params()?;
    let src = crate::source(map);
    let also = match surveys {
        None => String::new(),
        Some(all) => {
            let free = crate::surveys::free_sql(all, &mut params)?;
            format!(" OR (event = '{SURVEY}' AND {free})")
        }
    };
    let surveys = surveys.unwrap_or_default();
    let q = &q.with_params(&params);
    let r = q.sql(project, &rows_sql(&src, w, &also)).await?;
    // The engine itself returns MAX_ROWS rows at most, and says so.
    let capped = crate::whole::cut(&r);
    let items = r
        .rows
        .iter()
        .take(MAX_ROWS)
        .map(|r| item(map, surveys, r))
        .filter(|i| !(i.source == Source::MoodCheck && i.text.trim().is_empty()))
        .collect();
    Ok((items, capped))
}

/// The feedback that `ask` asks for, grouped by feature with `map` (#1126);
/// the texts, and each group's themes (#1127), only when the caller may read
/// them.
pub async fn feedback(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    ask: &Ask<'_>,
) -> Result<FeedbackReport> {
    let &Ask {
        feature,
        days,
        texts,
        latest,
        themes,
        ..
    } = ask;
    // Viewers see no theme, so they cannot ask for one either.
    let theme = ask.theme.filter(|_| texts);
    let in_theme: Option<BTreeSet<&str>> =
        theme.map(|t| t.texts.iter().map(|r| r.uuid.as_str()).collect());
    let since = ask.release.map(|r| r.from.as_str());
    let (items, capped) = read_items(q, project, map, f, days, ask.surveys).await?;
    let ratings = || (1..=5).map(|r| (r, 0)).collect::<Vec<(i64, i64)>>();
    let mut out = FeedbackReport {
        days,
        environment: f.environment.clone(),
        feature: feature.map(str::to_owned),
        theme: theme.map(|t| t.id.clone()),
        release: ask.release.cloned(),
        by_rating: ratings(),
        capped,
        texts,
        ..FeedbackReport::default()
    };
    let latest = latest.clamp(1, MAX_LATEST);
    let mut groups: BTreeMap<Option<String>, FeedbackGroup> = BTreeMap::new();
    let mut features: BTreeMap<String, i64> = BTreeMap::new();
    // The texts each group holds, for its themes.
    let mut held: BTreeMap<Option<String>, Vec<FeedbackItem>> = BTreeMap::new();
    let items: Vec<FeedbackItem> = items
        .into_iter()
        .filter(|i| feature.is_none_or(|k| i.feature.as_deref() == Some(k)))
        .filter(|i| {
            in_theme
                .as_ref()
                .is_none_or(|t| t.contains(i.uuid.as_str()))
        })
        .collect();
    if texts {
        let skipped = ask.after.map_or(0, |a| a.skips(&items));
        let page = items.get(skipped..).unwrap_or_default();
        out.latest = page.iter().take(latest).cloned().collect();
        out.next = (page.len() > latest)
            .then(|| out.latest.last().map(|i| After::of(i).to_string()))
            .flatten();
    }
    for i in items {
        let in_themes = themes.is_some() && i.source != Source::Survey;
        if texts && in_themes && !i.text.trim().is_empty() {
            held.entry(i.feature.clone()).or_default().push(i.clone());
        }
        let g = groups
            .entry(i.feature.clone())
            .or_insert_with(|| FeedbackGroup {
                feature: i.feature.clone(),
                by_rating: ratings(),
                since_release: since.map(|_| 0),
                ..FeedbackGroup::default()
            });
        if let (Some(n), true) = (
            g.since_release.as_mut(),
            since.is_some_and(|from| i.at.as_str() >= from),
        ) {
            *n += 1;
        }
        match i.source {
            s if s.recorded() => {
                out.recorded += 1;
                g.recorded += 1;
            }
            Source::Feedback => {
                out.total += 1;
                count(&mut out.by_rating, &mut out.unrated, i.rating);
                g.total += 1;
                count(&mut g.by_rating, &mut g.unrated, i.rating);
                if let Some(k) = &i.feature {
                    *features.entry(k.clone()).or_default() += 1;
                }
            }
            Source::Survey => {
                out.surveys += 1;
                g.surveys += 1;
            }
            _ => {
                out.not_great += 1;
                g.not_great += 1;
            }
        }
        if texts && g.latest.len() < GROUP_LATEST {
            g.latest.push(i);
        }
    }
    let rated: i64 = out.by_rating.iter().map(|x| x.1).sum();
    if rated > 0 {
        let sum: i64 = out.by_rating.iter().map(|(r, n)| r * n).sum();
        out.mean_rating = Some(sum as f64 / rated as f64);
    }
    out.by_feature = features.into_iter().collect();
    out.by_feature
        .sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out.groups = groups.into_values().collect();
    if let (true, Some(store)) = (texts, themes) {
        let middle = (chrono::Utc::now() - chrono::Duration::seconds(days * 86_400 / 2))
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string();
        for g in &mut out.groups {
            let (Some(k), Some(list)) = (&g.feature, held.get(&g.feature)) else {
                continue;
            };
            if let Some(ft) = store.features.get(k) {
                g.themes = crate::feedback_themes::views(ft, list, &middle, since);
            }
        }
        // How each theme's people behaved (#1128).
        crate::feedback_behaviour::fill(q, project, map, f, days, &mut out.groups, &held, store)
            .await;
        out.behaviour_tests = crate::feedback_behaviour::family(&out.groups);
    }
    out.groups.sort_by(|a, b| {
        a.feature
            .is_none()
            .cmp(&b.feature.is_none())
            .then(b.all().cmp(&a.all()))
            .then(a.feature.cmp(&b.feature))
    });
    Ok(out)
}

/// Feedbacks of the last 7 days per feature key, the most first: the
/// "N feedback this week" of the board's findings.
pub async fn feedback_week(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
) -> Result<Vec<(String, i64)>> {
    let q = &q.with_params(&f.params()?);
    let sql = format!(
        "SELECT about, count(*) AS n FROM ({}) b WHERE about IS NOT NULL GROUP BY about ORDER BY n DESC LIMIT 500",
        base(f, 7)?
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "about")?, int(r, "n"))))
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn map() -> FeatureMap {
        openlens_featuremap::parse(
            "features:\n  - key: editor\n    name: Editor\n    renamed_from: [writer]\n    says: [\"journal\", \"my day\"]\n    entry: { routes: ['/editor'] }\n  - key: export\n    name: Export\n    says: [\"pdf\"]\n",
        )
        .map
        .unwrap_or_default()
    }

    #[test]
    fn a_text_is_placed_by_the_feature_it_names_then_its_page_then_the_users_words() {
        let m = map();
        let place = |about, page, text| place(Some(&m), about, page, text);
        assert_eq!(
            place(Some("export"), Some("editor"), "my journal"),
            Some(("export".into(), Found::Named))
        );
        // A renamed key counts as the feature it became.
        assert_eq!(
            place(Some("writer"), None, ""),
            Some(("editor".into(), Found::Named))
        );
        assert_eq!(
            place(None, Some("editor"), "the pdf"),
            Some(("editor".into(), Found::Page))
        );
        assert_eq!(
            place(None, None, "My Journal is slow"),
            Some(("editor".into(), Found::Words))
        );
        assert_eq!(
            place(None, None, "Writing about my day, again"),
            Some(("editor".into(), Found::Words))
        );
        // A word inside another word is not the word.
        assert_eq!(place(None, None, "journals and pdfs"), None);
        // Two features' words: no guess.
        assert_eq!(place(None, None, "the journal as a pdf"), None);
        assert_eq!(place(None, None, "nothing to say"), None);
        // Without a map, only what the text names.
        assert_eq!(super::place(None, None, None, "journal"), None);
        assert_eq!(
            super::place(None, Some("legacy"), None, ""),
            Some(("legacy".into(), Found::Named))
        );
    }

    #[test]
    fn a_rating_counts_once_in_its_slot_or_as_unrated() {
        let mut by = vec![(1, 0), (2, 0), (3, 0), (4, 0), (5, 0)];
        let mut unrated = 0;
        count(&mut by, &mut unrated, Some(4));
        count(&mut by, &mut unrated, Some(9));
        count(&mut by, &mut unrated, None);
        assert_eq!(by[3], (4, 1));
        assert_eq!(unrated, 2);
    }

    /// The rows the engine left out are said: the page shows part of the
    /// feedbacks, and the themes wait.
    #[tokio::test]
    async fn a_period_with_more_than_the_engine_returns_says_so() {
        use crate::whole::tests::{engine, event};
        let all: Vec<_> = (0..4)
            .map(|i| {
                let mut e = event(&format!("u{i}"), &format!("s{i}"), FEEDBACK);
                e.properties = r#"{"$rating":4,"$text":"fine"}"#.into();
                e
            })
            .collect();
        for (max_rows, read, cut) in [(100, 4, false), (3, 3, true)] {
            let (_dir, q) = engine(&all, max_rows);
            let (items, capped) = read_items(&q, "p", None, &Filters::default(), 30, None)
                .await
                .unwrap();
            assert_eq!((items.len(), capped), (read, cut));
        }
    }

    fn said(uuid: &str, at: &str) -> FeedbackItem {
        FeedbackItem {
            uuid: uuid.into(),
            at: at.into(),
            text: "said".into(),
            ..FeedbackItem::default()
        }
    }

    #[test]
    fn a_page_of_texts_goes_on_after_the_last_one_even_when_it_is_gone() {
        let all = [
            said("c", "2026-12-20T10:00:00"),
            said("b", "2026-12-20T10:00:00"),
            said("a", "2026-12-19T10:00:00"),
        ];
        let after = After::parse(&After::of(&all[1]).to_string()).unwrap();
        assert_eq!(after.skips(&all), 2);
        // Erased since: none of the others is lost.
        assert_eq!(after.skips(&[all[0].clone(), all[2].clone()]), 0);
        assert_eq!(after.skips(&all[2..]), 0);
        for bad in ["", "x", "2026-12-20_c", "2026-12-20T10:00:00_"] {
            assert_eq!(After::parse(bad), None, "{bad}");
        }
    }

    /// The free answers of the surveys join the texts, and no rating moves.
    #[tokio::test]
    async fn the_free_answers_of_surveys_are_read_beside_the_feedback() {
        use crate::whole::tests::{engine, event};
        let e = |user: &str, name: &str, props: serde_json::Value| {
            let mut e = event(user, user, name);
            e.properties = props.to_string();
            e
        };
        let answer = |user: &str, key: &str, a: serde_json::Value| {
            e(
                user,
                SURVEY,
                serde_json::json!({"$survey": key, "$answer": a}),
            )
        };
        let all = [
            e(
                "a",
                FEEDBACK,
                serde_json::json!({"$rating": 2, "$text": "meh"}),
            ),
            answer("b", "why", "too slow".into()),
            answer("c", "useful", 5.into()),
            answer("d", "gone", "words".into()),
            answer("e", "gone", "yes".into()),
        ];
        let survey = |key: &str, kind: &str| Survey {
            key: key.into(),
            question: "?".into(),
            kind: kind.into(),
            choices: Vec::new(),
            trigger: "exported".into(),
            enabled: true,
            sample: 100,
            roles: Vec::new(),
            target: None,
        };
        let surveys = [survey("why", "text"), survey("useful", "rating")];
        let map = openlens_featuremap::parse(
            "features:\n  - key: export\n    name: Export\n    success: exported\n",
        )
        .map;
        let (_dir, q) = engine(&all, 1_000);
        let f = Filters::default();
        let ask = Ask {
            days: 30,
            texts: true,
            latest: 20,
            ..Ask::default()
        };
        let read = async |ask: Ask<'_>| feedback(&q, "p", map.as_ref(), &f, &ask).await.unwrap();
        let without = read(ask).await;
        let with = Ask {
            surveys: Some(&surveys),
            ..ask
        };
        let got = read(with).await;
        assert_eq!((without.surveys, got.surveys), (0, 2));
        assert_eq!(got.total, without.total);
        assert_eq!(got.by_rating, without.by_rating);
        assert_eq!(got.mean_rating, Some(2.0));
        let why = got.latest.iter().find(|i| i.text == "too slow").unwrap();
        assert_eq!((why.source, why.rating), (Source::Survey, None));
        assert_eq!(why.survey.as_deref(), Some("why"));
        assert_eq!(
            (why.feature.as_deref(), why.found),
            (Some("export"), Some(Found::Survey))
        );
        let viewer = read(Ask {
            texts: false,
            ..with
        })
        .await;
        assert_eq!(viewer.surveys, 2);
        // A project that has no survey any more, or never had one.
        let none = read(Ask {
            surveys: Some(&[]),
            ..ask
        })
        .await;
        assert_eq!((none.surveys, none.total), (2, without.total));
        let json = serde_json::to_string(&viewer).unwrap();
        assert!(
            !json.contains("too slow") && !json.contains("words"),
            "{json}"
        );
    }

    /// Texts since the release, by feature and by theme; the pages of one
    /// theme; and a caller who may not read them.
    #[tokio::test]
    async fn the_texts_since_a_release_are_counted_and_a_theme_has_its_pages() {
        use crate::feedback_themes::{FeatureThemes, Ref, Store, Theme};
        use crate::whole::tests::{engine, event};
        let now = chrono::Utc::now();
        let all: Vec<_> = (0..6)
            .map(|i| {
                let mut e = event(&format!("u{i}"), &format!("s{i}"), FEEDBACK);
                e.uuid = format!("text-{i}");
                e.timestamp = now - chrono::Duration::days(i + 1);
                let about = if i < 5 { "editor" } else { "export" };
                e.properties = format!(r#"{{"$about":"{about}","$text":"words of {i}"}}"#);
                e
            })
            .collect();
        let (_dir, q) = engine(&all, 1_000);
        let theme = Theme {
            id: "t1".into(),
            name: "Slow to open".into(),
            texts: [0, 1, 4]
                .iter()
                .map(|i| Ref {
                    uuid: format!("text-{i}"),
                    day: String::new(),
                })
                .collect(),
        };
        let mut store = Store::default();
        let kept = FeatureThemes {
            themes: vec![theme.clone()],
            ..FeatureThemes::default()
        };
        store.features.insert("editor".into(), kept);
        let at = now - chrono::Duration::hours(60);
        let release = crate::latest_release::LatestRelease {
            release: "v2".into(),
            from: at.format("%Y-%m-%dT%H:%M:%S").to_string(),
            at,
        };
        let f = Filters::default();
        let ask = Ask {
            days: 30,
            texts: true,
            latest: 2,
            themes: Some(&store),
            release: Some(&release),
            ..Ask::default()
        };
        let read = async |ask: Ask<'_>| feedback(&q, "p", None, &f, &ask).await.unwrap();
        let since = |r: &FeedbackReport| -> Vec<(i64, Option<i64>)> {
            r.groups
                .iter()
                .map(|g| (g.total, g.since_release))
                .collect()
        };
        let whole = read(ask).await;
        assert_eq!(since(&whole), [(5, Some(2)), (1, Some(0))]);
        assert_eq!(whole.groups[0].themes[0].since_release, Some(2));
        // No release in the period: nothing is said, not zero.
        let none = read(Ask {
            release: None,
            ..ask
        })
        .await;
        assert_eq!(since(&none), [(5, None), (1, None)]);
        assert_eq!(none.groups[0].themes[0].since_release, None);

        let of_theme = Ask {
            feature: Some("editor"),
            theme: Some(&theme),
            ..ask
        };
        let first = read(of_theme).await;
        assert_eq!((first.total, first.latest.len()), (3, 2));
        let after = After::parse(first.next.as_deref().unwrap()).unwrap();
        let second = read(Ask {
            after: Some(&after),
            ..of_theme
        })
        .await;
        assert_eq!(second.total, 3, "the counts do not follow the page");
        assert_eq!(second.latest[0].uuid, "text-4");
        assert!(second.latest.len() == 1 && second.next.is_none());

        let viewer = read(Ask {
            texts: false,
            after: Some(&after),
            ..of_theme
        })
        .await;
        assert_eq!(since(&viewer), [(5, Some(2))], "the feature's counts");
        assert!(viewer.latest.is_empty() && viewer.next.is_none() && viewer.theme.is_none());
        let json = serde_json::to_string(&viewer).unwrap();
        assert!(!json.contains("words of") && !json.contains("Slow to open"));
    }
}
