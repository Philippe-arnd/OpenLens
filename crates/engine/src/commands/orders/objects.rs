//! What a standing order may act on: a feature flag, a survey, the mood
//! check. Nothing else is reachable from an order.

use openlens_flags::Flag;
use openlens_flags::survey::Survey;
use openlens_meta::Meta;
use serde::de::DeserializeOwned;

use super::super::{flags, mood};
use super::{Error, Reaction, short_hash, store};

/// How an object stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Found {
    /// On: there is something to switch off.
    On,
    /// Off already.
    Off,
    /// Gone, or not readable.
    Missing,
}

impl Found {
    fn of(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

fn pick<T: DeserializeOwned>(rows: &[String], is: impl Fn(&T) -> bool) -> Option<T> {
    rows.iter()
        .filter_map(|j| serde_json::from_str::<T>(j).ok())
        .find(|x| is(x))
}

fn flag(meta: &Meta, project: &str, key: &str) -> Result<Option<Flag>, Error> {
    Ok(pick(&meta.flags(project).map_err(store)?, |f: &Flag| {
        f.key == key
    }))
}

fn survey(meta: &Meta, project: &str, key: &str) -> Result<Option<Survey>, Error> {
    Ok(pick(
        &meta.surveys(project).map_err(store)?,
        |s: &Survey| s.key == key,
    ))
}

/// How the object of an order stands now.
pub(super) fn find(
    meta: &Meta,
    project: &str,
    reaction: Reaction,
    target: &str,
) -> Result<Found, Error> {
    Ok(match reaction {
        Reaction::FlagOff => {
            flag(meta, project, target)?.map_or(Found::Missing, |f| Found::of(f.enabled))
        }
        Reaction::SurveyPause => {
            survey(meta, project, target)?.map_or(Found::Missing, |s| Found::of(s.enabled))
        }
        Reaction::MoodPause => Found::of(mood::read(meta, project)?),
    })
}

/// A fingerprint of the whole object, to know whether someone changed it
/// after a run; none when it is gone.
pub(super) fn fingerprint(
    meta: &Meta,
    project: &str,
    reaction: Reaction,
    target: &str,
) -> Result<Option<String>, Error> {
    let json = match reaction {
        Reaction::FlagOff => flag(meta, project, target)?.map(|f| serde_json::to_string(&f)),
        Reaction::SurveyPause => survey(meta, project, target)?.map(|s| serde_json::to_string(&s)),
        Reaction::MoodPause => Some(Ok(format!("mood {}", mood::read(meta, project)?))),
    };
    json.transpose()
        .map(|j| j.map(|j| short_hash(&j)))
        .map_err(|e| Error::Storage(e.to_string()))
}

/// Switch the object on or off, every other field kept.
pub(super) fn switch(
    meta: &Meta,
    project: &str,
    reaction: Reaction,
    target: &str,
    on: bool,
) -> Result<(), Error> {
    let gone = || Error::Invalid(format!("`{target}` is gone"));
    match reaction {
        Reaction::FlagOff => {
            // As it is stored now: a change made meanwhile is kept.
            let switched = flags::change(meta, project, target, None, |now| {
                let f = now.ok_or_else(gone)?;
                Ok(Flag { enabled: on, ..f })
            });
            switched.map(drop)
        }
        Reaction::SurveyPause => {
            let mut s = survey(meta, project, target)?.ok_or_else(gone)?;
            s.enabled = on;
            let json = serde_json::to_string(&s).map_err(|e| Error::Storage(e.to_string()))?;
            meta.save_survey(project, &s.key, &json).map_err(store)
        }
        Reaction::MoodPause => mood::store(meta, project, on),
    }
}

/// Something an order could switch off now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// What the order would do.
    pub reaction: Reaction,
    /// To what.
    pub target: String,
}

/// What an order could switch off in the project: the flags, the surveys
/// and the mood check that are on.
///
/// # Errors
/// The store.
pub fn choices(meta: &Meta, project: &str) -> Result<Vec<Choice>, Error> {
    let of = |reaction: Reaction, target: String| Choice { reaction, target };
    let mut out: Vec<Choice> = flags::read(meta, project)?
        .into_iter()
        .filter(|f| f.enabled)
        .map(|f| of(Reaction::FlagOff, f.key))
        .collect();
    out.extend(
        meta.surveys(project)
            .map_err(store)?
            .iter()
            .filter_map(|j| serde_json::from_str::<Survey>(j).ok())
            .filter(|s| s.enabled)
            .map(|s| of(Reaction::SurveyPause, s.key)),
    );
    if mood::read(meta, project)? {
        out.push(of(Reaction::MoodPause, String::new()));
    }
    Ok(out)
}
