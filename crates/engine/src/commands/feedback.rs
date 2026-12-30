//! `feedback.list` (#718, D-116): what users said, per rating and
//! feature, over a period, with the mood check's texts after *Not great*,
//! the free answers to the surveys (#1398) and what agents recorded, grouped by feature (#1126, D-182). The texts
//! (with who sent them) go only to a caller allowed to read personal text
//! ([`Caller::detail`]: an admin or the automation token); viewers get the
//! counts, and no theme the model made (#1127, D-184). The rules are in
//! [`crate::feedback`].
//!
//! `feedback.record` (#1130, D-183): what someone heard in a
//! conversation, an email or a support thread, recorded by the agent as a
//! `$feedback_recorded` event, kept and erased like a feedback.

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::feedback::{self, After, Ask, FeedbackReport, LATEST, MAX_DAYS, MAX_LATEST};
use crate::latest_release::latest_release;

/// The input of `feedback.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// One feature key of the map; none: every feedback.
    #[serde(default)]
    pub feature: Option<String>,
    /// Days of the period, 1 to 90 (30 when absent).
    #[serde(default)]
    pub days: Option<i64>,
    /// Environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
    /// Texts listed, newest first, 1 to 200 (20 when absent).
    #[serde(default)]
    pub limit: Option<usize>,
    /// One theme of `feature`, by its id (#1400): only its texts. Of no
    /// effect for a caller who may not read the texts.
    #[serde(default)]
    pub theme: Option<String>,
    /// `next` of the answer before, for the texts after it.
    #[serde(default)]
    pub cursor: Option<String>,
}

/// `feedback.list`: the project's feedback.
pub struct List;

impl Command for List {
    const NAME: &'static str = "feedback.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = FeedbackReport;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: ListInput,
    ) -> Result<FeedbackReport, Error> {
        let days = input.days.unwrap_or(30);
        if !(1..=MAX_DAYS).contains(&days) {
            return Err(Error::Invalid(format!(
                "days must be between 1 and {MAX_DAYS}"
            )));
        }
        let limit = input.limit.unwrap_or(LATEST);
        if !(1..=MAX_LATEST).contains(&limit) {
            return Err(Error::Invalid(format!(
                "limit must be between 1 and {MAX_LATEST}"
            )));
        }
        let given = |v: &Option<String>| {
            let v = v.as_deref().map(str::trim).filter(|v| !v.is_empty());
            v.map(str::to_owned)
        };
        let after = match given(&input.cursor) {
            None => None,
            Some(c) => Some(After::parse(&c).ok_or_else(|| {
                Error::Invalid("cursor must be the `next` of an answer".to_owned())
            })?),
        };
        let theme = given(&input.theme);
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        // The map places each text (#1126), and an old key counts as the
        // feature it was renamed to.
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let feature = match input.feature.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(k) => Some(
                map.as_ref()
                    .and_then(|m| m.current_key(k).map(str::to_owned))
                    .unwrap_or_else(|| k.to_owned()),
            ),
        };
        let f = crate::Filters {
            environment: input
                .environment
                .as_deref()
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .unwrap_or(crate::releases::PRODUCTION)
                .to_owned(),
            ..crate::Filters::default()
        };
        // The themes the model made (#1127): only with the texts.
        let themes = caller
            .detail
            .then(|| crate::feedback_themes::read(host.meta(), &p.id));
        let themes_unread = matches!(themes, Some(Err(_)));
        let themes = themes
            .and_then(Result::ok)
            .filter(|s| !s.features.is_empty());
        let theme = match theme.filter(|_| caller.detail) {
            None => None,
            Some(_) if themes_unread => {
                return Err(Error::Unavailable("the themes cannot be read now".into()));
            }
            Some(id) => {
                let Some(feature) = feature.as_deref() else {
                    return Err(Error::Invalid("theme needs its feature".into()));
                };
                let of = themes.as_ref().and_then(|s| s.features.get(feature));
                let found = of.and_then(|t| t.themes.iter().find(|t| t.id == id));
                Some(found.ok_or_else(|| Error::Invalid("this theme is gone".into()))?)
            }
        };
        let q = host.query();
        let release = latest_release(q, &p.id, &f.environment, days, chrono::Utc::now()).await;
        let release_unread = release.is_err();
        let release = release.ok().flatten();
        // The free answers to the surveys (#1398), with the feedback.
        let surveys = super::surveys::stored(host, &p.id);
        let surveys_unread = surveys.is_err();
        let ask = Ask {
            feature: feature.as_deref(),
            days,
            texts: caller.detail,
            latest: limit,
            after: after.as_ref(),
            themes: themes.as_ref(),
            theme,
            surveys: surveys.as_deref().ok(),
            release: release.as_ref(),
        };
        let report = feedback::feedback(q, &p.id, map.as_ref(), &f, &ask)
            .await
            .map_err(|e| match e {
                crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
                _ => Error::Unavailable(e.to_string()),
            })?;
        Ok(FeedbackReport {
            themes_unread,
            release_unread,
            surveys_unread,
            ..report
        })
    }
}

/// The input of `feedback.record` (#1130).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecordInput {
    /// Project id (the REST route takes it from the path).
    #[serde(default)]
    pub project: String,
    /// What was said: no names or contact details.
    pub text: String,
    /// Where it was heard: `conversation`, `email` or `support`.
    pub source: String,
    /// The feature it is about: a key of the map (an old key counts as
    /// the feature it was renamed to).
    #[serde(default)]
    pub feature: Option<String>,
    /// Its rating, 1 to 5, when the person gave one.
    #[serde(default)]
    pub rating: Option<i64>,
    /// The person who said it, when known: then erased with them.
    #[serde(default)]
    pub distinct_id: Option<String>,
}

/// What `feedback.record` stored.
#[derive(Debug, Clone, Serialize)]
pub struct Recorded {
    /// The event's id.
    pub uuid: String,
    /// When it was recorded (UTC, `YYYY-MM-DDTHH:MM:SS`).
    pub at: String,
    /// The feature it is about (its current key), when one was named.
    pub feature: Option<String>,
    /// Where it was heard.
    pub source: String,
}

/// `feedback.record`: store what someone heard, as a feedback that never
/// counts as the person's activity, with a rating no mean takes in.
pub struct Record;

impl Command for Record {
    const NAME: &'static str = "feedback.record";
    const ACCESS: Access = Access::Write;
    type Input = RecordInput;
    type Output = Recorded;

    async fn run<H: Host>(host: &H, _: &Caller, input: RecordInput) -> Result<Recorded, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        // A feature is a key of the map, written as its current key.
        let feature = match input.feature.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(k) => {
                let map = host.feature_map(&p.id).await.map(|(m, _)| m);
                let current = map
                    .as_ref()
                    .and_then(|m| m.current_key(k).map(str::to_owned));
                Some(current.ok_or_else(|| {
                    Error::Invalid(format!("no feature `{k}` in the feature map"))
                })?)
            }
        };
        let who = input
            .distinct_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        // Forgotten people stay forgotten (#230).
        if let Some(id) = who
            && host
                .meta()
                .is_forgotten(&p.id, id)
                .map_err(|e| Error::Storage(e.to_string()))?
        {
            return Err(Error::Invalid(
                "this person was erased: nothing about them is recorded".to_owned(),
            ));
        }
        let heard = openlens_event::feedback::Heard {
            project: &p.id,
            text: &input.text,
            source: input.source.trim(),
            about: feature.as_deref(),
            rating: input.rating,
            distinct_id: who,
        };
        let event = openlens_event::feedback::recorded(&heard, chrono::Utc::now())
            .map_err(|why| Error::Invalid(why.to_owned()))?;
        let out = Recorded {
            uuid: event.uuid.clone(),
            at: event.timestamp.format("%Y-%m-%dT%H:%M:%S").to_string(),
            feature,
            source: input.source.trim().to_owned(),
        };
        host.store_events(vec![event])
            .await
            .map_err(Error::Storage)?;
        Ok(out)
    }
}
