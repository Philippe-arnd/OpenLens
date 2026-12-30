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
//! What agents recorded (`$feedback_recorded`, #1130, D-183) is listed
//! with its source. It is second-hand: counted apart (`recorded`), its
//! rating in no count or mean, and read from `raw_events`, since the
//! `events` view leaves it out.

use std::collections::BTreeMap;

use openlens_event::feedback::{ABOUT, NO_PERSON, RATING, SOURCE, TEXT, TEXT_DAYS};
use openlens_event::names::{FEEDBACK, FEEDBACK_RECORDED, MOOD};
use openlens_featuremap::FeatureMap;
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
    /// Its latest texts, newest first, at most [`GROUP_LATEST`] (empty
    /// when the caller may not read them).
    pub latest: Vec<FeedbackItem>,
    /// What the configured model grouped its texts into (#1127), the
    /// most first; only for a caller who may read the texts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<crate::feedback_themes::ThemeView>,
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
/// their rating.
fn rows_sql(src: &str, w: &str) -> String {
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
           OR (event = '{MOOD}' AND {level} = 1 AND strpos(properties, '\"{TEXT}\":') > 0)) \
         UNION ALL SELECT {heard} FROM raw_events WHERE {w} AND event = '{FEEDBACK_RECORDED}' \
         ORDER BY t DESC LIMIT {limit}",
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
fn item(map: Option<&FeatureMap>, r: &Map<String, Value>) -> FeedbackItem {
    let props = text(r, "properties").and_then(|p| serde_json::from_str::<Value>(&p).ok());
    let field = |k: &str| {
        props
            .as_ref()
            .and_then(|v| v.get(k).and_then(Value::as_str).map(str::to_owned))
    };
    let source = match text(r, "event").as_deref() {
        Some(MOOD) => Source::MoodCheck,
        Some(FEEDBACK_RECORDED) => match field(SOURCE).as_deref() {
            Some("email") => Source::Email,
            Some("support") => Source::Support,
            _ => Source::Conversation,
        },
        _ => Source::Feedback,
    };
    let said = field(TEXT).unwrap_or_default();
    let placed = place(
        map,
        text(r, "about").as_deref(),
        text(r, "page").as_deref(),
        &said,
    );
    FeedbackItem {
        uuid: text(r, "uuid").unwrap_or_default(),
        at: text(r, "ts")
            .map(|t| t.chars().take(19).collect())
            .unwrap_or_default(),
        feature: placed.as_ref().map(|(k, _)| k.clone()),
        found: placed.map(|(_, how)| how),
        source,
        rating: match source {
            Source::MoodCheck => None,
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
/// left out.
pub async fn read_items(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    days: i64,
) -> Result<(Vec<FeedbackItem>, bool)> {
    items_where(q, project, map, f, &f.clause(days)?).await
}

/// [`read_items`], of the events that pass `w`, a clause of `f`.
pub(crate) async fn items_where(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    w: &str,
) -> Result<(Vec<FeedbackItem>, bool)> {
    let q = &q.with_params(&f.params()?);
    let src = crate::source(map);
    let r = q.sql(project, &rows_sql(&src, w)).await?;
    // The engine itself returns MAX_ROWS rows at most, and says so.
    let capped = crate::whole::cut(&r);
    let items = r
        .rows
        .iter()
        .take(MAX_ROWS)
        .map(|r| item(map, r))
        .filter(|i| !(i.source == Source::MoodCheck && i.text.trim().is_empty()))
        .collect();
    Ok((items, capped))
}

/// Feedback of the last `days` (1 to [`MAX_DAYS`]), for one feature (its
/// current key) or all, grouped by feature with `map` (#1126); the latest
/// `latest` texts when `texts` (the caller may read them), with each
/// group's `themes` (#1127).
#[allow(clippy::too_many_arguments)]
pub async fn feedback(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    feature: Option<&str>,
    days: i64,
    texts: bool,
    latest: usize,
    themes: Option<&crate::feedback_themes::Store>,
) -> Result<FeedbackReport> {
    let (items, capped) = read_items(q, project, map, f, days).await?;
    let ratings = || (1..=5).map(|r| (r, 0)).collect::<Vec<(i64, i64)>>();
    let mut out = FeedbackReport {
        days,
        environment: f.environment.clone(),
        feature: feature.map(str::to_owned),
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
    for i in items {
        if feature.is_some_and(|k| i.feature.as_deref() != Some(k)) {
            continue;
        }
        if texts && themes.is_some() && !i.text.trim().is_empty() {
            held.entry(i.feature.clone()).or_default().push(i.clone());
        }
        let g = groups
            .entry(i.feature.clone())
            .or_insert_with(|| FeedbackGroup {
                feature: i.feature.clone(),
                by_rating: ratings(),
                ..FeedbackGroup::default()
            });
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
            _ => {
                out.not_great += 1;
                g.not_great += 1;
            }
        }
        if texts && g.latest.len() < GROUP_LATEST {
            g.latest.push(i.clone());
        }
        if texts && out.latest.len() < latest {
            out.latest.push(i);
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
                g.themes = crate::feedback_themes::views(ft, list, &middle);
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
            .then((b.total + b.not_great + b.recorded).cmp(&(a.total + a.not_great + a.recorded)))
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
            let (items, capped) = read_items(&q, "p", None, &Filters::default(), 30)
                .await
                .unwrap();
            assert_eq!((items.len(), capped), (read, cut));
        }
    }
}
