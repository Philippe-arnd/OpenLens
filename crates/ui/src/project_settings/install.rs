//! The *Install* tab: what arrives, how to connect an app, the capture key
//! (#1335).

use openlens_engine::commands::setup::{Arrivals, Arrived};

use super::*;
use crate::draw::Tone;
use crate::rows::{Choice, SettingRow, copy_text, danger_row, segmented, setting_row, state};
use crate::setting_line::{LinesOf, card_head, setting_lines};

/// How an app is connected: the choice of the *Connect an app* card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Via {
    /// A prompt for the coding agent.
    #[default]
    Agent,
    /// The script tag.
    Script,
    /// The npm package.
    Npm,
    /// A server SDK.
    Server,
}

impl Via {
    const ALL: [(Self, &'static str, &'static str); 4] = [
        (Self::Agent, "agent", "Your agent"),
        (Self::Script, "script", "Script tag"),
        (Self::Npm, "npm", "npm"),
        (Self::Server, "server", "Server"),
    ];

    /// The choice of `?via=`; the agent for anything else.
    #[must_use]
    pub fn parse(via: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|(_, slug, _)| Some(*slug) == via)
            .map_or(Self::Agent, |(v, ..)| v)
    }
}

/// How one kind stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Comes {
    /// Some arrived.
    Yes,
    /// None did, and an app that is wired sends some.
    Missing,
    /// None did, and that is no gap.
    No(&'static str),
}

/// One kind of what arrives.
struct Kind {
    label: &'static str,
    count: String,
    last: Option<i64>,
    comes: Comes,
    /// What to do when it is missing.
    todo: &'static str,
}

impl Kind {
    fn of(label: &'static str, a: Arrived, none: Comes, todo: &'static str) -> Self {
        Self {
            label,
            count: compact(a.count),
            last: a.last_at,
            comes: if a.count > 0 { Comes::Yes } else { none },
            todo,
        }
    }
}

fn kinds(a: &Arrivals) -> Vec<Kind> {
    use Comes::{Missing, No, Yes};
    // Nobody is named on purpose there (#1236, D-332): a 0 is no gap.
    let anonymous = a.anonymous.count > 0;
    let mut all = vec![
        Kind::of(
            "Pages opened",
            a.pages,
            Missing,
            "Add the script tag or the npm package to the app.",
        ),
        Kind::of(
            "Clicks",
            a.clicks,
            Missing,
            "They come with the script tag and the npm package, once somebody clicks.",
        ),
        Kind::of(
            "Errors in the browser",
            a.browser_errors,
            No("None in 24 hours"),
            "",
        ),
        Kind::of(
            "Server requests",
            a.server_requests,
            No("Not connected"),
            "",
        ),
    ];
    if anonymous {
        all.push(Kind::of(
            "Events of people signed in, measured anonymously",
            a.anonymous,
            Missing,
            "",
        ));
    }
    let people = [
        Kind::of(
            "Logins (identify)",
            a.logins,
            Missing,
            "Call identify(id, { role }) after the sign-in.",
        ),
        Kind::of(
            "Events with a role",
            a.with_role,
            Missing,
            "Pass the role of the user to identify.",
        ),
    ];
    all.extend(people.into_iter().filter(|k| !anonymous || k.comes == Yes));
    all.push(Kind::of(
        "Releases",
        a.releases,
        Missing,
        "Set data-release (or release) to the version of the app.",
    ));
    let version = a.map_version.is_some();
    let seen = a.features.as_ref();
    all.push(Kind {
        label: "Features seen",
        count: seen.map_or_else(|| "0".to_owned(), |f| format!("{} of {}", f.count, f.of)),
        last: seen.and_then(|f| f.last_at),
        comes: if seen.is_some_and(|f| f.count > 0) {
            Yes
        } else {
            Missing
        },
        todo: if version {
            "No event belongs to a feature of the map: check its routes and its success events."
        } else {
            "No feature map yet: push one with openlens-cli features push."
        },
    });
    all
}

/// What the card says first: that all of it comes, or what is missing.
fn sentence(a: &Arrivals, all: &[Kind]) -> String {
    if a.events.count == 0 && a.server_requests.count == 0 {
        return "Nothing arrived in the last 24 hours.".to_owned();
    }
    let missing: Vec<&str> = all
        .iter()
        .filter(|k| k.comes == Comes::Missing)
        .map(|k| k.label)
        .collect();
    if missing.is_empty() {
        "Everything arrives.".to_owned()
    } else {
        format!("Still missing: {}.", missing.join(", "))
    }
}

fn row<'a>(k: &'a Kind, tz: &str) -> SettingRow<'a> {
    let last = k
        .last
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map(|t| format!("The last one {}", crate::replay_story::when(t, tz)));
    let (value, note) = match k.comes {
        Comes::Yes => (state(&k.count, Tone::Better), ""),
        Comes::Missing => (state("None", Tone::Close), k.todo),
        Comes::No(words) => (state(words, Tone::Quiet), ""),
    };
    SettingRow {
        label: k.label,
        value,
        note,
        action: html! { @if let Some(last) = last { span.muted.small { (last) } } },
    }
}

fn arrives(p: &ProjectInfo<'_>, v: &SettingsView<'_>, page: &str) -> Markup {
    let again = html! { a.btn.sm href=(page) { "Check again" } };
    html! {
        section.card.wide #arrives aria-labelledby="arrives-h" {
            (card_head("arrives-h", "What arrives", Some(html! { "The last 24 hours, every environment together. " code { "openlens-cli verify" } " checks the same." }), again))
            @match &v.arrivals {
                None => p role="status" { "What arrives could not be read now. Check again in a moment." },
                Some(a) => {
                    @let all = kinds(a);
                    p { strong { (sentence(a, &all)) } }
                    dl.srows {
                        @for k in &all { (setting_row(None, &row(k, v.timezone))) }
                        (deploy_hook::line(p, v, page))
                    }
                }
            }
            // What arrives was not read; the deploy hook is another reading.
            @if v.arrivals.is_none() { dl.srows { (deploy_hook::line(p, v, page)) } }
        }
    }
}

fn connect(p: &ProjectInfo<'_>, v: &SettingsView<'_>, page: &str) -> Markup {
    let hrefs = Via::ALL.map(|(_, slug, _)| format!("{page}?via={slug}#connect"));
    let choices: Vec<Choice<'_>> = Via::ALL
        .iter()
        .zip(&hrefs)
        .map(|((via, _, label), href)| Choice {
            label,
            count: None,
            href,
            on: *via == v.via,
        })
        .collect();
    let (what, text) = match v.via {
        Via::Agent => (
            html! { "Paste this to your coding agent. It adds the code, writes the feature map and checks what arrives. It follows the " a href={ (v.host) "/agents.md" } { "guide for agents" } "." },
            format!(
                "Connect this app to OpenLens at {url}. Its project `{id}` ({name}) exists already, so do not create another one; its capture key is {key}. Follow {url}/agents.md, then check the wiring, and tell me what you could not do.",
                url = v.host,
                id = p.id,
                name = p.name,
                key = p.key
            ),
        ),
        Via::Script => (
            html! { "In the " code { "<head>" } " of every page." },
            format!(
                r#"<script src="{}/c.js" data-key="{}" defer></script>"#,
                v.host, p.key
            ),
        ),
        Via::Npm => (
            html! { "At the start of your app." },
            format!(
                "import {{ init }} from '@openlens-obs/web';\ninit({{ host: '{}', key: '{}' }});",
                v.host, p.key
            ),
        ),
        Via::Server => (
            html! { "For Node, Python, Go, Ruby and PHP. It adds the time and the errors of your server." },
            format!("OPENLENS_HOST={}\nOPENLENS_KEY={}", v.host, p.key),
        ),
    };
    html! {
        section.card.wide #connect aria-labelledby="connect-h" {
            (card_head("connect-h", "Connect an app", Some(html! { "The key is public: it can only send events. One click selects the whole text." }), html! {}))
            (segmented("How to connect", &choices))
            p { (what) }
            (copy_text("connect-text", "The text to copy", &text))
            (crate::copy_button::script())
            p.muted.small { "Key of this project: " code { (p.key) } }
        }
    }
}

/// The other services that OpenLens reads, a line for each.
fn others(p: &ProjectInfo<'_>, v: &SettingsView<'_>, page: &str) -> Markup {
    let of = LinesOf {
        page,
        open: v.edit,
        errors: &v.errors,
    };
    html! {
        @if let Some(g) = &v.github {
            section.card.wide #others aria-labelledby="others-h" {
                (card_head("others-h", "Other connections", None, html! {}))
                (setting_lines(of, &[github::line(p, g, &v.errors, &format!("/p/{}/tickets/target", url_enc(p.id)))]))
            }
        }
    }
}

/// *Install*: what arrives first, then how to connect an app, and the key.
pub(super) fn install(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    let page = format!("{base}/install");
    let lost = "The old key stops working at once. Every app needs the new one, and what is sent with the old one is refused.";
    html! {
        (arrives(p, v, &page))
        (connect(p, v, &page))
        (others(p, v, &page))
        (crate::board::moved::install(p.id, v.home))
        (deploy_hook::dialog(p, v, &page))
        @if v.admin {
            section.card.wide.danger aria-labelledby="key-h" {
                (card_head("key-h", "Danger zone", None, html! {}))
                (danger_row("Change the key", lost, html! {
                    a.btn.danger-btn href=(crate::detail::confirm_href(&page, Confirm::Rotate)) { "Change the key…" }
                }))
            }
            // Confirmed in the same dialog as every action with no way back
            // (#681): `?confirm=rotate`, then `rotate` typed.
            @if v.confirm == Some(Confirm::Rotate) && v.pending.is_none() {
                (crate::detail::word_dialog("Change the key?", html! { (lost) },
                    &format!("{base}/rotate-key"), Confirm::Rotate, "Change the key", &page))
            }
        }
    }
}
