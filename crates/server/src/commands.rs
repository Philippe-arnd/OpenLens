//! The server as the host of engine commands (#494, D-042): the stores,
//! and the cached board and timeline the commands read.

use openlens_engine::commands::alerts::Delivery;
use openlens_engine::commands::tickets::GitHub;
use openlens_engine::commands::{Caller, Change, Error, Host};
use openlens_featuremap::FeatureMap;
use openlens_meta::{Meta, Project};
use openlens_query::QueryEngine;

use crate::AppState;

impl Host for AppState {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn query(&self) -> &QueryEngine {
        &self.query
    }

    async fn project(&self, id: &str) -> Option<Project> {
        let meta = self.meta.clone();
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || meta.project(&id))
            .await
            .ok()?
            .ok()?
    }

    async fn feature_map(&self, project: &str) -> Option<(FeatureMap, i64)> {
        crate::load_map(self, project).await
    }

    /// Written like captured events, and durable when this returns
    /// (#1130): off the async workers, since storing waits for the disk.
    async fn store_events(&self, events: Vec<openlens_event::Event>) -> Result<(), String> {
        if crate::capture::disk_full(self).is_some() {
            return Err("the data volume is almost full: nothing is written".to_owned());
        }
        let state = self.clone();
        tokio::task::spawn_blocking(move || crate::capture::store(&state, &events))
            .await
            .map_err(|e| e.to_string())?
    }

    fn compare_releases(&self, project: &str, environment: &str) {
        crate::boards::compare_releases(self, project, environment);
    }

    async fn board(
        &self,
        project: &str,
        f: &openlens_engine::Filters,
        map: Option<(&FeatureMap, i64)>,
    ) -> openlens_engine::Result<openlens_engine::Board> {
        let b = crate::boards::board(self, project, f, map).await?;
        // A command decides from a board: never from a part of it (D-269).
        b.all_read()?;
        Ok(b)
    }

    async fn full_board(
        &self,
        project: &str,
        f: &openlens_engine::Filters,
        map: Option<(&FeatureMap, i64)>,
    ) -> openlens_engine::Result<openlens_engine::FullBoard> {
        crate::boards::full_if_read(self, project, f, map).await
    }

    fn changes(&self, project: &str, releases: &[(String, String)], days: i64) -> Vec<Change> {
        crate::timeline::collect_or_none(self, project, releases, days, "UTC")
            .into_iter()
            .map(|m| Change {
                day: m.day,
                kind: m.kind,
                text: m.text,
            })
            .collect()
    }

    fn decisions_counted(&self, project: &str, waiting: usize) {
        self.caches.waiting.insert(project.to_owned(), waiting);
    }

    fn alert_level(&self, project: &str, env: &str) -> String {
        crate::environments::current(self, project)
            .rules
            .level(env)
            .to_owned()
    }

    async fn send_alert(
        &self,
        msg: &openlens_engine::commands::alert_channels::Message,
    ) -> Vec<Delivery> {
        crate::alerts::deliver(self, msg).await
    }

    async fn send_channel(
        &self,
        channel: &openlens_meta::AlertChannel,
        msg: &openlens_engine::commands::alert_channels::Message,
    ) -> openlens_engine::commands::alert_channels::Attempt {
        crate::alert_send::send(channel.clone(), msg.clone()).await
    }

    fn github(&self, project: &str) -> Option<GitHub> {
        crate::tickets::github(self, project).map(|(api, repo, token)| GitHub { api, repo, token })
    }

    async fn github_call(
        &self,
        method: &str,
        url: &str,
        token: &str,
        body: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        let (method, url, token) = (method.to_owned(), url.to_owned(), token.to_owned());
        tokio::task::spawn_blocking(move || crate::tickets::gh(&method, &url, &token, body))
            .await
            .map_err(|e| e.to_string())?
    }

    fn set_github_token(&self, token: &str) -> Result<(), String> {
        let s = crate::secrets::seal(&self.data_dir, token)?;
        self.meta
            .set_setting("github_token", &s)
            .map_err(|e| e.to_string())
    }

    fn random_hex(&self, bytes: usize) -> String {
        crate::cookieless::random_hex(bytes)
    }

    fn data_dir(&self) -> &std::path::Path {
        &self.data_dir
    }

    fn capacity_inputs(&self) -> openlens_engine::capacity::Inputs {
        crate::capacity::inputs(self)
    }

    fn process_memory(&self) -> Option<openlens_engine::capacity::Memory> {
        crate::self_usage::memory()
    }

    fn public_url(&self) -> Option<String> {
        crate::fixed_public_url()
    }

    fn password_login(&self) -> bool {
        crate::password::enabled()
    }

    fn instance_facts(&self) -> openlens_engine::commands::setup::InstanceFacts {
        openlens_engine::commands::setup::InstanceFacts {
            smtp: crate::digest::login_mail().is_some(),
            s3: crate::s3::configured(&self.meta, &self.data_dir).is_some(),
            ai: crate::llm::config(self).is_some(),
        }
    }

    async fn s3_holdings(&self) -> Result<openlens_engine::commands::storage::Holdings, Error> {
        crate::s3_asked::holdings(self).await
    }

    async fn delete_s3_leftovers(
        &self,
        project: &str,
    ) -> Result<openlens_engine::commands::storage::Leftover, Error> {
        crate::s3_asked::delete_leftovers(self, project).await
    }

    async fn bring_cold_days_back(
        &self,
    ) -> Result<openlens_engine::commands::storage::ColdDays, Error> {
        crate::s3_asked::bring_back(self).await
    }

    async fn erase_collected(
        &self,
        project: &str,
    ) -> Result<openlens_engine::commands::projects::Erased, Error> {
        let (st, id) = (self.clone(), project.to_owned());
        tokio::task::spawn_blocking(move || crate::purge::erase_collected(&st, &id))
            .await
            .map_err(|_| Error::Storage("the erasure stopped before its end".to_owned()))
    }

    fn digest_to(&self) -> Vec<String> {
        crate::digest::recipients()
    }

    async fn handbook_health(
        &self,
        project: &str,
        environment: &str,
        version: i64,
    ) -> Option<openlens_engine::handbook::Read> {
        crate::handbook::health(self, project, environment, version)
    }

    async fn cached_board(
        &self,
        project: &Project,
        tz: Option<&str>,
    ) -> openlens_engine::commands::portfolio::CachedBoard {
        crate::boards::kept_default(self, project, tz).await
    }
}

/// `?tz=`: the zone in which a request gives its times and reads those of
/// the answer (#215; the `--tz` of the CLI), UTC when absent.
#[derive(serde::Deserialize, Default)]
pub(crate) struct ZoneQuery {
    #[serde(default)]
    tz: Option<String>,
}

impl ZoneQuery {
    /// The caller of a command that reads times.
    ///
    /// # Errors
    /// The name is no zone: read in UTC, the times would be hours away.
    pub(crate) fn caller(self) -> Result<Caller, Error> {
        let tz = self.tz.filter(|t| !t.is_empty());
        if tz
            .as_deref()
            .is_some_and(|t| t.parse::<chrono_tz::Tz>().is_err())
        {
            return Err(Error::Invalid(
                "tz is an IANA time zone, such as Europe/Paris".into(),
            ));
        }
        Ok(Caller {
            tz,
            ..Caller::default()
        })
    }
}

/// The caller of a command made from a dashboard request: the viewer's
/// own time zone when it is valid, whether they may read personal text
/// (admins, #718), and the projects they may see (a
/// signed-in viewer's, else a project-limited API token's; `None` for
/// the admin token and admins of every project).
///
/// Who calls (#807): the viewer, the owner for the admin token, or a
/// scoped token's owner; `admin` for an admin of every project and the
/// admin token (an adapter that checked an `admin` token sets it).
pub(crate) fn caller(state: &AppState, headers: &axum::http::HeaderMap) -> Caller {
    let viewer = crate::auth::viewer(state, headers);
    let projects = match &viewer {
        Some(v) => v.projects.clone(),
        None => crate::scopes::limited_to(state, headers),
    };
    let admin_token = viewer.is_none()
        && headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|t| crate::admin_token_matches(state, t.trim()));
    let (user, admin) = match &viewer {
        Some(v) => (Some(v.id.clone()), v.admin && v.projects.is_none()),
        None if admin_token => (Some(crate::auth::OWNER.to_owned()), true),
        None => (crate::scopes::token_owner(state, headers), false),
    };
    Caller {
        session: viewer.is_some() && !headers.contains_key("authorization"),
        detail: viewer.as_ref().is_some_and(|v| v.admin),
        tz: viewer
            .and_then(|v| v.tz)
            .filter(|t| t.parse::<chrono_tz::Tz>().is_ok()),
        projects,
        user,
        admin,
    }
}
