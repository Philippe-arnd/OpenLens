//! `errors.list`: the errors of a period, the share of the sessions with an
//! error against the period before, and the newest release. Written in
//! [`crate::errors::list`]; here each group gets what is on the disk beside
//! the events: whether its sessions were recorded, and where its source maps
//! say it comes from.

use std::collections::HashSet;

use openlens_errors::Original;
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::errors::list::{self, Ask, DEFAULT_DAYS, ErrorList, ListedError, PERIODS};
use crate::errors::{Origin, Sort};
use crate::{EngineError, Filters};

/// The input of `errors.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// The environment, role and release, and the zone of the days.
    pub filters: Filters,
    /// `browser` or `server`: only the errors raised there (all when
    /// absent).
    #[serde(default)]
    pub origin: Option<String>,
    /// Days of the period: 7, 28 or 90 (28 when absent).
    #[serde(default)]
    pub days: Option<i64>,
    /// `users` or `sessions`: the most first (`users` when absent).
    #[serde(default)]
    pub sort: Option<String>,
}

/// `errors.list`: the errors of a period.
pub struct List;

impl Command for List {
    const NAME: &'static str = "errors.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = ErrorList;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<ErrorList, Error> {
        let days = input.days.unwrap_or(DEFAULT_DAYS);
        if !PERIODS.contains(&days) {
            return Err(Error::Invalid("days must be 7, 28 or 90".to_owned()));
        }
        let sort = match input.sort.as_deref().map(str::trim) {
            None | Some("") => Sort::default(),
            Some(s) => Sort::parse(s).ok_or_else(|| {
                Error::Invalid(format!("sort must be one of {}", Sort::NAMES.join(", ")))
            })?,
        };
        let ask = Ask {
            origin: Origin::parse(input.origin.as_deref()),
            days,
            sort,
        };
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&p.id).await;
        let map = map.as_ref().map(|(m, _)| m);
        let mut out = list::read(host.query(), &p.id, map, &input.filters, ask)
            .await
            .map_err(|e| match e {
                EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
                _ => Error::Unavailable(e.to_string()),
            })?;
        on_disk(host.data_dir(), &p.id, &mut out.groups).await;
        Ok(out)
    }
}

/// What the disk says of the groups.
#[derive(Default)]
struct OnDisk {
    /// Of their sessions, those with a recording.
    recorded: HashSet<String>,
    /// For each group, the source of its latest stack.
    original: Vec<Option<Original>>,
}

/// Mark the linked sessions that have a recording, and give each group the
/// place in the source that the maps of its release name. Off the async
/// threads: a file check per session, and a source map at a time.
async fn on_disk(root: &std::path::Path, project: &str, groups: &mut [ListedError]) {
    let (root, project) = (root.to_owned(), project.to_owned());
    let sessions: HashSet<String> = groups
        .iter()
        .flat_map(|g| g.group.linked.iter().map(|s| s.session.clone()))
        .collect();
    let stacks: Vec<Option<(String, String)>> = groups
        .iter()
        .map(|g| {
            let release = openlens_errors::map_release(g.group.last_release.as_deref()?);
            Some((release, g.group.stack.clone()?))
        })
        .collect();
    // Without an answer, no link opens an empty player.
    let OnDisk { recorded, original } = tokio::task::spawn_blocking(move || {
        let stacks: Vec<Option<(&str, &str)>> = stacks
            .iter()
            .map(|s| s.as_ref().map(|(r, s)| (r.as_str(), s.as_str())))
            .collect();
        OnDisk {
            original: openlens_errors::resolve(&root, &project, &stacks),
            recorded: sessions
                .into_iter()
                .filter(|s| openlens_replay::exists(&root, &project, s))
                .collect(),
        }
    })
    .await
    .unwrap_or_default();
    for s in groups.iter_mut().flat_map(|g| g.group.linked.iter_mut()) {
        s.replay = recorded.contains(&s.session);
    }
    for (g, original) in groups.iter_mut().zip(original) {
        g.original = original;
    }
}
