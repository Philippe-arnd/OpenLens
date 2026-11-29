//! Alert channels (#800): the card of a project's *Alerts* tab (its own
//! channels and the instance's it inherits) and the instance's page
//! (Settings → Alerts: its channels and every project's own). Targets are
//! always masked; each channel has its test, its edit, its removal and
//! its delivery log, with no script (forms and `details`).

use openlens_engine::commands::alert_channels::{ChannelView, Listing};
use openlens_meta::AlertDelivery;

use super::*;

/// What the card needs.
pub struct ChannelsCard<'a> {
    /// The channels and, for a project, whether it inherits.
    pub listing: &'a Listing,
    /// Where the forms post: `/p/<id>/settings/alerts/channels` or
    /// `/settings/alerts/channels`.
    pub action: String,
    /// The project of the card; none on the instance's page.
    pub project: Option<&'a str>,
    /// The viewer may change channels.
    pub admin: bool,
    /// `?confirm=remove&item=<id>`: the dialog removing that channel
    /// (#681).
    pub pending: Option<&'a Pending>,
}

impl ChannelsCard<'_> {
    /// The page the card is on, where a dialog's Cancel goes back to.
    fn page(&self) -> String {
        match self.project {
            Some(p) => format!("/p/{p}/settings/alerts"),
            None => "/settings/alerts".to_owned(),
        }
    }
}

fn when(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map_or_else(String::new, |d| d.format("%Y-%m-%d %H:%M UTC").to_string())
}

/// One attempt, in a few words: `200`, `HTTP 404`, the error.
fn outcome(d: &AlertDelivery) -> Markup {
    let ok = d.error.is_none();
    let what = match (&d.error, d.status) {
        (None, Some(s)) => format!("Delivered ({s})"),
        (None, None) => "Delivered".to_owned(),
        (Some(e), _) => e.clone(),
    };
    html! {
        span class={ "tag tone-" (if ok { "good" } else { "bad" }) } { (what) }
    }
}

fn log(c: &ChannelView) -> Markup {
    html! {
        details {
            summary { "Delivery log (" (c.log.len()) ")" }
            @if c.log.is_empty() { p.small.muted { "Nothing sent yet." } }
            ul.small {
                @for d in &c.log {
                    li {
                        span.muted { (when(d.at)) } " · " (d.rule)
                        @if !d.project.is_empty() { " · " (d.project) }
                        @if d.attempt > 1 { " · attempt " (d.attempt) }
                        " · " (outcome(d))
                        @if let Some(x) = &d.excerpt { br; code.small { (x) } }
                    }
                }
            }
        }
    }
}

fn row(v: &ChannelsCard<'_>, c: &ChannelView) -> Markup {
    let base = format!("{}/{}", v.action, c.id);
    // A project changes its own channels; it tests the instance's too.
    let own = v.project.is_none() || !c.inherited;
    html! {
        tr {
            td {
                @if c.label.is_empty() { span.muted { (c.kind) } } @else { (c.label) br; span.small.muted { (c.kind) } }
            }
            td.mono.small { (c.target) }
            td.small {
                @match (&c.project, v.project) {
                    (Some(p), None) => a href={ "/p/" (p) "/settings/alerts" } { (p) },
                    (None, None) => span.tag.tone-info { "Instance" },
                    (_, Some(_)) if c.inherited && c.active => span.tag.tone-info { "Inherited from the instance" },
                    (_, Some(_)) if c.inherited => span.muted { "Instance's, replaced here" },
                    _ => span { "This project" },
                }
            }
            td.small {
                @match c.log.first() {
                    Some(d) => { span.muted { (when(d.at)) } br; (outcome(d)) },
                    None => span.muted { "never" },
                }
                (log(c))
            }
            td {
                @if v.admin && (own || c.active) {
                    form.inline method="post" action={ (base) "/test" } { button.ghost type="submit" { "Test" } }
                }
                @if v.admin && own {
                    a.btn.ghost href={ (crate::detail::confirm_item_href(&v.page(), Confirm::Remove, &c.id.to_string())) "#channels" } { "Remove…" }
                    details {
                        summary { "Edit" }
                        form method="post" action={ (base) "/edit" } {
                            label.field { "Label" input type="text" name="label" value=(c.label) maxlength="80"; }
                            label.field { "New target" input type="text" name="target" maxlength="500" placeholder="empty: keep it"; small { "The stored one is never shown again." } }
                            button.btn type="submit" { "Save" }
                        }
                    }
                }
            }
        }
    }
}

/// The add form and the inheritance switch.
fn forms(v: &ChannelsCard<'_>) -> Markup {
    html! {
        @if let (Some(_), Some(inherit)) = (v.project, v.listing.inherit) {
            form.card.wide.form-card method="post" action={ (v.action) "/inherit" } aria-labelledby="inherit-h" {
                div.section-head { h2 #inherit-h { (icon("route")) "The instance's channels" } }
                fieldset.field {
                    legend { "This project's alerts go to" }
                    label { input type="radio" name="inherit" value="on" checked[inherit]; " Its own channels and the instance's (add to the instance's)" }
                    br;
                    label { input type="radio" name="inherit" value="off" checked[!inherit]; " Only its own channels (replace the instance's; with none, no webhook or ntfy)" }
                }
                (crate::project_settings::form_foot("Save", html! { "Instance channels are set in Settings → Alerts, by an admin." }))
            }
        }
        form.card.wide.form-card method="post" action=(v.action) aria-labelledby="channel-h" {
            div.section-head { h2 #channel-h { (icon("bolt")) "Add a channel" } }
            div.form-grid {
                label.field { "Webhook URL or ntfy topic" input type="text" name="target" required maxlength="500" placeholder="https://hooks.slack.com/… or my-app-alerts"; small { "Slack, Discord, Mattermost or any JSON webhook; an ntfy topic on ntfy.sh, or an https:// topic URL." } }
                label.field { "Label" input type="text" name="label" maxlength="80" placeholder="what it is for"; small { "Optional." } }
                label.field { "Kind"
                    select name="kind" {
                        option value="" { "Detected from the target" }
                        option value="webhook" { "Webhook" }
                        option value="ntfy" { "ntfy" }
                    }
                }
            }
            (crate::project_settings::form_foot("Add the channel", html! { "Stored, then only shown masked. A failure with a 5xx or no answer is tried again twice within 5 minutes." }))
        }
    }
}

/// The channels card: the table, then (for admins) the forms.
pub fn alert_channels_card(v: &ChannelsCard<'_>) -> Markup {
    let cols = [
        crate::tables::Col::Shown("Channel"),
        crate::tables::Col::Shown("Target"),
        crate::tables::Col::Shown(if v.project.is_some() { "From" } else { "Scope" }),
        crate::tables::Col::Shown("Last send"),
        crate::tables::Col::Hidden("Actions"),
    ];
    html! {
        (crate::tables::TableCard {
            label: "Alert channels",
            head: html! { h2 #channels { (icon("bolt")) "Alert channels" } },
            cols: &cols,
            body: html! {
                @if v.listing.channels.is_empty() { tr { td.muted colspan="5" { "No webhook or ntfy channel yet." } } }
                @for c in &v.listing.channels { (row(v, c)) }
            },
            foot: html! {},
        }
        .render())
        @if v.admin { (forms(v)) }
        // The dialog removing a channel this card may change (#681).
        @for c in v.listing.channels.iter().filter(|c| {
            v.admin
                && (v.project.is_none() || !c.inherited)
                && Pending::asks(v.pending, Confirm::Remove, &c.id.to_string())
        }) {
            (crate::detail::word_dialog(&format!("Remove the {} channel {}?", c.kind, c.target),
                html! { "Alerts stop going there. Its delivery log goes with it." },
                &format!("{}/{}/delete", v.action, c.id), Confirm::Remove, "Remove", &v.page()))
        }
    }
}

/// Settings → Alerts (#800): the instance's channels, which every project
/// inherits unless it replaced them, and every project's own.
/// `pending`: the channel whose removal dialog is open (#681).
pub fn alert_channels_page(
    listing: &Listing,
    notice: Option<&str>,
    error: Option<&str>,
    pending: Option<&Pending>,
) -> Markup {
    let card = ChannelsCard {
        listing,
        action: "/settings/alerts/channels".into(),
        project: None,
        admin: true,
        pending,
    };
    layout(
        "Alert channels",
        None,
        html! {
            div.heading { div {
                h1 { "Alert channels" }
                p.muted { "Webhooks and ntfy topics set once for the instance: every project uses them, unless it replaced them with its own (its Alerts tab). Projects' own channels are listed too. What raises an alert stays each project's choice." }
            } }
            @if let Some(n) = notice { p.notice role="status" { (n) } }
            @if let Some(e) = error { p.alert role="alert" { (e) } }
            (alert_channels_card(&card))
        },
    )
}
