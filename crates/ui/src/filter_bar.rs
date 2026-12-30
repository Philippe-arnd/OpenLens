//! The filter bar of a page (#542, #1298): the environment, the period, and
//! "Filters" with the role, the release and the team. Without a script every
//! part of it works: the forms are plain GET forms with an *Apply*, and the
//! rest are links.

use crate::*;
use openlens_engine::Window;

/// Which part of the bar a form or a link sets (#542): its own fields are
/// left out of what it keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ctx {
    /// The board's window (`window`, `since`, `from`, `to`).
    Period,
    /// `env`.
    Env,
    /// `role`.
    Role,
    /// `release`.
    Release,
    /// `internal` (the team).
    Team,
    /// The three of the "Filters" form: `role`, `release` and `internal`.
    More,
}

impl Ctx {
    /// Whether this part sets what `one` names.
    fn sets(self, one: Self) -> bool {
        self == one
            || (self == Self::More && matches!(one, Self::Role | Self::Release | Self::Team))
    }
}

/// What a page that reads the same days whatever is asked shows in place of
/// the period's button, by its path. A page that starts to read the period
/// asks for its button (`with_period`), which wins over this.
const FIXED_PERIODS: &[(&str, &str)] = &[
    ("/accounts", "Last 30 days"),
    ("/acquisition", "Last 90 days"),
    ("/audience/visitors", "Last 30 days"),
    ("/breakdown", "Last 30 days"),
    ("/churn", "Last 90 days"),
    ("/replays", "Last 28 days"),
    ("/retention", "Last 90 days"),
    ("/routes", "Last 28 days"),
];

/// What a page does with the period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Accepts {
    /// It reads the one picked.
    Period,
    /// It always reads the same days: a text, not a button.
    Fixed(&'static str),
    /// It has none, or says it itself.
    Nothing,
}

impl Accepts {
    fn of(path: &str, with_period: bool) -> Self {
        if with_period {
            return Self::Period;
        }
        FIXED_PERIODS
            .iter()
            .find(|(p, _)| *p == path)
            .map_or(Self::Nothing, |(_, text)| Self::Fixed(text))
    }
}

/// A page's own path and query (`/breakdown?by=role`): a GET form drops
/// the query of its action, so the pairs ride along as hidden fields. The
/// pages put fixed, plain values there.
fn split_action(action: &str) -> (&str, Vec<(&str, &str)>) {
    match action.split_once('?') {
        Some((path, q)) => (
            path,
            q.split('&')
                .filter(|kv| !kv.is_empty())
                .map(|kv| kv.split_once('=').unwrap_or((kv, "")))
                .collect(),
        ),
        None => (action, Vec::new()),
    }
}

/// The page's query and every current filter but `own`, as the
/// `(name, value)` pairs of the URL (D-060: the window too), so applying
/// one filter keeps the others.
pub(crate) fn kept_filters(f: &Filters, own: Ctx, page: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = page
        .iter()
        .map(|&(k, val)| (k.to_owned(), val.to_owned()))
        .collect();
    if !own.sets(Ctx::Env) {
        v.push(("env".into(), f.environment.clone()));
    }
    if let Some(r) = f.role.as_ref().filter(|_| !own.sets(Ctx::Role)) {
        v.push(("role".into(), r.clone()));
    }
    if let Some(r) = f.release.as_ref().filter(|_| !own.sets(Ctx::Release)) {
        v.push(("release".into(), r.clone()));
    }
    if f.internal && !own.sets(Ctx::Team) {
        v.push(("internal".into(), "1".into()));
    }
    if !own.sets(Ctx::Period) {
        v.extend(window_pairs(&f.window));
    }
    v
}

/// A window as the pairs of the URL; none for the default one.
fn window_pairs(w: &Window) -> Vec<(String, String)> {
    match w {
        Window::Since { release } => vec![("since".into(), release.clone())],
        Window::Range { from, to } => vec![
            ("from".into(), from.to_string()),
            ("to".into(), to.to_string()),
        ],
        w => w
            .in_query()
            .map(|name| ("window".into(), name.into()))
            .into_iter()
            .collect(),
    }
}

/// The address `to` with these pairs as its query.
fn href(to: &str, pairs: &[(String, String)]) -> String {
    let query: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", url_enc(k), url_enc(v)))
        .collect();
    format!("{to}?{}", query.join("&"))
}

/// The address `to` with every filter in use, the period too, and the page's
/// own query.
pub(crate) fn kept_href(to: &str, f: &Filters, page: &[(&str, &str)]) -> String {
    let mut pairs = vec![("env".to_owned(), f.environment.clone())];
    pairs.extend(kept_filters(f, Ctx::Env, page));
    href(to, &pairs)
}

fn hidden_fields(pairs: &[(String, String)]) -> Markup {
    html! { @for (k, v) in pairs { input type="hidden" name=(k) value=(v); } }
}

/// One button and its popover (#542). The ids pair them for the anchor
/// positioning in CSS (`#ctx-env-btn` anchors `#ctx-env`).
fn pop(id: &str, title: &str, label: Markup, body: Markup) -> Markup {
    html! {
        button.chip type="button" id={ "ctx-" (id) "-btn" } popovertarget={ "ctx-" (id) } aria-haspopup="dialog" {
            span.sr-only { (title) ": " } (label) (icon("chev"))
        }
        div.pop popover="auto" id={ "ctx-" (id) } role="dialog" aria-labelledby={ "ctx-" (id) "-btn" } { (body) }
    }
}

/// The foot of a popover's form.
fn apply(note: &str) -> Markup {
    html! { div.pop-foot { span { (note) } button.primary.sm type="submit" { "Apply" } } }
}

/// `known`, and the value in use when it is not among them: the board
/// knows the roles of its period and its newest releases only. Without it
/// a field would fall back on its first value, and Apply would drop the
/// filter without a word.
fn with_current<'a>(
    known: impl Iterator<Item = &'a str>,
    current: Option<&'a str>,
) -> Vec<&'a str> {
    let mut all: Vec<&str> = known.collect();
    let missing = current.filter(|c| !all.contains(c));
    all.extend(missing);
    all
}

/// The options of a filter's `select`, the value in use selected.
fn filter_options<'a>(known: impl Iterator<Item = &'a str>, current: Option<&'a str>) -> Markup {
    html! {
        @for v in with_current(known, current) {
            option value=(v) selected[current == Some(v)] { (v) }
        }
    }
}

/// The filter bar (#542, #1298): the environment, the period when the page
/// reads one, "Filters", and each filter in use as a word that removes it.
/// `action` is the page's path after `/p/{project}`, with its own query if it
/// has one. Nothing on a share link.
pub(crate) fn context_bar(
    project: &str,
    b: &Board,
    f: &Filters,
    action: &str,
    with_period: bool,
) -> Markup {
    let (path, page) = split_action(action);
    context_bar_kept(project, b, f, path, &page, with_period)
}

/// [`context_bar`] for a page whose own filters are free text (Events,
/// #589): `page` holds them as raw `(name, value)` pairs, carried by every
/// form and link of the bar, so applying one keeps them.
pub(crate) fn context_bar_kept(
    project: &str,
    b: &Board,
    f: &Filters,
    path: &str,
    page: &[(&str, &str)],
    with_period: bool,
) -> Markup {
    if shared() {
        return html! {};
    }
    let bar = Bar {
        project,
        b,
        f,
        to: &format!("/p/{project}{path}"),
        page,
        accepts: Accepts::of(path, with_period),
    };
    html! {
        div.context role="group" aria-label="Filters" {
            (bar.environment())
            @match bar.accepts {
                Accepts::Period => { (bar.period()) }
                Accepts::Fixed(text) => { span.fixed-period { span.sr-only { "Period: " } (text) } }
                Accepts::Nothing => {}
            }
            (bar.more())
            (bar.words())
        }
        (bar.sheet())
    }
}

/// The environment alone, for a page that loads again by itself every few
/// seconds (Live) and so reads no list of roles or releases. The filters in
/// use still show, each with its way out. Nothing on a share link.
pub(crate) fn environment_bar(
    project: &str,
    b: &Board,
    f: &Filters,
    path: &str,
    page: &[(&str, &str)],
) -> Markup {
    if shared() {
        return html! {};
    }
    let bar = Bar {
        project,
        b,
        f,
        to: &format!("/p/{project}{path}"),
        page,
        accepts: Accepts::Nothing,
    };
    html! {
        div.context.env-only role="group" aria-label="Filters" { (bar.environment()) (bar.words()) }
    }
}

/// What the parts of one bar read.
struct Bar<'a> {
    project: &'a str,
    b: &'a Board,
    f: &'a Filters,
    /// The page's path, `/p/{project}` included.
    to: &'a str,
    /// The page's own query.
    page: &'a [(&'a str, &'a str)],
    accepts: Accepts,
}

/// "Since 2026-12-24" with its day as people say it; none for another label.
fn since_day(label: &str) -> Option<String> {
    let day = label.strip_prefix("Since ")?;
    day.parse::<chrono::NaiveDate>().ok()?;
    Some(format!("Since {}", crate::page_head::days_read(day, day)))
}

impl Bar<'_> {
    fn kept(&self, own: Ctx) -> Vec<(String, String)> {
        kept_filters(self.f, own, self.page)
    }

    /// The project's environments, `production` always, and the one in use,
    /// or Apply would leave it ([`with_current`]).
    fn environments(&self) -> Vec<&str> {
        let mut envs: Vec<&str> = self.b.environments.iter().map(String::as_str).collect();
        if !envs.contains(&"production") {
            envs.insert(0, "production");
        }
        let current = self.f.environment.as_str();
        if !envs.contains(&current) {
            envs.push(current);
        }
        envs
    }

    fn environment(&self) -> Markup {
        let (b, f) = (self.b, self.f);
        let envs = self.environments();
        let hosts = b.unclassified_hosts;
        let hosts = (hosts > 0 && envs.contains(&"unknown"))
            .then(|| format!("{hosts} host{}", if hosts > 1 { "s" } else { "" }));
        pop(
            "env",
            "Environment",
            html! { (f.environment) },
            html! {
                form method="get" action=(self.to) aria-label="Environment" data-autosubmit {
                    label.field { "Environment"
                        select name="env" {
                            @for e in &envs {
                                option value=(e) selected[*e == f.environment] {
                                    (e)
                                    @if let Some(n) = hosts.as_ref().filter(|_| *e == "unknown") { " (" (n) " to classify)" }
                                }
                            }
                        }
                    }
                    // `unknown` is not an environment to pick like the others
                    // (#802): it leads to the classification of its hosts.
                    @if let Some(n) = &hosts {
                        p.small { a href={ "/p/" (self.project) "/settings/environments#environments" } { "Classify the " (n) " stored as unknown" } }
                    }
                    (hidden_fields(&self.kept(Ctx::Env)))
                    (apply(""))
                }
            },
        )
    }

    /// The period (#513, D-060, #542): links for the last days and for a
    /// release, and a form for two dates, so the address can be shared.
    fn period(&self) -> Markup {
        let (b, f) = (self.b, self.f);
        let days = |d: i64| {
            if d == 1 {
                "1 day".to_owned()
            } else {
                format!("{d} days")
            }
        };
        let (label, length) = match (&f.window, &b.window) {
            (Window::Range { from, to }, w) => {
                (format!("{from} – {to}"), w.as_ref().map(|w| days(w.days)))
            }
            (_, Some(w)) => match &w.release {
                Some(r) => (format!("Since {r}"), Some(days(w.days))),
                // Data younger than the period: "Since 24 December".
                None => (since_day(&w.label).unwrap_or_else(|| w.label.clone()), None),
            },
            (Window::Since { release }, None) => (format!("Since {release}"), None),
            (Window::Whole { days }, None) => (format!("Last {days} days"), None),
            _ => ("Last 7 days".to_owned(), None),
        };
        let compared = b
            .window
            .as_ref()
            .filter(|w| w.previous.is_some())
            .map(|w| format!("Compared with the {} before", days(w.days)))
            .unwrap_or_default();
        pop(
            "period",
            "Period",
            html! { (label) @if let Some(l) = &length { " " span { "· " (l) } } },
            html! {
                (self.period_links())
                form method="get" action=(self.to) aria-label="Period" {
                    (self.dates(true))
                    (hidden_fields(&self.kept(Ctx::Period)))
                    (apply(&compared))
                }
            },
        )
    }

    /// The periods one tap picks: links, so there is nothing to apply.
    fn period_links(&self) -> Markup {
        let (b, f) = (self.b, self.f);
        // The environment's releases (`releases.list`), or the board's latest
        // ones when the window was not resolved (a board filtered on a release).
        let known: Vec<&str> = match b.window.as_ref().filter(|w| !w.releases.is_empty()) {
            Some(w) => w.releases.iter().map(String::as_str).collect(),
            None => b
                .newest_releases
                .iter()
                .map(|r| r.release.as_str())
                .collect(),
        };
        let since = match &f.window {
            Window::Since { release } => Some(release.as_str()),
            _ => None,
        };
        let releases = with_current(known.into_iter(), since);
        let link = |w: &Window, label: &str| {
            let mut pairs = self.kept(Ctx::Period);
            pairs.extend(window_pairs(w));
            html! {
                li { a href=(href(self.to, &pairs)) aria-current=[(*w == f.window).then_some("true")] { (label) } }
            }
        };
        html! {
            ul.period-links {
                (link(&Window::DEFAULT_PAGE, "Last 28 days"))
                (link(&Window::Whole { days: 7 }, "Last 7 days"))
                // The periods of whole days end yesterday.
                @if let Some(d) = crate::events::today_in(&f.tz) { (link(&Window::Range { from: d, to: d }, "Today")) }
                @for r in releases {
                    (link(&Window::Since { release: r.to_owned() }, &format!("Since {r}")))
                }
            }
        }
    }

    /// The two dates. With `alone`, the form holds nothing else: a first day
    /// is needed, and the format hint gets the id the date fields point at;
    /// the phone sheet (#801) points at that one, so the id stays unique.
    fn dates(&self, alone: bool) -> Markup {
        let (from, to) = match &self.f.window {
            Window::Range { from, to } => (Some(from.to_string()), Some(to.to_string())),
            _ => (None, None),
        };
        html! {
            h3 { "Or two dates" }
            div.range {
                // The browser shows a date field in its own locale; the hint
                // gives the format the rest of the UI prints (#557).
                label.field { "From" input type="date" name="from" value=[from] required[alone] aria-describedby="period-date-format"; }
                label.field { "To" input type="date" name="to" value=[to] aria-describedby="period-date-format"; }
            }
            p.muted.small id=[alone.then_some("period-date-format")] { "Dates as YYYY-MM-DD" }
            p.muted.small { "At most 400 days. An empty end is today." }
        }
    }

    /// The fields of "Filters".
    fn more_fields(&self) -> Markup {
        let (b, f) = (self.b, self.f);
        html! {
            label.field { "Role"
                select name="role" {
                    option value="" { "All roles" }
                    (filter_options(b.roles.iter().filter_map(|r| r.role.as_deref()), f.role.as_deref()))
                }
            }
            label.field { "Release"
                select name="release" {
                    option value="" { "All releases" }
                    (filter_options(b.newest_releases.iter().map(|r| r.release.as_str()), f.release.as_deref()))
                }
            }
            label.field { "Team"
                select name="internal" {
                    option value="" selected[!f.internal] { "Team excluded" }
                    option value="1" selected[f.internal] { "Team included" }
                }
            }
        }
    }

    /// The filters in use beside the environment and the period: the part
    /// each one sets, what a reader hears, and its word.
    fn active(&self) -> Vec<(Ctx, &'static str, &str)> {
        let f = self.f;
        let mut on = Vec::new();
        if let Some(r) = &f.role {
            on.push((Ctx::Role, "Remove the role ", r.as_str()));
        }
        if let Some(r) = &f.release {
            on.push((Ctx::Release, "Remove the release ", r.as_str()));
        }
        if f.internal {
            on.push((Ctx::Team, "Remove the filter ", "Team included"));
        }
        on
    }

    /// The role, the release and the team, in one form with one *Apply*.
    fn more(&self) -> Markup {
        let on = self.active().len();
        pop(
            "filters",
            "Role, release and team",
            html! { (icon("funnel")) "Filters" @if on > 0 { " · " (on) } },
            html! {
                form method="get" action=(self.to) aria-label="Role, release and team" {
                    (self.more_fields())
                    (hidden_fields(&self.kept(Ctx::More)))
                    (apply(""))
                }
            },
        )
    }

    /// Each filter in use as a word beside the bar, so nobody reads a
    /// filtered page as the whole; a tap removes it and keeps the others.
    fn words(&self) -> Markup {
        html! {
            @for (own, remove, word) in self.active() {
                a.chip.word href=(href(self.to, &self.kept(own))) {
                    span.sr-only { (remove) } (word) (icon("close"))
                }
            }
        }
    }

    /// The filters on a phone (#801): the bar shows the environment and one
    /// "Filters" button (with how many differ from the defaults) opening a
    /// sheet from the bottom, with every filter and one Apply that stays in
    /// sight. A native popover, no script. Hidden on wider screens.
    fn sheet(&self) -> Markup {
        let f = self.f;
        let with_period = self.accepts == Accepts::Period;
        let windowed = with_period && !window_pairs(&f.window).is_empty();
        let changed = self.active().len()
            + usize::from(f.environment != "production")
            + usize::from(windowed);
        // The page's own query, and the window, unless it is two dates that
        // the form shows.
        let mut keep: Vec<(String, String)> = self
            .page
            .iter()
            .map(|&(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        if !(with_period && matches!(f.window, Window::Range { .. })) {
            keep.extend(window_pairs(&f.window));
        }
        html! {
            button.env-badge type="button" popovertarget="ctx-sheet" aria-haspopup="dialog" { span.sr-only { "Environment: " } span { (f.environment) } (icon("chev")) }
            button.filters-btn type="button" popovertarget="ctx-sheet" aria-haspopup="dialog" {
                (icon("funnel")) "Filters" @if changed > 0 { " · " (changed) }
            }
            div.sheet #ctx-sheet popover role="dialog" aria-labelledby="ctx-sheet-title" {
                h3 #ctx-sheet-title { "Filters" }
                @match self.accepts {
                    Accepts::Period => { h3 { "Period" } (self.period_links()) }
                    Accepts::Fixed(text) => { p.muted { "Period: " (text) } }
                    Accepts::Nothing => {}
                }
                form method="get" action=(self.to) aria-label="Filters" {
                    @if with_period { (self.dates(false)) }
                    label.field { "Environment"
                        select name="env" {
                            @for e in self.environments() { option value=(e) selected[e == f.environment] { (e) } }
                        }
                    }
                    (self.more_fields())
                    (hidden_fields(&keep))
                    div.pop-foot {
                        button.btn.ghost.sm type="button" popovertarget="ctx-sheet" popovertargetaction="hide" { "Cancel" }
                        button.primary.sm type="submit" { "Apply" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "filter_bar_tests.rs"]
mod tests;
