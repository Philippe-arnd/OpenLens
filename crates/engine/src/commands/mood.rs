//! The mood check (#1083, D-177): one question to the app's users, "how's
//! it going today?", with three answers (*not great*, *okay*, *great*),
//! shown by the browser SDK after a success event or at a quiet moment,
//! at most once every [`EVERY_DAYS`] days per browser.
//!
//! Off until a person turns it on: it changes what the app's users see,
//! so a coding agent files `mood.set` as an approval request (D-130) and
//! an instance admin approves it. `mood.set` needs an admin: a `write`
//! token cannot turn it on alone. While it is on, `/flags` sends the
//! map's success events so the prompt can follow one.

use openlens_featuremap::FeatureMap;
use openlens_meta::{Meta, Project};
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};

/// The project setting that holds it (`{"on":true}`).
pub const SETTING: &str = "mood_check";

/// Days between two prompts in one browser, counted from when it shows
/// (fixed, D-177). The SDK holds the same number (`mood-rules.ts`).
pub const EVERY_DAYS: i64 = 30;

/// The page languages the prompt speaks (`<html lang>`); any other page
/// gets English.
pub const LANGUAGES: &[&str] = &["en", "fr", "de", "es", "pt"];

/// What the setting stores.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    on: bool,
}

/// Whether project `project` has the mood check on.
///
/// # Errors
/// [`Error::Storage`] when it cannot be read: that is not off.
pub fn read(meta: &Meta, project: &str) -> Result<bool, Error> {
    let json = meta
        .project_setting(project, SETTING)
        .map_err(|e| Error::Storage(e.to_string()))?;
    json.filter(|j| !j.is_empty()).map_or(Ok(false), |j| {
        serde_json::from_str::<Stored>(&j)
            .map(|s| s.on)
            .map_err(|e| Error::Storage(format!("the mood check's setting cannot be read: {e}")))
    })
}

/// [`read`], for what has no way to say that it could not be read: off
/// then, so nobody is asked.
#[must_use]
pub fn is_on(meta: &Meta, project: &str) -> bool {
    read(meta, project).unwrap_or(false)
}

/// Turn the mood check of `project` on or off.
pub(crate) fn store(meta: &Meta, project: &str, on: bool) -> Result<(), Error> {
    let j = serde_json::to_string(&Stored { on }).map_err(|e| Error::Storage(e.to_string()))?;
    meta.set_project_setting(project, SETTING, &j)
        .map_err(|e| Error::Storage(e.to_string()))
}

/// The success events of `m`, each once, in the map's order: the prompt
/// may show after one of them.
#[must_use]
pub fn success_events(m: &FeatureMap) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in m.features.iter().filter_map(|f| f.success.as_deref()) {
        if !out.iter().any(|x| x == e) {
            out.push(e.to_owned());
        }
    }
    out
}

async fn project<H: Host>(host: &H, id: &str) -> Result<Project, Error> {
    host.project(id).await.ok_or(Error::NotFound)
}

/// The input of `mood.get`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GetInput {
    /// Project id.
    #[serde(default)]
    pub project: String,
}

/// `mood.get`'s answer: whether it is on, and how it asks.
#[derive(Debug, Clone, Serialize)]
pub struct State {
    /// The prompt is on: the SDK shows it.
    pub on: bool,
    /// Days between two prompts in one browser.
    pub every_days: i64,
    /// The page languages it speaks; any other page gets English.
    pub languages: &'static [&'static str],
    /// The success events it may follow (the map's); with none, it only
    /// shows at a quiet moment.
    pub after: Vec<String>,
    /// How to turn it on or off: an approval request (D-130).
    pub how: &'static str,
}

/// `mood.get`: the mood check's state in a project.
pub struct Get;

impl Command for Get {
    const NAME: &'static str = "mood.get";
    const ACCESS: Access = Access::Read;
    type Input = GetInput;
    type Output = State;

    async fn run<H: Host>(host: &H, _: &Caller, i: GetInput) -> Result<State, Error> {
        let p = project(host, &i.project).await?;
        let after = host
            .feature_map(&p.id)
            .await
            .map(|(m, _)| success_events(&m))
            .unwrap_or_default();
        Ok(State {
            on: read(host.meta(), &p.id)?,
            every_days: EVERY_DAYS,
            languages: LANGUAGES,
            after,
            how: "It changes what the app's users see: file `mood.set` with `request_approval` ({\"on\": true} or {\"on\": false}), and an instance admin approves it.",
        })
    }
}

/// The input of `mood.set`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SetInput {
    /// Project id.
    #[serde(default)]
    pub project: String,
    /// Show the prompt to the app's users.
    pub on: bool,
}

/// `mood.set`: turn the mood check on or off. An admin's: an agent files
/// it as an approval request.
pub struct Set;

impl Command for Set {
    const NAME: &'static str = "mood.set";
    const ACCESS: Access = Access::Admin;
    type Input = SetInput;
    type Output = bool;

    async fn run<H: Host>(host: &H, _: &Caller, i: SetInput) -> Result<bool, Error> {
        let p = project(host, &i.project).await?;
        store(host.meta(), &p.id, i.on)?;
        Ok(i.on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_that_cannot_be_read_is_not_off() {
        let meta = Meta::in_memory().unwrap();
        let p = meta.create_project("shop", None).unwrap().id;
        assert_eq!(read(&meta, &p), Ok(false));
        store(&meta, &p, true).unwrap();
        assert_eq!(read(&meta, &p), Ok(true));
        meta.set_project_setting(&p, SETTING, "{").unwrap();
        assert!(matches!(read(&meta, &p), Err(Error::Storage(_))));
        assert!(!is_on(&meta, &p), "nobody is asked");
    }

    #[test]
    fn success_events_are_listed_once_in_map_order() {
        let m = openlens_featuremap::parse(
            "features:
  - key: a
    name: A
    entry: { routes: ['/a'] }
    success: saved
  - key: b
    name: B
    entry: { routes: ['/b'] }
    success: sent
  - key: c
    name: C
    entry: { routes: ['/c'] }
    success: saved
  - key: d
    name: D
    entry: { routes: ['/d'] }
",
        )
        .map
        .unwrap();
        assert_eq!(success_events(&m), ["saved", "sent"]);
    }
}
