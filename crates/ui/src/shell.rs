//! The shell (#540): the sidebar (brand, project switch, Go to…, the
//! sections, the settings and the account at the bottom, #1305), the sticky
//! top bar with the breadcrumb and a place for the page's context, and the
//! section tabs under it. It works without script: the project switch and
//! the account menu are native `popover`s; no `accesskey`, which can collide
//! with screen reader shortcuts (#685): Search is the keyboard way.
//! The phone's menu is in [`crate::nav_drawer`].
//!
//! Moved out of `lib.rs` (the file-length check) when the shell changed.

use maud::DOCTYPE;

use super::*;

/// One sidebar entry (#402): a section whose pages are tabs. `tabs` are
/// (path under `/p/<id>`, tab label, the page titles that belong to it).
pub(crate) struct NavGroup {
    pub(crate) label: &'static str,
    pub(crate) icon: &'static str,
    pub(crate) tabs: &'static [(&'static str, &'static str, &'static [&'static str])],
}

/// The first entry: the project's home page.
const HOME: &str = "Home";

/// The entry with the count of the decisions that wait.
const ACTIONS: &str = "Next actions";

/// The project menu (#402, #1305), in the order of UI v4; its last entry,
/// the project's settings, is drawn at the bottom. Every page keeps its URL;
/// a section opens its first tab. A page that does not exist gets no tab.
pub(crate) const NAV: &[NavGroup] = &[
    NavGroup {
        label: HOME,
        icon: "board",
        tabs: &[("", HOME, &[HOME])],
    },
    NavGroup {
        label: ACTIONS,
        icon: "list-checks",
        tabs: &[("/actions", ACTIONS, &[ACTIONS])],
    },
    NavGroup {
        label: "Ask",
        icon: "sparkle",
        tabs: &[("/ask", "Ask", &["Ask"])],
    },
    NavGroup {
        label: "Releases",
        icon: "release",
        tabs: &[
            ("/releases", "Releases", &["Releases"]),
            ("/timeline", "Timeline", &["Timeline"]),
        ],
    },
    NavGroup {
        label: "Live",
        icon: "pulse",
        tabs: &[
            ("/live", "Live", &["Live"]),
            ("/uptime", "Uptime", &["Uptime"]),
            ("/rules", "Alert rules", &["Alert rules"]),
        ],
    },
    NavGroup {
        label: "Quality",
        icon: "alert",
        tabs: &[
            ("/errors", "Errors", &["Errors"]),
            ("/routes", "Routes", &["Routes"]),
            ("/replays", "Replays", &["Replays", "Replay"]),
        ],
    },
    NavGroup {
        label: "Behaviour",
        icon: "events",
        tabs: &[
            ("/events", "Events", &["Events"]),
            ("/pages", "Pages", &["Pages"]),
            // The most viewed page's heatmap; Pages links every other one (#592).
            ("/heatmap", "Heatmap", &["Heatmap"]),
            ("/forms", "Forms", &["Forms"]),
            ("/flows", "Feature flow", &["Feature flow"]),
        ],
    },
    NavGroup {
        label: "People",
        icon: "users",
        tabs: &[
            (
                "/audience",
                "Audience",
                &["Audience", "Person", "All visitors", "Accounts"],
            ),
            ("/retention", "Retention", &["Retention"]),
            ("/churn", "Churn", &["Churn"]),
            ("/acquisition", "Acquisition", &["Acquisition"]),
            ("/revenue", "Revenue", &["Revenue"]),
        ],
    },
    NavGroup {
        label: "Product",
        icon: "box",
        tabs: &[
            ("/features", "Features", &["Features", "Feature map"]),
            ("/goals", "Goals", &["Goals"]),
            ("/flags", "Flags", &["Flags"]),
            ("/surveys", "Surveys", &["Surveys"]),
            ("/feedback", "Feedback", &["Feedback"]),
            ("/handbook", "Handbook", &["Handbook"]),
            ("/digest", "Digest", &["Weekly digest"]),
        ],
    },
    NavGroup {
        label: "Project settings",
        icon: "gear",
        // One scope per project (#438): its tabs, by what they hold.
        tabs: &[
            ("/settings", "General", &["Settings"]),
            ("/settings/install", "Install", &["Install"]),
            ("/settings/alerts", "Alerts", &["Alert settings"]),
            ("/settings/sharing", "Sharing", &["Share links"]),
            ("/settings/environments", "Environments", &["Environments"]),
            ("/settings/data", "Data", &["Project data"]),
        ],
    },
];

/// The pages that a tab's page leads to, by their title.
const UNDER_A_TAB: &[&str] = &["All visitors", "Accounts"];

/// The section a page title belongs to. Titles only, never the project's
/// name: a project may be called "Errors" or "Releases".
fn group_of(title: &str) -> Option<&'static NavGroup> {
    NAV.iter()
        .find(|g| g.tabs.iter().any(|(_, _, titles)| titles.contains(&title)))
}

/// The tabs of the current page's section, when it has more than one.
/// Plain links with `aria-current`, so the keyboard and no-JS just work.
fn section_tabs(title: &str, p: &ProjectInfo<'_>) -> Markup {
    let Some(g) = group_of(title).filter(|g| g.tabs.len() > 1) else {
        return html! {};
    };
    let items: Vec<(String, &str, bool)> = g
        .tabs
        .iter()
        .filter(|(href, _, _)| *href != "/revenue" || has_payment(p.id))
        .map(|(href, label, titles)| {
            (
                format!("/p/{}{href}", p.id),
                *label,
                titles.contains(&title),
            )
        })
        .collect();
    components::tabs(g.label, &items)
}

/// A tab group outside projects: path, label, titles.
pub(crate) type Tabs = &'static [(&'static str, &'static str, &'static [&'static str])];

/// Administration: the whole install, for admins (#403, #438, #883).
pub(crate) const INSTANCE_TABS: Tabs = &[
    ("/users", "Team", &["Team"]),
    ("/settings/tokens", "API tokens", &["API tokens"]),
    ("/settings/ai", "AI", &["AI"]),
    ("/settings/alerts", "Alerts", &["Alert channels"]),
    (
        "/settings/status-page",
        "Status page",
        &["Instance status page"],
    ),
    ("/settings/storage", "Storage", &["Storage and backups"]),
    ("/audit", "Audit log", &["Audit log"]),
    ("/settings/about", "About", &["About"]),
];

/// The signed-in person's own settings (#438).
const PROFILE_TABS: Tabs = &[
    ("/me", "Profile", &["My profile"]),
    ("/me/sign-in", "Sign-in", &["Sign-in"]),
    ("/me/appearance", "Appearance", &["Appearance"]),
    ("/me/tokens", "API tokens", &["Your API tokens"]),
];

/// The scope a page outside projects belongs to: its name, where it
/// starts, and its tabs.
pub(crate) fn scope_of(title: &str) -> Option<(&'static str, &'static str, Tabs)> {
    [
        ("Administration", "/settings", INSTANCE_TABS),
        ("My profile", "/me", PROFILE_TABS),
    ]
    .into_iter()
    .find(|(_, _, tabs)| tabs.iter().any(|t| t.2.contains(&title)))
}

fn instance_tabs(title: &str) -> Markup {
    let Some((name, _, tabs)) = scope_of(title) else {
        return html! {};
    };
    let items: Vec<(String, &str, bool)> = tabs
        .iter()
        .map(|(href, label, titles)| ((*href).to_owned(), *label, titles.contains(&title)))
        .collect();
    components::tabs(name, &items)
}

/// The sections of the menu, and the project's settings, which every menu
/// draws apart, at its bottom.
pub(crate) fn sections() -> (&'static [NavGroup], Option<&'static NavGroup>) {
    match NAV.split_last() {
        Some((settings, sections)) => (sections, Some(settings)),
        None => (NAV, None),
    }
}

/// One entry of the menu, in the sidebar or the drawer. With decisions
/// waiting, *Next actions* shows how many (a dot on the narrow rail) and
/// says it in its name.
pub(crate) fn nav_entry(p: &ProjectInfo<'_>, g: &NavGroup, current: Option<&str>) -> Markup {
    let waiting = (g.label == ACTIONS)
        .then(|| waiting_in(p.id))
        .flatten()
        .filter(|n| *n > 0);
    let name = waiting.map(|n| match n {
        1 => format!("{}, 1 decision waits", g.label),
        n => format!("{}, {n} decisions wait", g.label),
    });
    html! {
        a href={ "/p/" (p.id) (g.tabs[0].0) } title=(g.label) aria-current=[(current == Some(g.label)).then_some("page")] aria-label=[name] {
            (icon(g.icon)) span.label { (g.label) }
            // The space keeps the name and the number two words, as the
            // accessible name says them.
            @if let Some(n) = waiting { " " span.nav-count aria-hidden="true" { @if n > 99 { "99+" } @else { (n) } } }
        }
    }
}

/// The link to Administration, for the readers who may open it.
pub(crate) fn admin_entry(title: &str) -> Markup {
    let on = scope_of(title).is_some_and(|s| s.1 == "/settings");
    html! {
        @if viewer_is_admin() {
            a href="/settings" title="Administration" aria-current=[on.then_some("page")] {
                (icon("shield")) span.label { "Administration" }
            }
        }
    }
}

/// The links to every project and to the portfolio.
pub(crate) fn all_projects(title: &str) -> Markup {
    html! {
        a href="/projects" title="Projects" aria-current=[(title == "Projects").then_some("page")] {
            (icon("grid")) span.label { "Projects" }
        }
        @if viewer_has_portfolio() {
            a href="/portfolio" title="Portfolio" aria-current=[(title == "Portfolio").then_some("page")] {
                (icon("layers")) span.label { "Portfolio" }
            }
        }
    }
}

/// The other projects the project switch offers at most: *Projects* lists
/// them all.
const SWITCH_MAX: usize = 12;

/// What the project switch holds: the reader's other projects, then the
/// pages about all of them.
pub(crate) fn switch_links(p: &ProjectInfo<'_>, title: &str) -> Markup {
    html! {
        @for other in viewer_projects().iter().filter(|o| o.id != p.id).take(SWITCH_MAX) {
            a href={ "/p/" (other.id) } {
                (mark(&other.id, &other.name)) span.label { (other.name) }
            }
        }
        (all_projects(title))
    }
}

static WAITING: std::sync::OnceLock<fn(&str) -> Option<usize>> = std::sync::OnceLock::new();

/// Where the menu reads how many decisions wait for a person in a project:
/// counted from what is stored, without analytics. Set once.
pub fn set_waiting_source(source: fn(&str) -> Option<usize>) {
    let _ = WAITING.set(source);
}

pub(crate) fn waiting_in(project: &str) -> Option<usize> {
    WAITING.get().and_then(|f| f(project))
}

static PAYMENT: std::sync::OnceLock<fn(&str) -> bool> = std::sync::OnceLock::new();

/// Where the tabs read whether a project ever had a payment (#1357): without
/// one, *Revenue* is no tab, and keeps its address and its line in the
/// search. Set once.
pub fn set_payment_source(source: fn(&str) -> bool) {
    let _ = PAYMENT.set(source);
}

/// True when nobody says: the page explains itself.
fn has_payment(project: &str) -> bool {
    PAYMENT.get().is_none_or(|f| f(project))
}

/// A project the reader may open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuProject {
    /// Id.
    pub id: String,
    /// Display name.
    pub name: String,
}

static PROJECTS: std::sync::OnceLock<fn() -> Vec<MenuProject>> = std::sync::OnceLock::new();

/// Where the project switch reads the projects the reader of the request
/// may open, and only those. Set once.
pub fn set_projects_source(source: fn() -> Vec<MenuProject>) {
    let _ = PROJECTS.set(source);
}

pub(crate) fn viewer_projects() -> Vec<MenuProject> {
    PROJECTS.get().map_or_else(Vec::new, |f| f())
}

static ADMIN: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();

/// Where pages learn whether the reader is an admin (the sidebar shows
/// Administration to admins only). Set once.
pub fn set_admin_source(source: fn() -> bool) {
    let _ = ADMIN.set(source);
}

pub(crate) fn viewer_is_admin() -> bool {
    ADMIN.get().is_some_and(|f| f())
}

static SIGNED: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();

/// Where pages learn whether someone is signed in (#843): pages with no
/// project (Projects, Portfolio, Get started) still show the account menu
/// and the link back to the projects. Set once.
pub fn set_signed_source(source: fn() -> bool) {
    let _ = SIGNED.set(source);
}

pub(crate) fn viewer_is_signed() -> bool {
    SIGNED.get().is_some_and(|f| f())
}

static NAME: std::sync::OnceLock<fn() -> Option<String>> = std::sync::OnceLock::new();

/// Where pages learn the reader's display name (#897): the account button
/// shows it with its initial. Set once.
pub fn set_name_source(source: fn() -> Option<String>) {
    let _ = NAME.set(source);
}

fn viewer_name() -> Option<String> {
    NAME.get().and_then(|f| f())
}

/// The account button (#897): the reader's name and its initial when
/// known, else "Account". It opens the account menu.
pub(crate) fn me_button(name: Option<&str>) -> Markup {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    let initial = name
        .and_then(|n| n.chars().find(|c| c.is_alphanumeric()))
        .map(|c| c.to_uppercase().collect::<String>());
    html! {
        button.me type="button" popovertarget="me-menu" title="Account" {
            @match &initial {
                Some(i) => span.avatar.initial aria-hidden="true" { (i) },
                None => span.avatar aria-hidden="true" { (icon("users")) },
            }
            @match name {
                Some(n) => span.label { span.sr-only { "Account: " } (n) },
                // One word: beside the collapse toggle a second line was cut off
                // ("Settings, profi"); the menu says the rest.
                None => span.label { "Account" },
            }
            span.chev aria-hidden="true" { (icon("chev")) }
        }
    }
}

static PORTFOLIO: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();

/// Where pages learn whether the reader may see two projects or more (the
/// sidebar then links the portfolio, #717). Set once.
pub fn set_portfolio_source(source: fn() -> bool) {
    let _ = PORTFOLIO.set(source);
}

fn viewer_has_portfolio() -> bool {
    PORTFOLIO.get().is_some_and(|f| f())
}

/// The project whose menu the instance pages keep (#403), decided by the
/// server per request: the last one visited, if the viewer still sees it,
/// else their only project.
#[derive(Debug, Clone, Default)]
pub struct NavProject {
    /// Id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Capture key.
    pub key: String,
}

static NAV_PROJECT: std::sync::OnceLock<fn() -> Option<NavProject>> = std::sync::OnceLock::new();

/// Where instance pages read the request's [`NavProject`]. Set once.
pub fn set_nav_project_source(source: fn() -> Option<NavProject>) {
    let _ = NAV_PROJECT.set(source);
}

fn nav_project() -> Option<NavProject> {
    NAV_PROJECT.get().and_then(|f| f())
}

/// A breadcrumb (#403): one shared component for every page; the last
/// crumb is the current page.
#[derive(Debug, Clone, Default)]
pub(crate) struct Crumbs(pub Vec<(String, Option<String>)>);

impl Crumbs {
    /// The default trail of a page: `Projects › <project> › <section> ›
    /// <tab>`, or `<scope> › <tab>` (Administration, My profile).
    pub(crate) fn of(title: &str, project: Option<&ProjectInfo<'_>>) -> Self {
        let mut c = Vec::new();
        if let Some((name, home, tabs)) = scope_of(title)
            && let Some(t) = tabs.iter().find(|t| t.2.contains(&title))
        {
            c.push((name.to_owned(), Some(home.to_owned())));
            c.push((t.1.to_owned(), None));
            return Self(c);
        }
        let Some(p) = project else {
            return Self(c);
        };
        c.push(("Projects".to_owned(), Some("/projects".to_owned())));
        c.push((p.name.to_owned(), Some(format!("/p/{}", p.id))));
        if let Some(g) = group_of(title) {
            if g.label != HOME {
                let first = format!("/p/{}{}", p.id, g.tabs[0].0);
                c.push((g.label.to_owned(), (g.tabs.len() > 1).then_some(first)));
            }
            if g.tabs.len() > 1
                && let Some(t) = g.tabs.iter().find(|t| t.2.contains(&title))
            {
                // A page under a tab of its own name: the trail goes on to it.
                let under = UNDER_A_TAB.contains(&title);
                let tab = under.then(|| format!("/p/{}{}", p.id, t.0));
                c.push((t.1.to_owned(), tab));
                if under {
                    c.push((title.to_owned(), None));
                }
            }
        } else {
            c.push((title.to_owned(), None));
        }
        Self(c)
    }

    /// What a page shows above its title: nothing for one that the menu and
    /// its tabs name already, else the way back to the page it is under.
    fn above(&self, title: &str) -> Self {
        let in_menu = group_of(title).is_some() || scope_of(title).is_some();
        if self.0.len() < 5 && in_menu {
            return Self::default();
        }
        // `Projects` and the project are in the sidebar; the section too.
        let section = |label: &str| NAV.iter().any(|g| g.tabs.len() > 1 && g.label == label);
        let from = self.0.len().saturating_sub(2).min(2);
        Self(
            self.0
                .iter()
                .skip(from)
                .filter(|(label, href)| href.is_none() || !section(label))
                .cloned()
                .collect(),
        )
    }

    fn render(&self) -> Markup {
        if self.0.len() < 2 {
            return html! {};
        }
        let last = self.0.len() - 1;
        html! {
            nav.crumbs aria-label="Breadcrumb" { ol {
                @for (i, (label, href)) in self.0.iter().enumerate() {
                    li {
                        @match (href, i == last) {
                            (_, true) => span aria-current="page" { (label) },
                            (Some(h), false) => a href=(h) { (label) },
                            (None, false) => span { (label) },
                        }
                    }
                }
            } }
        }
    }
}

static POPULATION: std::sync::OnceLock<fn() -> Option<String>> = std::sync::OnceLock::new();

/// Where a page with numbers of people learns whom they stand for, when some
/// users are measured anonymously (D-322). Set once.
pub fn set_population_source(source: fn() -> Option<String>) {
    let _ = POPULATION.set(source);
}

/// Whom the numbers of people of a page stand for, in the engine's words.
pub(crate) fn population_note(words: &str) -> Markup {
    html! { p.muted.small.population role="note" { (words) } }
}

static ICON: std::sync::OnceLock<fn(&str) -> bool> = std::sync::OnceLock::new();

/// Where pages learn whether a project has an icon of its own (the server
/// keeps the fetched favicons on disk). Set once. Without it, or when it
/// says no, the switcher shows the project's initial (#540): no image that
/// may not load.
pub fn set_icon_source(source: fn(&str) -> bool) {
    let _ = ICON.set(source);
}

pub(crate) fn has_icon(id: &str) -> bool {
    ICON.get().is_some_and(|f| f(id))
}

/// The first letter or digit of a name, upper-cased (`?` when it has none).
fn initial(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

/// The project's mark in the switcher: its icon when the server has one,
/// else its monogram.
pub(crate) fn project_mark(p: &ProjectInfo<'_>) -> Markup {
    mark(p.id, p.name)
}

/// The same for a project the switcher offers.
fn mark(id: &str, name: &str) -> Markup {
    html! {
        @if has_icon(id) {
            img.picon src={ "/p/" (id) "/icon" } alt="" width="24" height="24";
        } @else {
            span.monogram aria-hidden="true" { (initial(name)) }
        }
    }
}

/// The account menu (#540): one button opening a popover with the profile,
/// the appearance and logging out. Beside it, the sidebar toggle is always
/// in view (#897): one click folds or unfolds the menu. Signed out, only the
/// toggle is there.
fn user_menu(title: &str, signed: bool) -> Markup {
    let fold = html! {
        a.nav-toggle.collapse href="/nav/collapsed" title="Collapse the menu" aria-label="Collapse the menu" { (icon("sidebar")) }
        a.nav-toggle.expand href="/nav/expanded" title="Expand the menu" aria-label="Expand the menu" { (icon("sidebar-open")) }
    };
    html! {
        @if signed {
            div.me-row {
                (me_button(viewer_name().as_deref()))
                (fold)
            }
            div.me-menu #me-menu popover aria-label="Account" {
                (profile_links(title))
                form #logout method="post" action="/logout" {
                    button type="submit" { (icon("logout")) "Log out" }
                }
            }
        } @else {
            nav.me-row aria-label="Menu" { (fold) }
        }
    }
}

/// The reader's own pages, in the account menu and in the drawer.
pub(crate) fn profile_links(title: &str) -> Markup {
    let mine = scope_of(title).is_some_and(|s| s.1 == "/me");
    html! {
        a href="/me" aria-current=[(mine && title != "Appearance").then_some("page")] { (icon("users")) "My profile" }
        a href="/me/appearance" aria-current=[(title == "Appearance").then_some("page")] { (icon("auto")) "Appearance" }
    }
}

fn shared_layout(title: &str, project: Option<&ProjectInfo<'_>>, body: Markup) -> Markup {
    let p = prefs();
    html! {
        (DOCTYPE)
        html lang="en" data-theme=[p.theme] data-nav=[p.nav_collapsed.then_some("collapsed")] {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                meta name="robots" content="noindex";
                title { (title) @if let Some(p) = project { " · " (p.name) } " · OpenLens" }
                link rel="stylesheet" href=(crate::css_href());
                link rel="icon" type="image/svg+xml" href="/assets/favicon.svg";
            }
            body.shared {
                (icons::sprite())
                div.content {
                    header.shared-banner {
                        span.blob aria-hidden="true" {}
                        strong { "OpenLens" }
                        @if let Some(p) = project { span.muted { (p.name) } }
                        span.pill { "Read-only view" }
                    }
                    main { (body) }
                }
            }
        }
    }
}

/// A page in the shell.
pub(crate) fn layout(title: &str, project: Option<&ProjectInfo<'_>>, body: Markup) -> Markup {
    layout_in(title, project, html! {}, body)
}

/// [`layout`] with the page's context controls (the period, environment,
/// role and release chips, #542) beside its title.
pub(crate) fn layout_in(
    title: &str,
    project: Option<&ProjectInfo<'_>>,
    context: Markup,
    body: Markup,
) -> Markup {
    if shared() {
        return shared_layout(title, project, body);
    }
    // Instance pages keep the last project's menu (#403).
    let remembered = if project.is_none() && scope_of(title).is_some() {
        nav_project()
    } else {
        None
    };
    let held = remembered.as_ref().map(|n| ProjectInfo {
        id: &n.id,
        name: &n.name,
        key: &n.key,
    });
    let project = project.or(held.as_ref());
    let crumbs = Crumbs::of(title, project);
    page(title, project, &crumbs, context, body)
}

/// [`layout`] with an explicit breadcrumb (#403; the feature pages, #411,
/// pass their own).
pub(crate) fn layout_with(
    title: &str,
    project: Option<&ProjectInfo<'_>>,
    crumbs: &Crumbs,
    body: Markup,
) -> Markup {
    page(title, project, crumbs, html! {}, body)
}

/// [`layout_with`] and the page's context controls.
pub(crate) fn layout_with_context(
    title: &str,
    project: Option<&ProjectInfo<'_>>,
    crumbs: &Crumbs,
    context: Markup,
    body: Markup,
) -> Markup {
    page(title, project, crumbs, context, body)
}

/// Around the filter bar of a page: a page sent in two times takes the
/// whole bar from there (D-371). Escaped text never holds a `<`.
pub const FILTERS_START: &str = "<!--filters-->";
/// The end of what [`FILTERS_START`] opens.
pub const FILTERS_END: &str = "<!--/filters-->";
/// Where the page itself starts in `<main>`, after its filters and tabs: a
/// page sent in two times has those already.
pub const PAGE_START: &str = "<!--page-->";

/// The head of a page (`div.heading`) and the rest of its body, so that the
/// filters stand beside the title and the tabs under it. None for a page
/// without one, or with one inside another part.
fn split_head(body: &str) -> Option<(&str, String)> {
    const OPEN: &str = "<div";
    const CLOSE: &str = "</div>";
    let start = body.find("<div class=\"heading\"")?;
    let (before, rest) = body.split_at(start);
    let whole = |tag: &str| {
        before.matches(&format!("<{tag}")).count() == before.matches(&format!("</{tag}>")).count()
    };
    if !["div", "section", "form"].iter().all(|t| whole(t)) {
        return None;
    }
    let (mut depth, mut at) = (0_usize, 0_usize);
    loop {
        let tail = rest.get(at..)?;
        let close = tail.find(CLOSE)?;
        match tail.find(OPEN).filter(|open| *open < close) {
            Some(open) => {
                depth += 1;
                at += open + OPEN.len();
            }
            None => {
                depth = depth.checked_sub(1)?;
                at += close + CLOSE.len();
                if depth == 0 {
                    let (head, after) = rest.split_at(at);
                    return Some((head, format!("{before}{after}")));
                }
            }
        }
    }
}

/// The body of a page as `<main>` holds it: its head, then the rest in one
/// part. The waiting panel stays alone: what follows it hides it.
fn page_body(body: &Markup) -> Markup {
    if body.0.starts_with("<div class=\"board-waiting\"") {
        return body.clone();
    }
    let (head, rest) = split_head(&body.0).unwrap_or_else(|| ("", body.0.clone()));
    html! {
        (PreEscaped(head))
        div.page-body { (PreEscaped(rest)) }
    }
}

fn page(
    title: &str,
    project: Option<&ProjectInfo<'_>>,
    crumbs: &Crumbs,
    context: Markup,
    body: Markup,
) -> Markup {
    let prefs = prefs();
    let trail = crumbs.above(title).render();
    // A page under a tab has the way back to it instead of the tabs.
    let tabs = html! {
        @if trail.0.is_empty() {
            @if let Some(p) = project { (section_tabs(title, p)) }
            (instance_tabs(title))
        }
    };
    let current = project.and_then(|_| group_of(title)).map(|g| g.label);
    // A project page is always read by someone signed in; the others ask
    // the request (#843: Projects and Portfolio lost the account menu).
    let signed = project.is_some() || viewer_is_signed();
    let (body, dialog) = lift_dialog(PreEscaped(crate::table_names::name_tables(
        body.into_string(),
    )));
    // The focus script, only on pages with an action dialog (#1028 B2).
    let marked = |m: &Markup| m.0.contains(crate::dialog_script::MARK);
    let dialogs = marked(&body) || dialog.as_ref().is_some_and(marked);
    // A flash message becomes a toast, and filter forms apply themselves
    // (#1028 B4): each script only where its markup is.
    let toast = body.0.contains(crate::toast_script::MARK);
    let filters = body.0.contains(crate::filters_script::MARK)
        || context.0.contains(crate::filters_script::MARK);
    // The dialog that sets a goal (#1338).
    let goal = body.0.contains(crate::goal_script::MARK);
    // The cards of Next actions (#1329).
    let cards = body.0.contains(crate::cards_script::MARK);
    // The info bubbles open on hover too (#1304).
    let bubbles = crate::info_script::needed(&body.0);
    // The Ctrl K palette (#1028 B3) needs a project: Go to… looks names
    // up in one.
    let palette = project.map(|p| goto::palette(p, viewer_is_admin()));
    html! {
        (DOCTYPE)
        html lang="en" data-theme=[prefs.theme] data-nav=[prefs.nav_collapsed.then_some("collapsed")] {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, interactive-widget=resizes-content";
                meta name="color-scheme" content="light dark";
                // Tabs of several projects read apart (#682); an instance page that
                // only keeps the last project's menu does not name it.
                title { (title) @if let Some(p) = project.filter(|_| scope_of(title).is_none()) { " · " (p.name) } " · OpenLens" }
                link rel="stylesheet" href=(crate::css_href());
                link rel="icon" type="image/svg+xml" href="/assets/favicon.svg";
                @if dialogs { (PreEscaped(crate::dialog_tag())) }
                @if goal { (PreEscaped(crate::goal_tag())) }
                @if cards { (PreEscaped(crate::cards_tag())) }
                @if palette.is_some() { (PreEscaped(crate::palette_tag())) }
                @if filters { (PreEscaped(crate::filters_tag())) }
                @if toast { (PreEscaped(crate::toast_tag())) }
                @if bubbles { (PreEscaped(crate::info_tag())) }
            }
            body {
                // #680: the first Tab stop skips the sidebar (WCAG 2.4.1).
                a.skip-link href="#main" { "Skip to content" }
                (icons::sprite())
                div.shell inert[dialog.is_some()] {
                    aside.side aria-label="OpenLens" {
                        a.brand href="/" title="OpenLens home" aria-label="OpenLens home" {
                            span.blob aria-hidden="true" {}
                            span.label { "OpenLens" }
                        }
                        @if let Some(p) = project {
                            button.switch type="button" popovertarget="switch-menu" title={ "Project: " (p.name) " (switch)" } {
                                (project_mark(p))
                                span.label { span.sr-only { "Switch project, now " } (p.name) }
                                span.chev aria-hidden="true" { (icon("chev")) }
                            }
                            div.me-menu.switch-menu #switch-menu popover aria-label="Switch project" { (switch_links(p, title)) }
                            (goto::search_link(p))
                            nav.side-nav aria-label="Project" {
                                @for g in sections().0 { (nav_entry(p, g, current)) }
                            }
                        } @else if signed {
                            nav.side-nav aria-label="All projects" { (all_projects(title)) }
                        }
                        div.side-foot {
                            @if signed && (project.is_some() || viewer_is_admin()) {
                                nav.side-nav.side-low aria-label="Settings" {
                                    @if let (Some(p), Some(g)) = (project, sections().1) { (nav_entry(p, g, current)) }
                                    (admin_entry(title))
                                }
                            }
                            (user_menu(title, signed))
                        }
                    }
                    div.content {
                        // A phone's only chrome (#801, #1028 B3): the logo, the
                        // project (or the page's title outside of one), Search and
                        // Menu. Wider screens have the sidebar, and hide it.
                        header.topbar {
                            div.bar {
                                a.logo-btn href="/" aria-label="OpenLens home" title="OpenLens home" { span.blob aria-hidden="true" {} }
                                span.short-title { (project.map_or(title, |p| p.name)) }
                                @if palette.is_some() {
                                    button.bar-btn type="button" popovertarget="palette" aria-label="Search" title="Search" { (icon("search")) }
                                }
                                (crate::nav_drawer::drawer(title, project, current))
                            }
                        }
                        // The stylesheet puts the title first, the filters beside
                        // it and the tabs under it (UI v4).
                        main #main tabindex="-1" {
                            (trail)
                            @if !context.0.is_empty() {
                                div.page-tools { (PreEscaped(FILTERS_START)) (context) (PreEscaped(FILTERS_END)) }
                            }
                            @if !tabs.0.is_empty() { div.subnav { (tabs) } }
                            @if let Some(w) = POPULATION.get().and_then(|f| f()) { (population_note(&w)) }
                            (PreEscaped(PAGE_START))
                            (page_body(&body))
                        }
                        // Only when there is something to do (#1305): About
                        // says the version at any time.
                        @if let Some(u) = update_available() {
                            footer { "OpenLens " (env!("CARGO_PKG_VERSION")) (update_notice(&u)) }
                        }
                    }
                }
                @if let Some(d) = dialog { (d) }
                @if let Some(p) = palette { (p) }
            }
        }
    }
}

/// Splits the open confirmation dialog (see `detail::confirm_dialog`) out
/// of a page's body, so that the shell renders it beside the page and the
/// page itself `inert` (#681): no script, and Tab stays in the dialog.
fn lift_dialog(body: Markup) -> (Markup, Option<Markup>) {
    use crate::detail::{DIALOG_END, DIALOG_START};
    let s = body.into_string();
    let Some(start) = s.find(DIALOG_START) else {
        return (PreEscaped(s), None);
    };
    let Some(len) = s.get(start..).and_then(|t| t.find(DIALOG_END)) else {
        return (PreEscaped(s), None);
    };
    let end = start + len + DIALOG_END.len();
    match (s.get(..start), s.get(start..end), s.get(end..)) {
        (Some(before), Some(dialog), Some(after)) => (
            PreEscaped(format!("{before}{after}")),
            Some(PreEscaped(dialog.to_owned())),
        ),
        _ => (PreEscaped(s), None),
    }
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
