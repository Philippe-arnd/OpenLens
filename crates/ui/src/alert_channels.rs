//! Alert channels (#800): the card of a project's *Alerts* tab (its own
//! channels and the instance's it inherits) and the instance's page
//! (Settings → Alerts: its channels and every project's own). Targets are
//! always masked; each channel has its test, its edit, its removal and
//! its delivery log, with no script (forms and `details`).

use openlens_engine::commands::alert_channels::{
    ChannelView, FLAG_AFTER, FORMATS, Listing, Routing,
};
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
    /// The projects (id, name) an instance channel's routing may be
    /// limited to; empty on a project's card.
    pub projects: &'a [(String, String)],
    /// A failed add (#1028 B2): its dialog comes back open with them.
    pub failed: Option<&'a ChannelAddFailed>,
}

/// A failed *Add a channel*: the errors, on the fields `channel-target`,
/// `channel-label`, `channel-format`, `channel-key`, `channel-chat` and
/// `channel-headers` (or the whole form), and what was typed
/// (`channel-label`, `channel-format`, `channel-chat`, the header names as
/// `channel-headers`, and the routing). Never the target, the key or a
/// header value: they are secrets, stored then never shown again, so they
/// are typed again.
#[derive(Debug, Clone, Default)]
pub struct ChannelAddFailed {
    /// The errors and the values kept.
    pub errors: FormErrors,
    /// The routing picked.
    pub routing: Routing,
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

/// A format's name, as people know the service.
fn format_name(f: &str) -> &str {
    match f {
        "slack" => "Slack",
        "discord" => "Discord",
        "teams" => "Microsoft Teams (Workflows)",
        "google_chat" => "Google Chat",
        "mattermost" => "Mattermost or Rocket.Chat",
        "telegram" => "Telegram",
        "ntfy" => "ntfy",
        "generic" => "JSON (OpenLens body, signed with a key)",
        "pagerduty" => "PagerDuty (Events v2)",
        "opsgenie" => "Opsgenie",
        other => other,
    }
}

/// The format choice; `current` is selected (none: detected).
fn format_select(current: Option<&str>) -> Markup {
    format_field(current, None, &FormErrors::new())
}

/// [`format_select`], with the element `id` its errors are tied to (the
/// add form's, #1028 B2).
fn format_field(current: Option<&str>, id: Option<&str>, e: &FormErrors) -> Markup {
    let id = id.unwrap_or_default();
    html! {
        label.field { "Format" (e.message(id))
            select id=[(!id.is_empty()).then_some(id)] name="format" aria-invalid=[e.invalid(id)] aria-describedby=[e.described_by(id)] {
                option value="" selected[current.is_none()] { "Detected from the address" }
                @for f in FORMATS {
                    option value=(f) selected[current == Some(f)] { (format_name(f)) }
                }
            }
        }
    }
}

/// The format, and what is set besides the target (never its value).
fn delivery(c: &ChannelView) -> Markup {
    let d = &c.delivery;
    html! {
        span.small { (format_name(&d.format)) }
        @if d.detected { span.small.muted { " (detected)" } }
        @if let Some(chat) = &d.chat_id { br; span.small.muted { "chat " (chat) } }
        @if d.key_set { br; span.small.muted { "key set" } }
        @if !d.headers.is_empty() { br; span.small.muted { "headers: " (d.headers.join(", ")) } }
        (crate::alert_routing::routing_summary(&d.routing))
    }
}

fn row(v: &ChannelsCard<'_>, c: &ChannelView) -> Markup {
    let base = format!("{}/{}", v.action, c.id);
    // A project changes its own channels; it tests the instance's too.
    let own = v.project.is_none() || !c.inherited;
    html! {
        tr {
            td {
                @if !c.label.is_empty() { (c.label) br; }
                (delivery(c))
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
                @if c.failed_in_a_row >= FLAG_AFTER {
                    br; span.tag.tone-bad { "Failing: " (c.failed_in_a_row) " messages in a row" }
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
                            label.field { "New target" input type="text" name="target" maxlength="500" placeholder="empty: keep it"; small { "The stored one is never shown again. On another server, give the key and headers again or remove them." } }
                            (format_select((!c.delivery.detected).then_some(c.delivery.format.as_str())))
                            label.field { "Telegram chat id" input type="text" name="chat_id" maxlength="65" value=[c.delivery.chat_id.as_deref()]; }
                            label.field { "New key" input type="password" name="key" maxlength="1000" autocomplete="off" placeholder="empty: keep it"; }
                            label { input type="checkbox" name="clear_key" value="1"; " Remove the key" }
                            label.field { "New headers" textarea name="headers" rows="2" maxlength="5200" placeholder="empty: keep them" {} }
                            label { input type="checkbox" name="clear_headers" value="1"; " Remove the headers" }
                            (crate::alert_routing::routing_fields(&c.delivery.routing, if c.project.is_none() { v.projects } else { &[][..] }))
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
        @let none = ChannelAddFailed::default();
        @let failed = v.failed.unwrap_or(&none);
        @let e = &failed.errors;
        (crate::components::action_dialog(
            &crate::components::ActionDialog {
                id: "add-channel",
                icon: "plus",
                label: "Add a channel",
                action: &v.action,
                submit: "Add the channel",
                note: html! { "The address, key and header values are stored, then never shown again. A person sets them: agents cannot. A failure with a 5xx or no answer is tried again twice within 5 minutes." },
                open: !e.is_empty(),
            },
            html! {
                div.form-grid {
                    label.field { "Webhook URL or ntfy topic" (e.message("channel-target"))
                        input #channel-target type="text" name="target" required maxlength="500" placeholder="https://hooks.slack.com/… or my-app-alerts"
                            aria-invalid=[e.invalid("channel-target")] aria-describedby=[e.described_by("channel-target")];
                        small { "Slack, Discord, Teams, Google Chat, Mattermost, any JSON webhook; https://api.telegram.org, https://events.pagerduty.com or https://api.opsgenie.com with their key; an ntfy topic on ntfy.sh, or an https:// topic URL on your own server." } }
                    label.field { "Label" (e.message("channel-label"))
                        input #channel-label type="text" name="label" maxlength="80" placeholder="what it is for" value=[e.value("channel-label", None)]
                            aria-invalid=[e.invalid("channel-label")] aria-describedby=[e.described_by("channel-label")];
                        small { "Optional." } }
                    (format_field(e.value("channel-format", None).filter(|f| !f.is_empty()), Some("channel-format"), e))
                }
                details open[["channel-key", "channel-chat", "channel-headers"].iter().any(|id| e.error(id).is_some())] {
                    summary { "Key, chat id and headers" }
                    div.form-grid {
                        label.field { "Key" (e.message("channel-key"))
                            input #channel-key type="password" name="key" maxlength="1000" autocomplete="off"
                                aria-invalid=[e.invalid("channel-key")] aria-describedby=[e.described_by("channel-key")];
                            small { "Telegram: the bot token. PagerDuty: the routing key. Opsgenie: the API key. ntfy: an access token, for a server that needs one. JSON: a signing key (16 characters or more) for the X-OpenLens-Signature header." } }
                        label.field { "Telegram chat id" (e.message("channel-chat"))
                            input #channel-chat type="text" name="chat_id" maxlength="65" placeholder="-1001234567890 or @channel" value=[e.value("channel-chat", None)]
                                aria-invalid=[e.invalid("channel-chat")] aria-describedby=[e.described_by("channel-chat")]; }
                        label.field { "Headers" (e.message("channel-headers"))
                            textarea #channel-headers name="headers" rows="2" maxlength="5200" placeholder="Authorization: Bearer …"
                                aria-invalid=[e.invalid("channel-headers")] aria-describedby=[e.described_by("channel-headers")] { (e.value("channel-headers", None).unwrap_or_default()) }
                            small { "One per line, Name: value; at most 5. For basic auth: Authorization: Basic followed by the base64 of user:password." } }
                    }
                }
                (crate::alert_routing::routing_fields(&failed.routing, v.projects))
            },
        ))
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

/// The notice after a channel test that failed: bad news, so the page
/// keeps it inline rather than as a toast that goes (#1028 B4).
pub const CHANNEL_TEST_FAILED: &str = "The test was not delivered: the channel's log says why.";

/// Settings → Alerts (#800): the instance's channels, which every project
/// inherits unless it replaced them, and every project's own.
/// `pending`: the channel whose removal dialog is open (#681).
/// `projects` (id, name): those an instance channel may be limited to.
/// `failed`: an add just refused, its dialog open (#1028 B2).
pub fn alert_channels_page(
    listing: &Listing,
    notice: Option<&str>,
    failed: Option<&ChannelAddFailed>,
    pending: Option<&Pending>,
    projects: &[(String, String)],
) -> Markup {
    let card = ChannelsCard {
        listing,
        action: "/settings/alerts/channels".into(),
        project: None,
        admin: true,
        pending,
        projects,
        failed,
    };
    layout(
        "Alert channels",
        None,
        html! {
            div.heading { div {
                h1 { "Alert channels" }
                p.muted { "Webhooks and ntfy topics set once for the instance: every project uses them, unless it replaced them with its own (its Alerts tab). Projects' own channels are listed too. What raises an alert stays each project's choice." }
            } }
            @if let Some(n) = notice {
                // A failed test is bad news: it stays in the page.
                @if n == CHANNEL_TEST_FAILED { p.notice role="status" { (n) } } @else { (flash(n)) }
            }
            @if let Some(f) = failed { (f.errors.summary()) }
            (alert_channels_card(&card))
        },
    )
}
