//! `errors.list`: the errors of a period, the share of the sessions with an
//! error against the period before, and the newest release. Written in
//! [`crate::errors::list`]; here each group gets what is on the disk beside
//! the events: whether its sessions were recorded, and where its source maps
//! say it comes from; and the open next action about it.

use std::collections::HashSet;

use openlens_errors::Original;
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::errors::context::{self, WATCH_MAX, Watch};
use crate::errors::list::{self, Ask, ErrorList, ListedError, Part, Unread};
use crate::errors::{Origin, Sort};
use crate::{EngineError, Filters, UnreadReason};

/// The input of `errors.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// The environment, role and release, and the period, as the board's.
    pub filters: Filters,
    /// `browser` or `server`: only the errors raised there (all when
    /// absent).
    #[serde(default)]
    pub origin: Option<String>,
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
        let out = parts(host, input).await?;
        // An empty list would read as no error.
        if out.unread.iter().any(|u| u.part == Part::Groups) {
            let why = "the error groups could not be read".to_owned();
            return Err(Error::Unavailable(why));
        }
        Ok(out)
    }
}

/// `errors.list` for the page, which still shows the sessions when the groups
/// cannot be read: [`Part::Groups`] is then in [`ErrorList::unread`].
///
/// # Errors
/// As the command, but for the groups.
pub async fn parts<H: Host>(host: &H, input: ListInput) -> Result<ErrorList, Error> {
    let sort = match input.sort.as_deref().map(str::trim) {
        None | Some("") => Sort::default(),
        Some(s) => Sort::parse(s).ok_or_else(|| {
            Error::Invalid(format!("sort must be one of {}", Sort::NAMES.join(", ")))
        })?,
    };
    let ask = Ask {
        origin: Origin::parse(input.origin.as_deref()),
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
    match super::actions::on_errors(host.meta(), &p.id) {
        Ok(mut open) => {
            for g in &mut out.groups {
                g.action = open.remove(&g.group.fingerprint);
            }
        }
        Err(_) => out.unread.push(Unread {
            part: Part::Action,
            reason: UnreadReason::Error,
        }),
    }
    let page = format!(
        "{}/p/{}/errors?env={}",
        host.public_url().unwrap_or_default(),
        p.id,
        crate::release_git::segment(&input.filters.environment)
    );
    for g in &mut out.groups {
        g.agent_text = context::agent_text(g, &out.period, &page);
    }
    Ok(out)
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
        .flat_map(|g| {
            let linked = g.group.linked.iter().map(|s| &s.session);
            linked.chain(g.watch.iter().map(|s| &s.session)).cloned()
        })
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
    for g in groups.iter_mut() {
        // A server error sent without a session is linked by its request.
        for s in &g.group.linked {
            if !g.watch.iter().any(|w| w.session == s.session) {
                g.watch.push(Watch {
                    session: s.session.clone(),
                    at: s.last_seen.clone(),
                });
            }
        }
        g.watch.retain(|w| recorded.contains(&w.session));
        g.watch.truncate(WATCH_MAX);
    }
    for (g, original) in groups.iter_mut().zip(original) {
        g.original = original;
    }
}
