//! The *General* tab: the name, the address and the icon of the project, and
//! what some words count as (#1417).

use super::*;
use crate::setting_line::{Line, LineForm, LinesOf, card_head, setting_lines};

/// What the words of the pages stand for in a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountsAs {
    /// The version of the feature map; none when none was pushed.
    pub map: Option<i64>,
    /// Its features.
    pub features: usize,
    /// Its days without use before somebody has left; none when it does not
    /// say.
    pub left_after: Option<u32>,
    /// Some of its people are measured anonymously.
    pub anonymous: bool,
}

/// *General*: the setup steps while some are left, then the cards.
pub(super) fn general(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    let of = LinesOf {
        page: base,
        open: v.edit,
        errors: &v.errors,
    };
    html! {
        @if !v.setup.is_empty() && !setup_complete(&v.setup) {
            (setup_progress(&v.setup, Some(&format!("/p/{}/setup", url_enc(p.id)))))
        }
        // Links to `#project` land on the card, for admins and viewers.
        section.card.wide #project aria-labelledby="project-h" {
            (card_head("project-h", "Project", None, html! {}))
            (project(of, p, v))
        }
        section.card.wide #counts aria-labelledby="counts-h" {
            (card_head("counts-h", "What counts as", Some(html! { "These words mean the same on every page of this project." }), html! {}))
            @match &v.counts {
                Some(c) => (counts(of, p, v, c)),
                None => p.muted role="status" { "The feature map could not be read now. Reload the page in a moment." },
            }
        }
    }
}

fn project(of: LinesOf<'_>, p: &ProjectInfo<'_>, v: &SettingsView<'_>) -> Markup {
    let er = &v.errors;
    let form = |fields| {
        v.admin.then(|| LineForm {
            action: of.page,
            fields,
            submit: "Save",
            more: html! {},
        })
    };
    let name = form(html! {
        label.field { "Name" (er.message("project-name"))
            input #project-name type="text" name="name" value=[er.value("project-name", Some(p.name))] required maxlength="80"
                aria-invalid=[er.invalid("project-name")] aria-describedby=[er.described_by("project-name")]; }
    });
    let address = form(html! {
        label.field { "App address" (er.message("project-url"))
            input #project-url type="url" name="app_url" value=[er.value("project-url", v.app_url)]
                placeholder=(v.detected_url.unwrap_or("https://app.example.com")) maxlength="200"
                aria-invalid=[er.invalid("project-url")] aria-describedby=[er.described_by("project-url")];
            small { "The address of your app in production, as visitors type it. Empty: OpenLens finds it from the pages people open." }
        }
    });
    let (value, note) = match (v.app_url, v.detected_url) {
        (Some(u), _) => (html! { (u) }, ""),
        (None, Some(u)) => (
            html! { (u) },
            "Detected from the pages people open. Edit it to set it yourself.",
        ),
        (None, None) => (
            html! { span.muted { "Not known yet" } },
            "It is detected once somebody opens a page.",
        ),
    };
    let own_icon = crate::shell::has_icon(p.id);
    let icon_action = format!("{}/icon", of.page);
    setting_lines(
        of,
        &[
            Line {
                form: name,
                ..Line::shown("name", "Name", html! { (p.name) })
            },
            Line {
                note,
                form: address,
                ..Line::shown("address", "App address", value)
            },
            Line {
                note: "OpenLens takes it from the app address.",
                action: html! {
                    @if v.admin {
                        form method="post" action=(icon_action) { button.btn.ghost.sm type="submit" { "Fetch again" span.sr-only { ": the icon" } } }
                    }
                },
                ..Line::shown(
                    "icon",
                    "Icon",
                    html! {
                        span.icon-value {
                            (crate::shell::project_mark(p))
                            @if own_icon { "The icon of your app" } @else { "The first letter of the name: no icon was found" }
                        }
                    },
                )
            },
        ],
    )
}

/// Days without use, in words.
fn days(n: u32) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("No activity for {n} day{s}")
}

fn counts(of: LinesOf<'_>, p: &ProjectInfo<'_>, v: &SettingsView<'_>, c: &CountsAs) -> Markup {
    let er = &v.errors;
    let default = openlens_featuremap::DEFAULT_CHURN_DAYS;
    let after = c.left_after.unwrap_or(default);
    let left_note = format!(
        "Used by Churn and Retention.{}{}",
        match (c.left_after, c.map) {
            (Some(_), _) => "",
            (None, Some(_)) => " This is the default: your feature map does not say it.",
            (None, None) =>
                " This is the default. Your agent pushes a feature map first, then you can change it.",
        },
        if c.anonymous {
            " Only people measured in detail count: somebody measured anonymously has another id every day."
        } else {
            ""
        }
    );
    let action = format!("{}/left", of.page);
    let form = c.map.filter(|_| v.admin).map(|version| LineForm {
        action: &action,
        submit: "Save",
        more: html! {},
        fields: html! {
            input type="hidden" name="seen" value=(version);
            label.field { "Days without activity" (er.message("left-days"))
                input #left-days type="number" name="days" min="1" max="365" required value=(er.value("left-days", Some(&after.to_string())).unwrap_or_default())
                    aria-invalid=[er.invalid("left-days")] aria-describedby=[er.described_by("left-days")];
                small { "It is saved in the feature map, as " code { "churn_after_days" } ". Change it in the file of your repository too, or the next push puts the old value back." }
            }
        },
    });
    let pid = url_enc(p.id);
    let features = match (c.map, c.features) {
        (None, _) => html! { span.muted { "No feature map yet" } },
        (Some(_), 1) => html! { "1 feature" },
        (Some(_), n) => html! { (n) " features" },
    };
    setting_lines(
        of,
        &[
            Line {
                note: &left_note,
                form,
                ..Line::shown("left", "Left", html! { (days(after)) })
            },
            Line {
                note: "Your deploy tool can also say it.",
                action: html! { a.btn.ghost.sm href={ "/p/" (pid) "/releases" } { "Open" span.sr-only { ": Releases" } } },
                ..Line::shown(
                    "release",
                    "New release",
                    html! { "A version your app did not send before" },
                )
            },
            Line {
                note: "The feature map, a file that your agent keeps up to date.",
                action: html! { a.btn.ghost.sm href={ "/p/" (pid) "/map" } { "Open" span.sr-only { ": the feature map" } } },
                ..Line::shown("features", "Features", features)
            },
        ],
    )
}
