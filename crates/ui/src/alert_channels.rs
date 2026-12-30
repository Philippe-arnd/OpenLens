//! Alert channels (#800): one list, on a project's *Alerts* tab (its own
//! channels and those of the administration it uses) and on the
//! administration's page (its channels, then every project's own). A line
//! opens in place on its test, its form, its messages and its removal, with
//! no script (forms and `details`). Targets are always masked.

use openlens_engine::commands::alert_channels::{
    ChannelView, FLAG_AFTER, FORMATS, Listing, Routing, Standing, last_message, rule_group,
    standing,
};
use openlens_engine::commands::alerts::email::{EmailState, LastEmail};
use openlens_engine::environments::split_incident_rule;
use openlens_meta::AlertDelivery;

use super::*;
use crate::alert_routing::{group_short, routing_fields, routing_words};
use crate::draw::Tone;
use crate::rows::{ListLine, line_title, list_line, state};
use crate::setting_line::{Line, LineForm, LinesOf, card_head, columns, setting_lines};

/// What the list needs.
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
    /// Every project (id, name): the names shown, and those an instance
    /// channel may be limited to. Empty on a project's card.
    pub projects: &'a [(String, String)],
    /// A refused form (#1028 B2): it comes back open with its errors.
    pub failed: Option<&'a ChannelAddFailed>,
    /// The channel whose line is open.
    pub open: Option<i64>,
    /// The reader's time zone.
    pub timezone: &'a str,
    /// The email line, on a project's card.
    pub email: Option<&'a EmailLine>,
    /// `?edit=`: `email` or `channels`, the line open on its form.
    pub edit: Option<&'a str>,
}

/// The alert emails of a project (#1420).
#[derive(Debug, Clone)]
pub struct EmailLine {
    /// They are switched on.
    pub on: bool,
    /// How the last one went.
    pub last: LastEmail,
    /// How many people receive them.
    pub people: usize,
    /// Their addresses, for an admin only.
    pub to: Option<Vec<String>>,
}

/// A refused form of a channel: the errors, on the fields
/// [`channel_field`] names (or the whole form), and what was typed (the
/// label, the format, the chat id, the header names and the routing). Never
/// the target, the key or a header value: they are secrets, stored then
/// never shown again, so they are typed again.
#[derive(Debug, Clone, Default)]
pub struct ChannelAddFailed {
    /// The channel edited; none for *Add a channel*.
    pub item: Option<i64>,
    /// The errors and the values kept.
    pub errors: FormErrors,
    /// The routing picked.
    pub routing: Routing,
}

/// The element id of a field (`target`, `label`, `format`, `key`, `chat` or
/// `headers`) in the form of the channel `item`, or in *Add a channel*.
#[must_use]
pub fn channel_field(item: Option<i64>, field: &str) -> String {
    match item {
        Some(id) => format!("channel-{id}-{field}"),
        None => format!("channel-{field}"),
    }
}

impl ChannelsCard<'_> {
    /// The page the card is on, where a dialog's Cancel goes back to.
    fn page(&self) -> String {
        match self.project {
            Some(p) => format!("/p/{p}/settings/alerts"),
            None => "/settings/alerts".to_owned(),
        }
    }

    /// The name of a project, or its id when it has no name here.
    fn name_of<'a>(&'a self, id: &'a str) -> &'a str {
        self.projects
            .iter()
            .find(|(p, _)| p == id)
            .map_or(id, |(_, name)| name)
    }

    /// The reader may change this channel here: a project changes its own.
    fn may_change(&self, c: &ChannelView) -> bool {
        self.admin && (self.project.is_none() || !c.inherited)
    }

    fn when(&self, at: i64) -> String {
        chrono::DateTime::from_timestamp(at, 0)
            .map_or_else(String::new, |t| crate::replay_story::when(t, self.timezone))
    }
}

/// Why a message was not taken, in words; any other code as it is.
fn refusal(d: &AlertDelivery) -> String {
    match d.status {
        Some(404 | 410) => "the address no longer exists".into(),
        Some(401 | 403) => "the key was refused".into(),
        Some(500..=599) => "the service did not work".into(),
        Some(s) => format!("HTTP {s}"),
        None => "no answer".into(),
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

/// What people call a channel: its label, else its service.
fn name(c: &ChannelView) -> &str {
    if c.label.is_empty() {
        format_name(&c.delivery.format)
    } else {
        &c.label
    }
}

/// Which projects use it, under its name.
fn used_by(v: &ChannelsCard<'_>, c: &ChannelView) -> String {
    let served = &c.delivery.routing.projects;
    match (v.project, &c.project) {
        (None, Some(p)) => v.name_of(p).to_owned(),
        (None, None) if served.is_empty() => "Every project".into(),
        (None, None) => {
            let names: Vec<&str> = served.iter().map(|p| v.name_of(p)).collect();
            names.join(", ")
        }
        (Some(_), _) if !c.inherited => "This project only".into(),
        (Some(_), _) if !c.active => "From the administration, not used here".into(),
        (Some(_), _) if served.is_empty() => {
            "From the administration, used by every project".into()
        }
        (Some(_), _) => "From the administration, used by some projects".into(),
    }
}

/// What a message was about: its rule, in words, and its environment.
fn subject(rule: &str) -> String {
    let (env, check) = split_incident_rule(rule).map_or((None, rule), |(e, c)| (Some(e), c));
    let what = match (check, rule_group(check)) {
        ("test", _) => "Test",
        (_, Some(group)) => group_short(group),
        (other, None) => other,
    };
    env.map_or_else(|| what.to_owned(), |e| format!("{what}, {e}"))
}

/// Its messages, newest first.
fn messages(v: &ChannelsCard<'_>, c: &ChannelView) -> Markup {
    html! {
        details {
            summary { "Messages sent (" (c.log.len()) ")" }
            @if c.log.is_empty() { p.small.muted { "Nothing sent yet." } }
            ul.small {
                @for d in &c.log {
                    li {
                        span.muted { (v.when(d.at)) } " · " (subject(&d.rule))
                        @if !d.project.is_empty() && v.project.is_none() { " · " (v.name_of(&d.project)) }
                        @if d.attempt > 1 { " · attempt " (d.attempt) }
                        " · "
                        @match &d.error {
                            None => "delivered",
                            Some(e) => { (refusal(d)) @if d.status.is_none() { ": " (e) } }
                        }
                        @if let Some(s) = d.status { " (" (s) ")" }
                        @if let Some(x) = &d.excerpt { br; code.small { (x) } }
                    }
                }
            }
        }
    }
}

/// The fields of a channel: `c` is the one edited, none for a new one.
fn fields(v: &ChannelsCard<'_>, c: Option<&ChannelView>, failed: &ChannelAddFailed) -> Markup {
    let e = &failed.errors;
    let id = |field: &str| channel_field(c.map(|c| c.id), field);
    let (target, label, format) = (id("target"), id("label"), id("format"));
    let (key, chat, headers) = (id("key"), id("chat"), id("headers"));
    let picked = c
        .filter(|c| !c.delivery.detected)
        .map(|c| c.delivery.format.as_str());
    let picked = e.value(&format, picked).filter(|f| !f.is_empty());
    let keep = c.is_some().then_some("empty: keep it");
    let routing = match c {
        Some(c) if e.is_empty() => &c.delivery.routing,
        _ => &failed.routing,
    };
    // Only a channel of the administration may be limited to projects.
    let projects = if c.is_none_or(|c| c.project.is_none()) {
        v.projects
    } else {
        &[]
    };
    html! {
        div.form-grid {
            label.field { @if c.is_some() { "New address" } @else { "Webhook URL or ntfy topic" } (e.message(&target))
                input id=(target) type="text" name="target" required[c.is_none()] maxlength="500" placeholder=(keep.unwrap_or("https://hooks.slack.com/… or my-app-alerts"))
                    aria-invalid=[e.invalid(&target)] aria-describedby=[e.described_by(&target)];
                small {
                    @if c.is_some() { "The stored one is never shown again. On another server, give the key and headers again or remove them." }
                    @else { "Slack, Discord, Teams, Google Chat, Mattermost, any JSON webhook; https://api.telegram.org, https://events.pagerduty.com or https://api.opsgenie.com with their key; an ntfy topic on ntfy.sh, or an https:// topic URL on your own server." }
                }
            }
            label.field { "Label" (e.message(&label))
                input id=(label) type="text" name="label" maxlength="80" placeholder="what it is for" value=[e.value(&label, c.map(|c| c.label.as_str()))]
                    aria-invalid=[e.invalid(&label)] aria-describedby=[e.described_by(&label)];
                small { "Optional." }
            }
            label.field { "Format" (e.message(&format))
                select id=(format) name="format" aria-invalid=[e.invalid(&format)] aria-describedby=[e.described_by(&format)] {
                    option value="" selected[picked.is_none()] { "Detected from the address" }
                    @for f in FORMATS { option value=(f) selected[picked == Some(f)] { (format_name(f)) } }
                }
            }
        }
        details open[[&key, &chat, &headers].iter().any(|id| e.error(id).is_some())] {
            summary { "Key, chat id and headers" }
            div.form-grid {
                label.field { "Key" (e.message(&key))
                    input id=(key) type="password" name="key" maxlength="1000" autocomplete="off" placeholder=[keep]
                        aria-invalid=[e.invalid(&key)] aria-describedby=[e.described_by(&key)];
                    small { "Telegram: the bot token. PagerDuty: the routing key. Opsgenie: the API key. ntfy: an access token, for a server that needs one. JSON: a signing key (16 characters or more) for the X-OpenLens-Signature header." }
                }
                label.field { "Telegram chat id" (e.message(&chat))
                    input id=(chat) type="text" name="chat_id" maxlength="65" placeholder="-1001234567890 or @channel" value=[e.value(&chat, c.and_then(|c| c.delivery.chat_id.as_deref()))]
                        aria-invalid=[e.invalid(&chat)] aria-describedby=[e.described_by(&chat)];
                }
                label.field { "Headers" (e.message(&headers))
                    textarea id=(headers) name="headers" rows="2" maxlength="5200" placeholder=(if c.is_some() { "empty: keep them" } else { "Authorization: Bearer …" })
                        aria-invalid=[e.invalid(&headers)] aria-describedby=[e.described_by(&headers)] { (e.value(&headers, None).unwrap_or_default()) }
                    small { "One per line, Name: value; at most 5. For basic auth: Authorization: Basic followed by the base64 of user:password." }
                }
            }
            @if c.is_some() {
                label.check { input type="checkbox" name="clear_key" value="1"; " Remove the key" }
                label.check { input type="checkbox" name="clear_headers" value="1"; " Remove the headers" }
            }
        }
        (routing_fields(routing, projects))
    }
}

/// What the open line says.
fn facts(v: &ChannelsCard<'_>, c: &ChannelView) -> Vec<(&'static str, Markup)> {
    let d = &c.delivery;
    let mut all = vec![
        ("Address", html! { code { (c.target) } }),
        (
            "Service",
            html! { (format_name(&d.format)) @if d.detected { span.muted { " (detected)" } } },
        ),
    ];
    if let Some(p) = c.project.as_deref().filter(|_| v.project.is_none()) {
        let link = html! { a href={ "/p/" (p) "/settings/alerts" } { (v.name_of(p)) } };
        all.push(("Project", link));
    }
    if let Some(chat) = &d.chat_id {
        all.push(("Chat", html! { (chat) }));
    }
    if d.key_set {
        all.push(("Key", html! { "Stored" }));
    }
    if !d.headers.is_empty() {
        all.push(("Headers", html! { (d.headers.join(", ")) }));
    }
    if c.failed_in_a_row >= FLAG_AFTER {
        all.push((
            "Failed",
            html! { "The last " (c.failed_in_a_row) " messages, one after the other" },
        ));
    }
    all
}

/// One channel, a line that opens in place.
fn line(v: &ChannelsCard<'_>, c: &ChannelView) -> Markup {
    let base = format!("{}/{}", v.action, c.id);
    let (own, id) = (v.may_change(c), format!("channel-{}", c.id));
    let failed = v.failed.filter(|f| f.item == Some(c.id));
    let last = last_message(&c.log);
    let (words, tone) = match standing(&c.log, chrono::Utc::now().timestamp()) {
        Standing::Unused => ("Not used yet", Tone::Quiet),
        Standing::Works => ("Works", Tone::Better),
        Standing::Trying => ("Trying again", Tone::Close),
        Standing::Failed => ("Failed", Tone::Worse),
    };
    let none = ChannelAddFailed::default();
    list_line(&ListLine {
        id: Some(&id),
        cells: html! {
            (line_title(name(c), &used_by(v, c)))
            span { (routing_words(&c.delivery.routing)) }
            span.muted.small { @if let Some(d) = last { span.sr-only { "Last message: " } (v.when(d.at)) } }
            (state(words, tone))
        },
        facts: facts(v, c),
        actions: html! {
            @if v.admin && (own || c.active) {
                form.inline method="post" action={ (base) "/test" } { button.btn.sm type="submit" { "Send a test" } }
            }
            @if own {
                a.btn.sm href={ (crate::detail::confirm_item_href(&v.page(), Confirm::Remove, &c.id.to_string())) "#channels" } { "Remove…" }
            } @else if v.admin {
                a.btn.sm.ghost href={ "/settings/alerts?item=" (c.id) "#" (id) } { "Change it in Administration" }
            }
            @if own {
                details open[failed.is_some()] {
                    summary { "Edit" }
                    form method="post" action={ (base) "/edit" } {
                        (fields(v, Some(c), failed.unwrap_or(&none)))
                        div { button.btn.primary type="submit" { "Save" } }
                    }
                }
            }
            (messages(v, c))
        },
        open: v.open == Some(c.id) || failed.is_some(),
    })
}

/// The heads of the list.
const HEADS: [&str; 4] = ["Where", "What goes there", "Last message", "State"];

/// The channels of a list, under their heads.
fn lines(v: &ChannelsCard<'_>, channels: &[&ChannelView]) -> Markup {
    columns(
        "chans",
        &HEADS,
        html! { @for c in channels { (line(v, c)) } },
    )
}

/// One sentence for each channel in use that refused its last message.
fn refused(v: &ChannelsCard<'_>) -> Markup {
    let now = chrono::Utc::now().timestamp();
    let bad = v
        .listing
        .channels
        .iter()
        .filter(|c| c.active && standing(&c.log, now) == Standing::Failed)
        .filter_map(|c| Some((c, last_message(&c.log)?)));
    html! {
        @for (c, d) in bad {
            p.said.tone-worse {
                (icon("circle-alert"))
                span {
                    strong { (name(c)) }
                    @if d.status.is_some() { " refused the last message: " } @else { " did not take the last message: " }
                    (refusal(d)) "."
                }
            }
        }
    }
}

/// *Add a channel*.
fn add(v: &ChannelsCard<'_>) -> Markup {
    let none = ChannelAddFailed::default();
    let failed = v.failed.filter(|f| f.item.is_none()).unwrap_or(&none);
    crate::components::action_dialog(
        &crate::components::ActionDialog {
            id: "add-channel",
            icon: "plus",
            label: "Add a channel",
            action: &v.action,
            submit: "Add the channel",
            note: html! { "The address, key and header values are stored, then never shown again. A person sets them: agents cannot. A failure with a 5xx or no answer is tried again twice within 5 minutes." },
            open: !failed.errors.is_empty(),
        },
        fields(v, None, failed),
    )
}

/// The email line of a project: its switch and who receives it.
fn email(v: &ChannelsCard<'_>, project: &str, e: &EmailLine) -> Markup {
    let (words, tone) = match (e.last.state, e.on) {
        (EmailState::NotSetUp, _) => ("Not set up", Tone::Quiet),
        (_, false) => ("Off", Tone::Quiet),
        (EmailState::None, _) => ("Not used yet", Tone::Quiet),
        (EmailState::Delivered, _) => ("Works", Tone::Better),
        (EmailState::Failed, _) => ("Failed", Tone::Worse),
    };
    let people = match e.people {
        0 => "Nobody receives it".to_owned(),
        1 => "To 1 person".to_owned(),
        n => format!("To {n} people"),
    };
    let mut facts = Vec::new();
    if let Some(to) = &e.to {
        facts.push((
            "Goes to",
            html! { @if to.is_empty() { "Nobody" } @else { (to.join(", ")) } },
        ));
    }
    let who = "The addresses of OPENLENS_ALERT_TO, else those of the digest, else the admins of the project.";
    facts.push(("Who", html! { (who) }));
    if let Some(why) = &e.last.error {
        facts.push(("Last error", html! { (why) }));
    }
    list_line(&ListLine {
        id: Some("channel-email"),
        cells: html! {
            (line_title("Email", &people))
            span { "Everything" }
            span.muted.small { @if let Some(at) = e.last.at { span.sr-only { "Last message: " } (v.when(at)) } }
            (state(words, tone))
        },
        facts,
        actions: html! {
            @if v.admin {
                (crate::project_settings::switch_button(&format!("/p/{project}/settings/alerts"), "email", "Alerts by email", e.on))
                span { @if e.on { "On" } @else { "Off" } }
            }
        },
        open: v.edit == Some("email"),
    })
}

/// Which channels a project uses: a line under the list.
fn inherit(v: &ChannelsCard<'_>, inherit: bool) -> Markup {
    let (page, action) = (v.page(), format!("{}/inherit", v.action));
    let form = v.admin.then(|| LineForm {
        action: &action,
        submit: "Save",
        more: html! {},
        fields: html! {
            fieldset.field {
                legend { "This project's alerts go to" }
                label.check { input type="radio" name="inherit" value="on" checked[inherit]; " Its own channels and those of the administration" }
                label.check { input type="radio" name="inherit" value="off" checked[!inherit]; " Only its own channels" }
            }
        },
    });
    let value = if inherit {
        "Its own and those of the administration"
    } else {
        "Only its own"
    };
    let of = LinesOf {
        page: &page,
        open: v.edit,
        errors: &FormErrors::new(),
    };
    setting_lines(
        of,
        &[Line {
            form,
            ..Line::shown("channels", "Channels used", html! { (value) })
        }],
    )
}

/// The dialog removing a channel this list may change (#681).
fn removal(v: &ChannelsCard<'_>) -> Markup {
    html! {
        @for c in v.listing.channels.iter().filter(|c| {
            v.may_change(c) && Pending::asks(v.pending, Confirm::Remove, &c.id.to_string())
        }) {
            (crate::detail::word_dialog(&format!("Remove the {} channel {}?", c.kind, c.target),
                html! { "Alerts stop going there. Its delivery log goes with it." },
                &format!("{}/{}/delete", v.action, c.id), Confirm::Remove, "Remove", &v.page()))
        }
    }
}

/// *Where alerts go*, on a project's *Alerts* tab.
pub fn alert_channels_card(v: &ChannelsCard<'_>) -> Markup {
    let project = v.project.unwrap_or_default();
    let test = format!("/p/{project}/settings/alerts/test");
    html! {
        section.card.wide #channels aria-labelledby="channels-h" {
            (card_head("channels-h", "Where alerts go", Some(html! { "A message when it starts, a message when it ends. The channels of the administration are set by an admin, for every project." }), html! {}))
            @if let Some(e) = v.email.filter(|e| e.on && e.last.state == EmailState::Failed) {
                p.said.tone-worse {
                    (icon("circle-alert"))
                    span { strong { "Email" } " did not take the last message" @if let Some(why) = &e.last.error { ": " (why) } }
                }
            }
            (refused(v))
            (columns("chans", &HEADS, html! {
                @if let Some(e) = v.email { (email(v, project, e)) }
                @for c in &v.listing.channels { (line(v, c)) }
            }))
            @if v.listing.channels.is_empty() { p.muted { "No webhook or ntfy channel yet." } }
            @if let Some(on) = v.listing.inherit { (inherit(v, on)) }
            @if v.admin {
                div.actions {
                    (add(v))
                    form.inline method="post" action=(test) { button.btn type="submit" { "Send a test" } }
                }
            }
        }
        (removal(v))
    }
}

/// The notice after a channel test that failed: bad news, so the page
/// keeps it inline rather than as a toast that goes (#1028 B4).
pub const CHANNEL_TEST_FAILED: &str = "The test was not delivered everywhere: see below.";

/// A notice of the channel forms.
pub(crate) fn channel_notice(n: &str) -> Markup {
    html! {
        // A failed test is bad news: it stays in the page.
        @if n == CHANNEL_TEST_FAILED { p.notice role="status" { (n) } } @else { (flash(n)) }
    }
}

/// Administration → Alerts (#800): the instance's channels, which every
/// project uses unless it replaced them, and every project's own.
pub fn alert_channels_page(v: &ChannelsCard<'_>, notice: Option<&str>) -> Markup {
    let (every, own): (Vec<&ChannelView>, Vec<&ChannelView>) =
        v.listing.channels.iter().partition(|c| c.project.is_none());
    layout(
        "Alert channels",
        None,
        html! {
            (crate::page_head::admin_head(html! { "Webhooks and ntfy topics that say when something is wrong. What raises an alert stays the choice of each project." }))
            @if let Some(n) = notice { (channel_notice(n)) }
            @if let Some(f) = v.failed { (f.errors.summary()) }
            (refused(v))
            section.card.wide #channels aria-labelledby="channels-h" {
                (card_head("channels-h", "Channels for every project", Some(html! { "Every project uses them, unless it replaced them with its own on its Alerts tab." }), html! {}))
                @if every.is_empty() { p.muted { "No channel yet. Add one, so that somebody hears about a problem." } } @else { (lines(v, &every)) }
                (add(v))
            }
            @if !own.is_empty() {
                section.card.wide aria-labelledby="own-h" {
                    (card_head("own-h", "Channels of one project", None, html! {}))
                    (lines(v, &own))
                }
            }
            (removal(v))
        },
    )
}

#[cfg(test)]
#[path = "alert_channels_tests.rs"]
mod tests;
