//! The instance status page (#803, D-129): one public page for the whole
//! instance at `/status`, with the projects an instance admin selects,
//! each as a section built from that project's own public status page
//! (#561, D-079). Nothing is configured twice: a section's components and
//! their public names are the project's own page's.
//!
//! Three commands:
//! - `instance_status_page.get` ([`Access::Admin`]): the settings, and the
//!   projects that may be listed (those whose own page is on);
//! - `instance_status_page.set` ([`Access::Admin`], audited by the front
//!   end): on or off, the page's title, and the projects shown, in order,
//!   with their public names;
//! - `instance_status_page.public` ([`Access::Public`]): what the page
//!   shows. Off, or with no project left to show, it is
//!   [`Error::NotFound`].
//!
//! A project can be selected only while its own page is on; turning that
//! page off later takes the project off the instance page (it stays
//! selected, so turning it back on brings it back). The page never shows
//! a project id: sections, announcements, maintenance and incidents carry
//! the section's public name only.
//!
//! Each section shows its app's icon (served by position, never by id)
//! and, only when the admin ticks "Link to the app" for it (off by
//! default, D-147) and the project has an app address, a link to that
//! address.

use chrono::{DateTime, Utc};
use openlens_meta::{Meta, MetaError};
use serde::{Deserialize, Serialize};

use super::status_page::{
    self, MAX_ANNOUNCEMENTS, MAX_NAME, PublicAnnouncement, PublicComponent, PublicIncident,
    PublicMaintenance, check_name,
};
use super::{Access, Caller, Command, Error, Host};

/// Projects the page shows at most, so one request stays one bounded
/// computation.
pub const MAX_PROJECTS: usize = 20;
/// The instance setting that holds the page's settings (JSON).
pub const SETTING: &str = "instance_status_page";
/// The page's title when none is given.
pub const DEFAULT_TITLE: &str = "Status";
/// The page's address.
pub const PATH: &str = "/status";
/// A section's icon: `?n=` its place on the page, from 1. One path
/// segment with a dot, which no project page's slug may hold.
pub const ICON_PATH: &str = "/status/app.icon";
/// Projects whose own page is on, listed at most as candidates.
const MAX_CANDIDATES: usize = 1_000;

fn storage(e: MetaError) -> Error {
    match e {
        MetaError::Invalid(m) => Error::Invalid(m.to_owned()),
        e => Error::Storage(e.to_string()),
    }
}

/// One selected project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Project id (never shown on the public page).
    pub project: String,
    /// Its public name; empty: the project's name.
    #[serde(default)]
    pub name: String,
    /// Its section name links to the app's address (D-147). Off by
    /// default: the address becomes public only by the admin's choice.
    #[serde(default)]
    pub link: bool,
}

/// The instance status page's settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Served to anyone at `/status`.
    #[serde(default)]
    pub enabled: bool,
    /// The page's title ("Acme services").
    #[serde(default = "default_title")]
    pub title: String,
    /// The projects shown, in order.
    #[serde(default)]
    pub projects: Vec<Entry>,
}

fn default_title() -> String {
    DEFAULT_TITLE.to_owned()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            title: default_title(),
            projects: Vec::new(),
        }
    }
}

/// The stored settings, or the defaults (off, no project) when none are.
/// What no longer passes the checks is left out.
///
/// # Errors
/// They cannot be read: the defaults would replace them at the next edit.
pub fn load(meta: &Meta) -> Result<Settings, Error> {
    read(meta.setting(SETTING).map_err(storage)?.as_deref())
}

/// The settings as stored in `kept`.
fn read(kept: Option<&str>) -> Result<Settings, Error> {
    let mut s = match kept {
        None => Settings::default(),
        Some(j) => serde_json::from_str(j).map_err(|_| {
            Error::Storage("the stored settings of the instance status page cannot be read".into())
        })?,
    };
    if check_name(&s.title).is_err() {
        s.title = default_title();
    }
    let mut seen: Vec<Entry> = Vec::new();
    for e in s.projects {
        let named = e.name.is_empty() || check_name(&e.name).is_ok_and(|n| n == e.name);
        if named && !seen.iter().any(|x| x.project == e.project) {
            seen.push(e);
        }
    }
    seen.truncate(MAX_PROJECTS);
    s.projects = seen;
    Ok(s)
}

/// A project whose own page is on, so it may be listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    /// Project id.
    pub project: String,
    /// The project's name.
    pub name: String,
    /// Its own page's slug.
    pub slug: String,
    /// Its app address (Settings → Project), when one is set: what
    /// "Link to the app" would publish.
    pub address: Option<String>,
    /// The environments its own page shows: what listing it makes public
    /// here too.
    pub environments: Vec<String>,
}

/// The project's app address as a link may show it: the `app_url`
/// setting, reduced to `http(s)://host[:port]`, or `None` when there is
/// none or it is not one.
#[must_use]
pub fn app_address(meta: &Meta, project: &str) -> Option<String> {
    let raw = meta.project_setting(project, "app_url").ok().flatten()?;
    let raw = raw.trim();
    let (scheme, rest) = raw.split_once("://")?;
    if scheme != "https" && scheme != "http" {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    let fine = !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b));
    fine.then(|| format!("{scheme}://{}", host.to_ascii_lowercase()))
}

/// What `instance_status_page.get` and `.set` return.
#[derive(Debug, Clone, Serialize)]
pub struct View {
    /// The settings.
    #[serde(flatten)]
    pub settings: Settings,
    /// `/status` (prefix it with the server's public address).
    pub path: &'static str,
    /// The projects that may be listed: those whose own page is on.
    pub candidates: Vec<Candidate>,
    /// Selected projects not shown now, because their own page is off.
    pub hidden: Vec<String>,
}

/// The projects whose own page is on: one indexed lookup per project of
/// the instance, at most [`MAX_CANDIDATES`] listed.
pub(crate) fn candidates(meta: &Meta) -> Result<Vec<Candidate>, Error> {
    let mut out = Vec::new();
    for p in meta.projects().map_err(storage)? {
        if out.len() >= MAX_CANDIDATES {
            break;
        }
        if let Some(row) = meta
            .status_page(&p.id)
            .map_err(storage)?
            .filter(|r| r.enabled)
        {
            let own = status_page::settings_of(&row, &status_page::monitored(meta, &p.id)?);
            out.push(Candidate {
                environments: own.components.into_iter().map(|c| c.environment).collect(),
                address: app_address(meta, &p.id),
                project: p.id,
                name: p.name,
                slug: row.slug,
            });
        }
    }
    Ok(out)
}

fn view(meta: &Meta) -> Result<View, Error> {
    let settings = load(meta)?;
    let candidates = candidates(meta)?;
    let hidden = settings
        .projects
        .iter()
        .filter(|e| !candidates.iter().any(|c| c.project == e.project))
        .map(|e| e.project.clone())
        .collect();
    Ok(View {
        settings,
        path: PATH,
        candidates,
        hidden,
    })
}

/// The input of `instance_status_page.get`: none.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GetInput {}

/// `instance_status_page.get`: the instance status page's settings.
pub struct Get;

impl Command for Get {
    const NAME: &'static str = "instance_status_page.get";
    const ACCESS: Access = Access::Admin;
    type Input = GetInput;
    type Output = View;

    async fn run<H: Host>(host: &H, _: &Caller, _: GetInput) -> Result<View, Error> {
        view(host.meta())
    }
}

/// The input of `instance_status_page.set`: only the fields given change.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SetInput {
    /// Serve the page.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// The page's title; empty: [`DEFAULT_TITLE`].
    #[serde(default)]
    pub title: Option<String>,
    /// The projects shown, in order, with their public names and whether
    /// each links to its app. Given, the list replaces the current one.
    #[serde(default)]
    pub projects: Option<Vec<Entry>>,
    /// One project to change (#1428): the others stay as they are, also
    /// those that somebody else changes at the same moment. Not with
    /// `projects`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<OneProject>,
}

/// One project of the page, changed alone. What is not given stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OneProject {
    /// Project id.
    pub project: String,
    /// Shown or not. Turned on, it comes last; turned off, its public name,
    /// link and place are forgotten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    /// Its public name; empty: the project's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its section links to the app's address (D-147).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<bool>,
    /// Its place on the page, from 1; past the end: the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<usize>,
}

/// A project id as an error message may print it.
fn shown_id(id: &str) -> String {
    format!("{:?}", id.chars().take(64).collect::<String>())
}

/// The settings once `i` is applied to `current`, checked. `on` is the
/// projects whose own page is on; a project already selected may stay
/// while its page is off (it is not shown then).
///
/// # Errors
/// What is wrong, for the person.
pub fn changed(current: &Settings, i: &SetInput, on: &[String]) -> Result<Settings, Error> {
    let mut s = current.clone();
    if let Some(on) = i.enabled {
        s.enabled = on;
    }
    if let Some(t) = &i.title {
        s.title = if t.trim().is_empty() {
            default_title()
        } else {
            check_name(t).map_err(|_| {
                Error::Invalid(format!(
                    "the page's title is one line of 1 to {MAX_NAME} characters"
                ))
            })?
        };
    }
    if let Some(list) = &i.projects {
        if list.len() > MAX_PROJECTS {
            return Err(Error::Invalid(format!(
                "{MAX_PROJECTS} projects at most on the instance status page"
            )));
        }
        let mut out: Vec<Entry> = Vec::with_capacity(list.len());
        for e in list {
            let id = e.project.trim();
            if out.iter().any(|x| x.project == id) {
                return Err(Error::Invalid(format!("{} is listed twice", shown_id(id))));
            }
            let kept = current.projects.iter().any(|x| x.project == id);
            if !kept && !on.iter().any(|p| p == id) {
                return Err(own_page_off(id));
            }
            let name = if e.name.trim().is_empty() {
                String::new()
            } else {
                check_name(&e.name)?
            };
            out.push(Entry {
                project: id.to_owned(),
                name,
                link: e.link,
            });
        }
        s.projects = out;
    }
    if let Some(one) = &i.show {
        if i.projects.is_some() {
            return Err(Error::Invalid(
                "give `projects` (the whole list) or `show` (one project), not both".into(),
            ));
        }
        change_one(&mut s.projects, one, on)?;
    }
    Ok(s)
}

/// The refusal of a project whose own page is off.
fn own_page_off(id: &str) -> Error {
    Error::Invalid(format!(
        "project {} has no status page that is on: turn its own page on first (its Settings → Sharing)",
        shown_id(id)
    ))
}

/// Change one project of `list` (see [`OneProject`]).
fn change_one(list: &mut Vec<Entry>, one: &OneProject, on: &[String]) -> Result<(), Error> {
    let id = one.project.trim();
    let at = list.iter().position(|e| e.project == id);
    if one.on == Some(false) {
        if let Some(k) = at {
            list.remove(k);
        }
        return Ok(());
    }
    let (at, mut entry) = match at {
        Some(k) => (k, list.remove(k)),
        None if one.on.is_none() => {
            return Err(Error::Invalid(format!(
                "project {} is not on the instance status page: turn it on first",
                shown_id(id)
            )));
        }
        None if !on.iter().any(|p| p == id) => return Err(own_page_off(id)),
        None if list.len() >= MAX_PROJECTS => {
            return Err(Error::Invalid(format!(
                "{MAX_PROJECTS} projects at most on the instance status page: take one off first"
            )));
        }
        None => {
            let new = Entry {
                project: id.to_owned(),
                name: String::new(),
                link: false,
            };
            (list.len(), new)
        }
    };
    if let Some(name) = &one.name {
        entry.name = if name.trim().is_empty() {
            String::new()
        } else {
            check_name(name)?
        };
    }
    if let Some(link) = one.link {
        entry.link = link;
    }
    let place = one.place.map_or(at, |n| n.saturating_sub(1));
    list.insert(place.min(list.len()), entry);
    Ok(())
}

/// `instance_status_page.set`: turn the page on or off, set its title and
/// the projects it shows (at most [`MAX_PROJECTS`], each with its own
/// page on), in order, with their public names. The front end audits it.
pub struct Set;

impl Command for Set {
    const NAME: &'static str = "instance_status_page.set";
    const ACCESS: Access = Access::Admin;
    type Input = SetInput;
    type Output = View;

    async fn run<H: Host>(host: &H, _: &Caller, i: SetInput) -> Result<View, Error> {
        let meta = host.meta();
        let on: Vec<String> = candidates(meta)?.into_iter().map(|c| c.project).collect();
        // Read and stored in one transaction: two people who change one
        // project each at the same moment both keep their change.
        meta.edit_setting(SETTING, |kept| {
            let s = changed(&read(kept.as_deref())?, &i, &on)?;
            let json = serde_json::to_string(&s).map_err(|e| Error::Storage(e.to_string()))?;
            Ok::<_, Error>((json, ()))
        })
        .map_err(storage)??;
        view(host.meta())
    }
}

/// One project's section of the page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Section {
    /// Its public name.
    pub name: String,
    /// Project id, for the icon route only: never serialized nor shown.
    #[serde(skip)]
    pub project: String,
    /// The app's address, only when the admin chose to link it (D-147).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// `operational`, `degraded`, `down`, `maintenance` or `unknown`.
    pub state: &'static str,
    /// Since when (Unix seconds), when known.
    pub since: Option<i64>,
    /// Its components, as on its own page.
    pub components: Vec<PublicComponent>,
    /// Its pinned notice, if one is active.
    pub notice: Option<PublicAnnouncement>,
}

/// An item of a project's page, labelled with its section's public name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Labelled<T> {
    /// The section's public name.
    pub project: String,
    /// The item, as on the project's own page.
    #[serde(flatten)]
    pub item: T,
}

/// What the instance status page shows, and nothing else.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InstancePublic {
    /// The page's title.
    pub name: String,
    /// The state of the page as a whole ([`Summary::state`]).
    pub state: &'static str,
    /// Since when (Unix seconds), only for an app alone on the page: one
    /// date for several apps would read as one outage (#1160).
    pub since: Option<i64>,
    /// How many apps are in each state, and the banner's sentence.
    pub summary: Summary,
    /// When this was computed (Unix seconds).
    pub generated_at: i64,
    /// One per project shown, in the admin's order.
    pub sections: Vec<Section>,
    /// The sections' announcements, newest first.
    pub announcements: Vec<Labelled<PublicAnnouncement>>,
    /// Maintenance running now or planned, soonest first.
    pub maintenance: Vec<Labelled<PublicMaintenance>>,
    /// Detected incidents that no announcement follows, newest first.
    pub incidents: Vec<Labelled<PublicIncident>>,
}

/// Apps the banner names at most; the others are counted.
const NAMED: usize = 3;

/// The page's banner (#1160, D-198): how many apps are in each state, the
/// page's own state, and both in one sentence. The page, its JSON and its
/// badge read this one result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// The sentence: `1 of 6 apps is down: Shop`.
    pub text: String,
    /// Apps on the page.
    pub apps: usize,
    /// Apps that work.
    pub working: usize,
    /// Apps partly down or slower.
    pub degraded: usize,
    /// Apps that are down.
    pub down: usize,
    /// Apps under planned maintenance.
    pub maintenance: usize,
    /// Apps without a recent check: never counted as working.
    pub not_checked: usize,
    /// `operational`, `degraded`, `down`, `maintenance` or `unknown`. An
    /// app down among others is `degraded`; `down` is for all of them.
    #[serde(skip)]
    pub state: &'static str,
}

/// `Shop, Billing, Docs and 2 more`.
fn names_of(sections: &[Section], state: &str) -> String {
    let all: Vec<&str> = sections
        .iter()
        .filter(|s| s.state == state)
        .map(|s| s.name.as_str())
        .collect();
    let named = all.iter().take(NAMED).copied().collect::<Vec<_>>();
    let named = named.join(", ");
    match all.len().saturating_sub(NAMED) {
        0 => named,
        more => format!("{named} and {more} more"),
    }
}

/// The banner of a page that shows `sections`. An app alone on the page
/// keeps its own state and words.
#[must_use]
pub fn summary(sections: &[Section]) -> Summary {
    let count = |state: &str| sections.iter().filter(|s| s.state == state).count();
    let (apps, down, degraded) = (sections.len(), count("down"), count("degraded"));
    let (maintenance, working) = (count("maintenance"), count("operational"));
    let not_checked = apps - down - degraded - maintenance - working;
    let is = |n: usize| if n == 1 { "is" } else { "are" };
    let some = |n: usize, word: &str, state: &str| {
        format!(
            "{n} of {apps} apps {} {word}: {}",
            is(n),
            names_of(sections, state)
        )
    };
    let (state, mut text) = match sections {
        [only] => (only.state, status_page::state_words(only.state).to_owned()),
        _ if not_checked == apps => ("unknown", "Not checked yet".to_owned()),
        _ if down == apps => ("down", "All apps are down".to_owned()),
        _ if down > 0 => ("degraded", some(down, "down", "down")),
        _ if degraded > 0 => ("degraded", some(degraded, "degraded", "degraded")),
        _ if maintenance > 0 => (
            "maintenance",
            format!(
                "Planned maintenance on {maintenance} app{}",
                if maintenance == 1 { "" } else { "s" }
            ),
        ),
        _ if working == apps => ("operational", "All apps are working".to_owned()),
        _ => (
            "operational",
            format!("{working} of {apps} apps {} working", is(working)),
        ),
    };
    // What the sentence leaves out, counted apart.
    if apps > 1 {
        if down > 0 && degraded > 0 {
            text.push_str(&format!(" · {degraded} degraded"));
        }
        if down + degraded > 0 && maintenance > 0 {
            text.push_str(&format!(" · {maintenance} under maintenance"));
        }
        if not_checked > 0 && not_checked < apps {
            text.push_str(&format!(" · {not_checked} not checked"));
        }
    }
    Summary {
        text,
        apps,
        working,
        degraded,
        down,
        maintenance,
        not_checked,
        state,
    }
}

/// One shown project: its section's public name, id and name.
#[derive(Debug, Clone)]
pub struct Shown {
    /// The section's public name.
    pub label: String,
    /// Project id.
    pub project: String,
    /// The project's name.
    pub name: String,
    /// Its own page's components.
    pub components: Vec<status_page::Component>,
    /// The app's address, when the section links to it.
    pub url: Option<String>,
}

fn tagged<T>(label: &str, items: Vec<T>) -> Vec<Labelled<T>> {
    items
        .into_iter()
        .map(|item| Labelled {
            project: label.to_owned(),
            item,
        })
        .collect()
}

/// What the page shows for `shown`, titled `title`, as of `now`: each
/// project's [`status_page::public`] result, merged.
///
/// # Errors
/// When the store cannot be read.
pub fn public(
    meta: &Meta,
    title: &str,
    shown: &[Shown],
    now: DateTime<Utc>,
) -> Result<InstancePublic, Error> {
    let mut sections = Vec::with_capacity(shown.len());
    let mut announcements = Vec::new();
    let mut maintenance = Vec::new();
    let mut incidents = Vec::new();
    for s in shown.iter().take(MAX_PROJECTS) {
        let p = status_page::public(meta, &s.project, &s.name, &s.components, false, now)?;
        announcements.extend(tagged(&s.label, p.announcements));
        maintenance.extend(tagged(&s.label, p.maintenance));
        incidents.extend(tagged(&s.label, p.incidents));
        sections.push(Section {
            name: s.label.clone(),
            project: s.project.clone(),
            url: s.url.clone(),
            state: p.state,
            since: p.since,
            components: p.components,
            notice: p.notice,
        });
    }
    announcements.sort_by_key(|a| std::cmp::Reverse((a.item.starts_at, a.item.id)));
    announcements.truncate(MAX_ANNOUNCEMENTS);
    maintenance.sort_by_key(|m| (m.item.starts_at, m.item.ends_at));
    incidents.sort_by_key(|i| std::cmp::Reverse(i.item.started_at));
    let summary = summary(&sections);
    let since = match sections.as_slice() {
        [only] => only.since,
        _ => None,
    };
    Ok(InstancePublic {
        name: title.to_owned(),
        state: summary.state,
        since,
        summary,
        generated_at: now.timestamp(),
        sections,
        announcements,
        maintenance,
        incidents,
    })
}

/// A section's public name: the one chosen, else the project's name cut
/// to [`MAX_NAME`] characters on one line.
pub(crate) fn section_name(e: &Entry, project_name: &str) -> String {
    if !e.name.is_empty() {
        return e.name.clone();
    }
    let n: String = project_name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    let n = n.trim();
    if n.is_empty() {
        status_page::DEFAULT_NAME.to_owned()
    } else {
        n.to_owned()
    }
}

/// The input of `instance_status_page.public`: none.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PublicInput {}

/// `instance_status_page.public`: what `/status` shows. Anyone may run
/// it; off, or with no selected project whose own page is on, it is
/// [`Error::NotFound`].
pub struct GetPublic;

impl Command for GetPublic {
    const NAME: &'static str = "instance_status_page.public";
    const ACCESS: Access = Access::Public;
    type Input = PublicInput;
    type Output = InstancePublic;

    async fn run<H: Host>(host: &H, _: &Caller, _: PublicInput) -> Result<InstancePublic, Error> {
        let meta = host.meta();
        let s = load(meta)?;
        if !s.enabled {
            return Err(Error::NotFound);
        }
        let mut shown = Vec::with_capacity(s.projects.len());
        for e in &s.projects {
            let Some(row) = meta
                .status_page(&e.project)
                .map_err(storage)?
                .filter(|r| r.enabled)
            else {
                continue;
            };
            let Some(p) = host.project(&e.project).await else {
                continue;
            };
            let own = status_page::settings_of(&row, &status_page::monitored(meta, &p.id)?);
            let url = if e.link {
                app_address(meta, &p.id)
            } else {
                None
            };
            shown.push(Shown {
                url,
                label: section_name(e, &p.name),
                project: p.id,
                name: p.name,
                components: own.components,
            });
        }
        if shown.is_empty() {
            return Err(Error::NotFound);
        }
        public(meta, &s.title, &shown, Utc::now())
    }
}
