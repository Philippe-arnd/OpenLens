//! The *Environments* tab of project settings (#410, #1422): the addresses
//! to sort, the environments with their check, and the rules. Every form
//! posts to the same handler, which runs the engine commands the API runs.

use super::*;
use crate::components::{ActionDialog, dialog_box};
use crate::draw::Tone;
use crate::rows::SettingRow;
use crate::setting_line::{card_head, columns};
use openlens_engine::environments::{
    ACTIVE_DAYS, AllowPreview, AllowReport, AllowStatus, Environments, HostRow, LOG, MAX_ALLOWED,
    MAX_RELABEL_DAYS, NOTIFY, RELABEL_DAYS, Relabelled,
};

/// A small form posting one action to the tab's handler.
fn action_form(base: &str, action: &str, fields: &[(&str, &str)], label: &str) -> Markup {
    let button = html! { button.ghost type="submit" { (label) } };
    posting(base, action, fields, button)
}

/// [`action_form`] with its own button.
fn posting(base: &str, action: &str, fields: &[(&str, &str)], button: Markup) -> Markup {
    html! {
        form.inline method="post" action={ (base) "/environments" } {
            input type="hidden" name="action" value=(action);
            @for (k, v) in fields { input type="hidden" name=(k) value=(v); }
            (button)
        }
    }
}

/// The usual environments, first in every environment picker (#799).
const USUAL: [&str; 4] = ["production", "staging", "preview", "development"];

/// What an environment picker offers.
struct EnvPick<'a> {
    /// The `select`'s name; the free field is `<name>_other`.
    name: &'a str,
    /// Its id, for the label.
    id: &'a str,
    label: &'a str,
    /// Offers `ignore` (rules and aliases).
    ignore: bool,
    /// Offers `production` (not for a check: production uses the app address).
    production: bool,
}

/// An environment picker (#799): the usual names, the custom ones this
/// project already uses, `ignore` when it applies, and *Other…* (value
/// `""`), which shows a free field. No script: CSS shows the field only
/// while *Other…* is picked (a browser without `:has` always shows it),
/// and the server reads it only then.
///
/// After a failed form (#683) the field carries its error, and the value
/// typed comes back: picked in the list, or in *Other…*'s field.
fn env_select(p: &EnvPick<'_>, e: &Environments, er: &crate::FormErrors, hint: Markup) -> Markup {
    let mut names: Vec<&str> = USUAL
        .into_iter()
        .filter(|n| p.production || *n != "production")
        .collect();
    let used = e
        .hosts
        .iter()
        .map(|h| h.environment.as_str())
        .chain(e.rules.iter().map(|r| r.env.as_str()))
        .chain(e.aliases.iter().map(|a| a.to.as_str()))
        .chain(e.monitors.iter().map(|m| m.env.as_str()))
        .chain(e.hidden.iter().map(String::as_str));
    for n in used {
        // `unknown`, `bot` and `agent` are set by OpenLens, never by a rule.
        if !names.contains(&n)
            && !["unknown", "bot", "agent", "ignore", "production", ""].contains(&n)
        {
            names.push(n);
        }
    }
    if p.ignore {
        names.push("ignore");
    }
    let kept = er.value(p.id, None).filter(|v| !v.is_empty());
    let other = kept.filter(|v| !names.contains(v));
    html! {
        div.field.env-pick {
            label for=(p.id) { (p.label) }
            (er.message(p.id))
            select id=(p.id) name=(p.name) aria-invalid=[er.invalid(p.id)] aria-describedby=[er.described_by(p.id)] {
                @for n in &names { option value=(n) selected[kept == Some(*n)] { (n) } }
                option value="" selected[other.is_some()] { "Other…" }
            }
            input.env-other type="text" name={ (p.name) "_other" } value=[other] maxlength="64" placeholder="Other name, like qa" aria-label={ (p.label) ", other name" };
            small { (hint) }
        }
    }
}

/// The usual names in a picker's hint.
fn ignore_hint() -> Markup {
    html! { code { "ignore" } " drops its events." }
}

/// "1 event", "1.2k events".
fn events(n: i64) -> String {
    match n {
        1 => "1 event".to_owned(),
        n => format!("{} events", compact(n)),
    }
}

/// The tab's content, from the settings page's view (#1422): the addresses
/// to sort, the environments, then the rules. The route takes an App
/// maintainer too (#1416).
pub(crate) fn tab(base: &str, v: &crate::SettingsView<'_>, e: &Environments) -> Markup {
    html! {
        @if !e.unclassified.is_empty() { (to_sort(base, v, e)) }
        (yours(base, v, e))
        (rules(base, v, e))
    }
}

/// Addresses to sort shown at first; the others are counted, with a link.
const TO_SORT: usize = 10;
/// The line that shows them all (`?edit=addresses`).
const ALL: &str = "addresses";

/// *Which one is it?*: the addresses stored as `unknown` that no rule sorts.
fn to_sort(base: &str, v: &crate::SettingsView<'_>, e: &Environments) -> Markup {
    let n = e.unclassified.len();
    let shown = if v.edit == Some(ALL) { n } else { TO_SORT };
    html! {
        section.card.wide #env-sort aria-labelledby="env-sort-h" {
            (card_head("env-sort-h", "Which one is it?", Some(html! { "They send events, and no rule says what they are. What was already sent moves too." }), html! {}))
            p.muted {
                @if n == 1 { strong { "1 address" } " is not sorted. " }
                @else { strong { (n) " addresses" } " are not sorted. " }
                "These events count nowhere until you choose."
            }
            @for (i, host) in e.unclassified.iter().take(shown).enumerate() {
                (one_to_sort(base, v, e, i, host))
            }
            @if n > shown {
                p { a href={ (base) "/environments?edit=" (ALL) "#env-sort" } { (n - shown) " more to sort" } }
            }
        }
    }
}

/// One address to sort, with one button for each usual answer.
fn one_to_sort(
    base: &str,
    v: &crate::SettingsView<'_>,
    e: &Environments,
    i: usize,
    host: &str,
) -> Markup {
    let seen: Vec<&HostRow> = e
        .hosts
        .iter()
        .filter(|h| h.host == host && h.environment == "unknown")
        .collect();
    let sent: i64 = seen.iter().map(|h| h.events).sum();
    let since = match seen.iter().min_by_key(|h| &h.first_seen) {
        Some(h) if !h.since_before => {
            format!(
                "since {}",
                crate::person_story::short_day(&h.first_seen, v.timezone)
            )
        }
        _ => format!("in the last {} days", e.days),
    };
    let action = format!("{base}/environments");
    let (other, ignore) = (format!("sort-other-{i}"), format!("sort-ignore-{i}"));
    let pick = format!("sort-env-{i}");
    let none = crate::FormErrors::new();
    let dialog = |id, icon, label, submit| ActionDialog {
        id,
        icon,
        label,
        action: &action,
        submit,
        note: html! {},
        open: false,
    };
    let to = |env: &str, label: &str| {
        let fields = [("host", host), ("env", env), ("relabel", "1")];
        let button = html! { button.btn type="submit" { (label) } };
        posting(base, "rule", &fields, button)
    };
    html! {
        div.env-sort {
            (crate::rows::line_title(host, &format!("{} {since}", events(sent))))
            @if v.wire {
                div.env-sort-acts role="group" aria-label={ "What " (host) " is" } {
                    (to("production", "production"))
                    (to("staging", "staging"))
                    button.btn.ghost type="button" popovertarget=(other) { "Other" }
                    button.btn.ghost type="button" popovertarget=(ignore) { "Ignore it" }
                }
                (dialog_box(&dialog(&other, "route", "Which one is it?", "Save"), html! {
                    input type="hidden" name="action" value="rule";
                    input type="hidden" name="host" value=(host);
                    input type="hidden" name="relabel" value="1";
                    p { strong { (host) } }
                    (env_select(&EnvPick { name: "env", id: &pick, label: "Environment", ignore: false, production: true }, e, &none, html! { "The events it already sent move there too." }))
                }, html! {}))
                (dialog_box(&dialog(&ignore, "route", "Ignore this address?", "Ignore it"), html! {
                    input type="hidden" name="action" value="rule";
                    input type="hidden" name="host" value=(host);
                    input type="hidden" name="env" value="ignore";
                    p { "OpenLens will drop the events that " strong { (host) } " sends from now on. What was received stays." }
                    p { "Remove its rule to receive its events again." }
                }, html! {}))
            }
        }
    }
}

/// An environment with what the page says of it.
struct Yours<'a> {
    name: &'a str,
    hosts: Vec<&'a HostRow>,
    events: i64,
    hidden: bool,
    level: Option<&'a str>,
}

/// The environments seen, hidden or checked: production first, then the one
/// that sends the most.
fn listed(e: &Environments) -> Vec<Yours<'_>> {
    let mut names: Vec<&str> = vec!["production"];
    let all = e
        .hosts
        .iter()
        .map(|h| h.environment.as_str())
        .chain(e.monitors.iter().map(|m| m.env.as_str()))
        .chain(e.hidden.iter().map(String::as_str));
    for n in all {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    let mut out: Vec<Yours<'_>> = names
        .into_iter()
        .map(|name| {
            let hosts: Vec<&HostRow> = e.hosts.iter().filter(|h| h.environment == name).collect();
            Yours {
                name,
                events: hosts.iter().map(|h| h.events).sum(),
                hosts,
                hidden: e.hidden.iter().any(|h| h == name),
                level: e
                    .monitors
                    .iter()
                    .find(|m| m.env == name)
                    .map(|m| m.level.as_str()),
            }
        })
        .collect();
    out.sort_by_key(|y| (y.name != "production", std::cmp::Reverse(y.events)));
    out
}

/// The state of an environment that is checked, in words.
fn checked(y: &Yours<'_>, v: &crate::SettingsView<'_>) -> Markup {
    let now = v.env_states.iter().find(|s| s.environment == y.name);
    let (words, tone) = match now.map(|s| s.state) {
        Some("operational") => ("Up", Tone::Better),
        Some("degraded") => ("Failing", Tone::Close),
        Some("down") => ("Down", Tone::Worse),
        Some("maintenance") => ("Maintenance", Tone::Quiet),
        _ if y.level.is_some() => ("No check yet", Tone::Quiet),
        _ => ("Not checked", Tone::Quiet),
    };
    crate::rows::state(words, tone)
}

/// Addresses written in the line of an environment; the others open.
const ADDRESSES: usize = 5;

fn addresses(y: &Yours<'_>) -> Markup {
    let named: Vec<&str> = y
        .hosts
        .iter()
        .map(|h| h.host.as_str())
        .filter(|h| !h.is_empty())
        .collect();
    let no_page = named.len() < y.hosts.len();
    html! {
        @for h in named.iter().take(ADDRESSES) { span.muted.small { (h) } }
        @if named.len() > ADDRESSES {
            details.small {
                summary { (named.len() - ADDRESSES) " more" }
                @for h in named.iter().skip(ADDRESSES) { div.muted { (h) } }
            }
        }
        @if no_page { span.muted.small { "Events without a page address" } }
    }
}

/// The ⋯ menu of an environment; production has none.
fn env_menu(base: &str, i: usize, y: &Yours<'_>) -> Markup {
    let env = [("env", y.name)];
    html! {
        @if y.name != "production" {
            (crate::page_parts::more_menu(&format!("env-more-{i}"), &format!("More for {}", y.name), html! {
                @if y.hidden { (action_form(base, "show", &env, "Show it in the filter")) }
                @else { (action_form(base, "hide", &env, "Hide it from the filter")) }
                @if y.level.is_some() { (action_form(base, "unmonitor", &env, "Stop checking it")) }
            }))
        }
    }
}

/// *Your environments*.
fn yours(base: &str, v: &crate::SettingsView<'_>, e: &Environments) -> Markup {
    let list = listed(e);
    let most = list.iter().map(|y| y.events).max().unwrap_or(0).max(1);
    let window = format!("Events in {} days", e.days);
    let heads = [
        "Environment",
        window.as_str(),
        "Checked every minute",
        "Alerts",
        "",
    ];
    html! {
        section.card.wide #environments aria-labelledby="environments-h" {
            (card_head("environments-h", "Your environments", Some(html! {
                "Every page shows production, unless you pick another one. OpenLens reads the environment of an event from the address of its page. What the app sets itself comes first, then your rules, then the usual names. "
                "A hidden environment keeps its events: it only leaves the filter. "
                "Production is checked at the app address. An environment that sends no alerts still has its incidents on Uptime."
            }), html! {}))
            (columns("envs", &heads, html! {
                @for (i, y) in list.iter().enumerate() {
                    div.lrow {
                        div.ll-title {
                            strong { (y.name) }
                            (addresses(y))
                            @if y.hidden { span.muted.small { "Hidden from the filter" } }
                            @if y.name == "unknown" && y.events > 0 { span.muted.small { "Not sorted: these events count nowhere" } }
                        }
                        span.env-events {
                            span.num { (compact(y.events)) span.sr-only { " events" } }
                            (crate::draw::thin_bar(crate::draw::ratio(y.events as f64, most as f64), Tone::Use))
                        }
                        (checked(y, v))
                        span {
                            span.muted.env-label { "Alerts: " }
                            @if y.name == "production" || y.level == Some(NOTIFY) { "All of them" }
                            @else if y.level.is_some() { "None sent" }
                            @else { "None" }
                        }
                        @if v.wire { (env_menu(base, i, y)) }
                    }
                }
            }))
            @if v.wire { (check_one_more(base, e)) }
            @if !e.hosts.is_empty() { (every_address(v, e)) }
        }
    }
}

/// *Check one more*.
fn check_one_more(base: &str, e: &Environments) -> Markup {
    let none = crate::FormErrors::new();
    crate::components::action_dialog(
        &ActionDialog {
            id: "add-check",
            icon: "plus",
            label: "Check one more",
            action: &format!("{base}/environments"),
            submit: "Save the check",
            note: html! { "Its incidents show on Uptime." },
            open: false,
        },
        html! {
            input type="hidden" name="action" value="monitor";
            div.form-grid {
                (env_select(&EnvPick { name: "env", id: "monitor-env", label: "Environment", ignore: false, production: false }, e, &none, html! { "Production is checked already, at the app address." }))
                label.field { "Address" input type="url" name="url" required maxlength="200" placeholder="https://staging.example.com"; small { "Checked every minute, on the same health path as production." } }
                fieldset.field {
                    legend { "Alerts" }
                    div.seg {
                        label { input type="radio" name="level" value=(LOG) checked; "None sent" }
                        label { input type="radio" name="level" value=(NOTIFY); "All of them" }
                    }
                }
            }
        },
    )
}

/// Each address, with when it last sent an event.
fn every_address(v: &crate::SettingsView<'_>, e: &Environments) -> Markup {
    html! {
        details {
            summary { "Every address" }
            div.table-scroll { table.plain {
                thead { tr { th { "Address" } th { "Environment" } (crate::glossary::th_num("Events")) th { "Last event" } } }
                tbody { @for h in &e.hosts {
                    tr {
                        td { @if h.host.is_empty() { span.muted { "No page address" } } @else { (h.host) } }
                        td { (h.environment) }
                        td.num { (compact(h.events)) }
                        td.small { (local_time(&h.last_seen, v.timezone, false)) }
                    }
                } }
            } }
        }
    }
}

/// *Rules*: the addresses and the names sent by the app, in one list, then
/// what the rules do to past events and to other addresses.
fn rules(base: &str, v: &crate::SettingsView<'_>, e: &Environments) -> Markup {
    let to = |env: &str| match env {
        "ignore" => html! { "Its events are dropped" },
        env => html! { (env) },
    };
    let hosts = e
        .rules
        .iter()
        .map(|r| (r.host.clone(), &r.env, "remove", ("host", r.host.as_str())));
    let names = e.aliases.iter().map(|a| {
        let said = format!("{}, sent by the app", a.from);
        (said, &a.to, "unalias", ("from", a.from.as_str()))
    });
    let all: Vec<_> = hosts.chain(names).collect();
    let rows: Vec<SettingRow<'_>> = all
        .iter()
        .map(|(label, env, action, field)| SettingRow {
            label,
            value: to(env),
            note: "",
            action: html! { @if v.wire { (action_form(base, action, &[*field], "Remove")) } },
        })
        .collect();
    let page = format!("{base}/environments");
    html! {
        section.card.wide #env-rules aria-labelledby="env-rules-h" {
            (card_head("env-rules-h", "Rules", Some(html! {
                "The usual names are known already: localhost, staging, preview. A rule says which environment an address is. " code { "*.example.com" } " covers its sub-domains. A rule can also rename an environment that the app sends. " code { "ignore" } " drops the events. "
                "A coding agent changes them with " code { "openlens-cli env" } " or the MCP tool " code { "environments" } "."
            }), html! {}))
            @if rows.is_empty() { p.muted { "No rule yet." } } @else { (crate::rows::setting_rows(&rows)) }
            @if v.wire { (add_rule(&page, v, e)) }
            dl.srows {
                @if v.wire { (relabel_line(&page, v, e)) }
                @if let Some(a) = &v.allow { (allow_line(base, &page, v, a)) }
            }
        }
    }
}

/// *Add a rule*, for an address or for a name that the app sends.
fn add_rule(action: &str, v: &crate::SettingsView<'_>, e: &Environments) -> Markup {
    let (er, none) = (&v.errors, crate::FormErrors::new());
    html! {
        div.env-add {
            // Only the rule of an address reports errors on its fields (#683).
            (crate::components::action_dialog(
                &ActionDialog {
                    id: "add-rule",
                    icon: "plus",
                    label: "Add a rule",
                    action,
                    submit: "Save the rule",
                    note: html! {},
                    open: !er.is_empty(),
                },
                html! {
                    input type="hidden" name="action" value="rule";
                    div.form-grid {
                        label.field { "Address" (er.message("rule-host"))
                            input #rule-host type="text" name="host" required maxlength="253" placeholder="app.example.com or *.example.com" list="env-hosts"
                                value=[er.value("rule-host", None)] aria-invalid=[er.invalid("rule-host")] aria-describedby=[er.described_by("rule-host")];
                            small { "Or *.example.com for all its sub-domains." } }
                        (env_select(&EnvPick { name: "env", id: "rule-env", label: "Environment", ignore: true, production: true }, e, er, ignore_hint()))
                    }
                    datalist id="env-hosts" { @for h in &e.unclassified { option value=(h) {} } }
                    label.check { input type="checkbox" name="relabel" value="1" checked; " Also move the events it already sent (last " (RELABEL_DAYS) " days)" }
                },
            ))
            (crate::components::action_dialog(
                &ActionDialog {
                    id: "add-alias",
                    icon: "plus",
                    label: "Rename what the app sends",
                    action,
                    submit: "Save the rule",
                    note: html! { "For the events received from now on." },
                    open: false,
                },
                html! {
                    input type="hidden" name="action" value="alias";
                    div.form-grid {
                        label.field { "Name sent by the app" input type="text" name="from" required maxlength="64" placeholder="live-eu"; }
                        (env_select(&EnvPick { name: "to", id: "alias-to", label: "Environment", ignore: true, production: true }, e, &none, ignore_hint()))
                    }
                },
            ))
        }
    }
}

/// *Re-label past events* (#484), a line that opens in place: a dry run
/// first (a plain GET of the page), then a button that posts the rewrite.
fn relabel_line(page: &str, v: &crate::SettingsView<'_>, e: &Environments) -> Markup {
    const KEY: &str = "relabel";
    let relabel = v.relabel.as_ref();
    if relabel.is_none() && v.edit != Some(KEY) {
        return crate::setting_line::closed(
            page,
            KEY,
            "Re-label past events",
            html! { "After a rule changed" },
            "Preview",
        );
    }
    let (host, days) = match relabel {
        Some(Ok(r)) => (r.host.clone(), r.days),
        _ => (String::new(), RELABEL_DAYS),
    };
    crate::setting_line::opened(
        KEY,
        "Re-label past events",
        html! {
            p { "Moves the events that an address already sent to the environment its rule gives now. An event of a bot stays there. What the app set itself moves too, so read the preview first." }
            form method="get" action={ (page) "#line-relabel" } {
                div.form-grid {
                    label.field { "Address" input type="text" name="relabel" required maxlength="253" value=(host) placeholder="app.example.com or *.example.com" list="env-rule-hosts"; small { "An address with a rule." } }
                    label.field { "Days" input type="number" name="days" min="1" max=(MAX_RELABEL_DAYS) value=(days); small { "At most " (MAX_RELABEL_DAYS) "." } }
                }
                datalist id="env-rule-hosts" { @for r in &e.rules { option value=(r.host) {} } }
                (preview_foot(page))
            }
            @match relabel {
                Some(Err(msg)) => { p.alert role="alert" { (msg) } }
                Some(Ok(r)) => (relabel_preview(page, r)),
                None => {}
            }
        },
    )
}

/// The foot of a preview form: nothing changes yet.
fn preview_foot(page: &str) -> Markup {
    html! {
        div.line-foot {
            button.btn type="submit" { "Preview" }
            a.btn.ghost href=(page) { "Cancel" }
        }
    }
}

fn relabel_preview(page: &str, r: &Relabelled) -> Markup {
    if r.events == 0 {
        return html! {
            p.notice role="status" { "Nothing to move: the events of " strong { (r.host) } " in the last " (r.days) " days are already where the rules say." }
        };
    }
    let n = i64::try_from(r.events).unwrap_or(i64::MAX);
    html! {
        p.notice role="status" { (events(n)) " of " strong { (r.host) } " in the last " (r.days) " days would move:" }
        div.table-scroll { table.plain {
            thead { tr { th { "From" } th { "To" } (crate::glossary::th_num("Events")) } }
            tbody { @for m in &r.moves {
                tr { td { (m.from) } td { (m.to) } td.num { (m.events) } }
            } }
        } }
        form method="post" action=(page) {
            input type="hidden" name="action" value="relabel";
            input type="hidden" name="host" value=(r.host);
            input type="hidden" name="days" value=(r.days);
            div { button.btn.primary type="submit" { "Re-label " (events(n)) } }
        }
    }
}

/// *Allowed addresses* (#485), a line that opens in place: the list,
/// whether it drops anything now, what it dropped, and for who may wire a
/// preview of a new list over the last hours before it is saved.
fn allow_line(base: &str, page: &str, v: &crate::SettingsView<'_>, a: &AllowReport) -> Markup {
    const KEY: &str = "allow";
    const LABEL: &str = "Allowed addresses";
    let preview = v.allow_preview.as_ref();
    if preview.is_none() && v.edit != Some(KEY) {
        let value = html! {
            @match a.status {
                AllowStatus::Off => "Every address",
                AllowStatus::Pending => { (a.hosts.join(", ")) ". Waiting for a first event: nothing is dropped" }
                AllowStatus::Active => { (a.hosts.join(", ")) ". The events of others are dropped" }
            }
        };
        let action = if v.wire { "Edit" } else { "See" };
        return crate::setting_line::closed(page, KEY, LABEL, value, action);
    }
    let draft = match preview {
        Some(Ok(p)) => p.hosts.join(" "),
        _ => a.hosts.join(" "),
    };
    crate::setting_line::opened(
        KEY,
        LABEL,
        html! {
            p { "With a list, OpenLens drops the events of every other address. A copy of your site can then not write here. Events without a page address always pass. The list works only while one of its addresses has sent events in the last " (ACTIVE_DAYS) " days, so a typing mistake never locks your app out." }
            (allow_now(a, v.timezone))
            @if v.wire {
                form method="get" action={ (page) "#line-allow" } {
                    label.field { "Addresses" input type="text" name="allow" maxlength="4000" value=(draft) placeholder="app.example.com *.example.com"; small { "Separated by spaces, at most " (MAX_ALLOWED) ". Empty: every address is accepted." } }
                    (preview_foot(page))
                }
                @match preview {
                    Some(Err(msg)) => { p.alert role="alert" { (msg) } }
                    Some(Ok(p)) => { (allow_preview_block(base, p)) }
                    None => {}
                }
                @if !a.hosts.is_empty() {
                    (action_form(base, "allow", &[("hosts", "")], "Turn off"))
                }
            } @else {
                p { a href=(page) { "Close" } }
            }
        },
    )
}

/// What the list does now, and what it dropped.
fn allow_now(a: &AllowReport, tz: &str) -> Markup {
    let since = local_time(&a.dropped_since, tz, false);
    html! {
        @match a.status {
            AllowStatus::Off => { p { "No list now: every address is accepted." } }
            AllowStatus::Pending => {
                p.notice role="status" { "No address of the list has sent events in the last " (ACTIVE_DAYS) " days, so nothing is dropped. Check the list for a typing mistake." }
            }
            AllowStatus::Active => {
                p { "The list works." @if let Some(t) = &a.last_listed { " One of its addresses last sent events at " (local_time(t, tz, false)) "." } }
            }
        }
        @if !a.hosts.is_empty() { p { strong { (a.hosts.join(", ")) } } }
        @if !a.dropped.is_empty() || a.dropped_other > 0 {
            p { "Dropped since " (since) ":" }
            div.table-scroll { table.plain {
                thead { tr { th { "Address" } (crate::glossary::th_num("Events")) } }
                tbody {
                    @for d in &a.dropped { tr { td { (d.host) } td.num { (d.events) } } }
                    @if a.dropped_other > 0 { tr { td.muted { "Other addresses" } td.num { (a.dropped_other) } } }
                }
            } }
        } @else if a.status == AllowStatus::Active {
            p.muted { "Nothing dropped since " (since) "." }
        }
    }
}

/// The preview of a new list, and the button that saves it.
fn allow_preview_block(base: &str, p: &AllowPreview) -> Markup {
    let hosts = p.hosts.join(" ");
    html! {
        @if p.hosts.is_empty() {
            p.notice role="status" { "Without a list, every address is accepted." }
        } @else {
            p.notice role="status" {
                "In the last " (p.hours) " hours, this list keeps " (p.kept_events) " events and would have dropped " (p.dropped_events) ". "
                @match p.status {
                    AllowStatus::Active => { "It works as soon as you save it." }
                    _ => { strong { "No address of this list sent events in the last " (ACTIVE_DAYS) " days" } ": it drops nothing until one does." }
                }
            }
            @if !p.dropped.is_empty() {
                div.table-scroll { table.plain {
                    thead { tr { th { "Address outside the list" } (crate::glossary::th_num("Events")) } }
                    tbody { @for d in &p.dropped { tr { td.mono { (d.host) } td.num { (d.events) } } } }
                } }
            }
        }
        form method="post" action={ (base) "/environments" } {
            input type="hidden" name="action" value="allow";
            input type="hidden" name="hosts" value=(hosts);
            div { button.btn.primary type="submit" { @if p.hosts.is_empty() { "Turn off" } @else { "Save the list" } } }
        }
    }
}

#[cfg(test)]
#[path = "environments_tests.rs"]
mod page_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_times_are_read_in_the_project_zone_not_as_iso_strings() {
        // #556: the tab printed `2026-11-26T01:54:22.935195Z` as it came.
        let e = Environments {
            days: openlens_engine::environments::WINDOW_DAYS,
            hosts: vec![HostRow {
                environment: "production".into(),
                host: "app.example.com".into(),
                events: 5,
                first_seen: "2026-11-20T08:00:00Z".into(),
                since_before: false,
                last_seen: "2026-11-26T01:54:22.935195Z".into(),
                rule: None,
            }],
            rules: vec![],
            unclassified: vec![],
            aliases: vec![],
            hidden: vec![],
            monitors: vec![],
        };
        let a = AllowReport {
            hosts: vec!["app.example.com".into()],
            status: AllowStatus::Active,
            last_listed: Some("2026-11-26T01:54:22.935195+00:00".into()),
            dropped_since: "2026-11-25T08:00:00+00:00".into(),
            dropped: vec![],
            dropped_other: 0,
        };
        let mut v = crate::project_settings::tests::view(crate::SettingsTab::Environments);
        v.timezone = "Europe/Paris";
        v.allow = Some(a);
        v.edit = Some("allow");
        let html = tab("/p/p1/settings", &v, &e).into_string();
        assert!(!crate::tests::has_iso_time(&html), "{html}");
        // Shown in the reader's zone (Paris is ahead of UTC in November).
        assert!(html.contains("2026-11-26 02:54"), "{html}");
        assert!(html.contains("2026-11-25 09:00"), "{html}");
    }
}
