//! The *Environments* tab of project settings (#410): hosts per
//! environment, host rules, aliases, hidden environments and the monitors
//! of non-production environments. Every form posts to the same handler,
//! which runs the engine commands the API runs.

use super::*;
use crate::project_settings::form_foot;
use openlens_engine::environments::{
    ACTIVE_DAYS, AllowPreview, AllowReport, AllowStatus, Environments, LOG, MAX_ALLOWED,
    MAX_RELABEL_DAYS, NOTIFY, RELABEL_DAYS, Relabelled,
};

/// A small form posting one action to the tab's handler.
fn action_form(base: &str, action: &str, fields: &[(&str, &str)], label: &str) -> Markup {
    html! {
        form.inline method="post" action={ (base) "/environments" } {
            input type="hidden" name="action" value=(action);
            @for (k, v) in fields { input type="hidden" name=(k) value=(v); }
            button.ghost type="submit" { (label) }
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

/// The tab's content, from the settings page's view: the project's time
/// zone (for the times shown), the dry runs, the allow-list and the
/// errors of a host rule just posted (#683).
pub(crate) fn tab(base: &str, v: &crate::SettingsView<'_>, e: &Environments) -> Markup {
    // The route takes an App maintainer too (#1416).
    let (wire, tz, er) = (v.wire, v.timezone, &v.errors);
    let relabel = v.relabel.as_ref();
    let allow = v.allow.as_ref();
    let allow_preview = v.allow_preview.as_ref();
    // Where the add dialogs post: the tab's handler.
    let action = format!("{base}/environments");
    let mut seen: Vec<&str> = Vec::new();
    for h in &e.hosts {
        if !seen.contains(&h.environment.as_str()) {
            seen.push(&h.environment);
        }
    }
    for h in &e.hidden {
        if !seen.contains(&h.as_str()) {
            seen.push(h);
        }
    }
    html! {
        section.card.wide #environments {
            h2.mint { (icon("route")) "Environments" }
            p.small { "Each event's environment comes from its page address. The app's own setting wins, then a host rule below, then the usual hostname patterns (localhost, staging., …). A host that nothing matches is stored as " code { "unknown" } " and never counted as production. " code { "ignore" } " drops a host's events at ingestion. Aliases rename an environment the app sends. Rules and aliases apply to events received from now on." }
            @if !e.unclassified.is_empty() {
                (unclassified(base, wire, e))
            }
            @if wire {
                // Only the host rule reports errors on its fields (#683).
                (crate::components::action_dialog(
                    &crate::components::ActionDialog {
                        id: "add-rule",
                        icon: "plus",
                        label: "Add a host rule",
                        action: &action,
                        submit: "Save the rule",
                        note: html! { "It applies to events received from now on, and to the past ones when ticked." },
                        open: !er.is_empty(),
                    },
                    html! {
                        input type="hidden" name="action" value="rule";
                        div.form-grid {
                            label.field { "Host" (er.message("rule-host"))
                                input #rule-host type="text" name="host" required maxlength="253" placeholder="app.example.com or *.example.com" list="env-hosts"
                                    value=[er.value("rule-host", None)] aria-invalid=[er.invalid("rule-host")] aria-describedby=[er.described_by("rule-host")];
                                small { "A hostname, or *.example.com for its sub-domains." } }
                            (env_select(&EnvPick { name: "env", id: "rule-env", label: "Environment", ignore: true, production: true }, e, er, html! { code { "ignore" } " drops its events." }))
                        }
                        datalist id="env-hosts" { @for h in &e.unclassified { option value=(h) {} } }
                        label.check { input type="checkbox" name="relabel" value="1" checked; " Also re-classify the host's events already received (last " (RELABEL_DAYS) " days; per host in " em { "Hosts seen" } " below)" }
                    },
                ))
            }
            h3 { "Rules" }
            @if e.rules.is_empty() { p.muted.small { "No rule yet." } } @else {
                div.table-scroll { table.plain {
                    thead { tr { th { "Host" } th { "Environment" } @if wire { th { span.sr-only { "Actions" } } } } }
                    tbody { @for r in &e.rules {
                        tr {
                            td.mono { (r.host) } td { (r.env) }
                            @if wire { td { (action_form(base, "remove", &[("host", r.host.as_str())], "Remove")) } }
                        }
                    } }
                } }
            }
            h3 { "Hosts seen (last " (e.days) " days)" }
            @if e.hosts.is_empty() { p.muted.small { "No events in the window." } } @else {
                div.table-scroll { table.plain {
                    thead { tr { th { "Environment" } th { "Host" } (crate::glossary::th_num("Events")) th { "Last seen" } th { "Rule" } } }
                    tbody { @for h in &e.hosts {
                        tr {
                            td { (h.environment) }
                            td.mono { @if h.host.is_empty() { span.muted { "(no page address)" } } @else { (h.host) } }
                            td.num { (compact(h.events)) }
                            td.small { (local_time(&h.last_seen, tz, false)) }
                            td.small { (h.rule.as_deref().unwrap_or("—")) }
                        }
                    } }
                } }
            }
        }
        @if wire { (relabel_card(base, e, relabel)) }
        @if let Some(a) = allow { (allow_card(base, wire, tz, a, allow_preview)) }
        section.card.wide #env-aliases {
            h2.sky { (icon("route")) "Aliases and visibility" }
            p.small { "An alias stores an environment the app sends under another name (" code { "live-eu" } " → " code { "production" } "), on top of the usual ones (" code { "prod" } ", " code { "stage" } ", " code { "dev" } "); " code { "ignore" } " drops its events. A hidden environment keeps its events and stays readable by name (" code { "?env=" } "), but leaves the environment selector. Production is never aliased or hidden." }
            @if wire {
                (crate::components::action_dialog(
                    &crate::components::ActionDialog {
                        id: "add-alias",
                        icon: "plus",
                        label: "Add an alias",
                        action: &action,
                        submit: "Save the alias",
                        note: html! { "It applies to events received from now on." },
                        open: false,
                    },
                    html! {
                        input type="hidden" name="action" value="alias";
                        div.form-grid {
                            label.field { "Sent as" input type="text" name="from" required maxlength="64" placeholder="live-eu"; small { "The name the app sends." } }
                            (env_select(&EnvPick { name: "to", id: "alias-to", label: "Store as", ignore: true, production: true }, e, er, html! { code { "ignore" } " drops its events." }))
                        }
                    },
                ))
            }
            @if e.aliases.is_empty() { p.muted.small { "No alias." } } @else {
                div.table-scroll { table.plain {
                    thead { tr { th { "Sent as" } th { "Stored as" } @if wire { th { span.sr-only { "Actions" } } } } }
                    tbody { @for a in &e.aliases {
                        tr {
                            td.mono { (a.from) } td { (a.to) }
                            @if wire { td { (action_form(base, "unalias", &[("from", a.from.as_str())], "Remove")) } }
                        }
                    } }
                } }
            }
            @if !seen.is_empty() {
                div.table-scroll { table.plain {
                    thead { tr { th { "Environment" } th { "Selector" } @if wire { th { span.sr-only { "Actions" } } } } }
                    tbody { @for env in &seen {
                        @let hidden = e.hidden.iter().any(|h| h == env);
                        tr {
                            td { (env) }
                            td.small { @if hidden { "hidden" } @else { "shown" } }
                            @if wire && *env != "production" { td {
                                @if hidden { (action_form(base, "show", &[("env", *env)], "Show")) }
                                @else { (action_form(base, "hide", &[("env", *env)], "Hide")) }
                            } } @else if wire { td {} }
                        }
                    } }
                } }
            }
        }
        section.card.wide #env-monitors {
            h2.coral { (icon("bolt")) "Checks per environment" }
            p.small { "Production is checked at the app address (General) and gets every alert. Give another environment its own address: it is checked every minute with the same health path, and its certificate daily. At " strong { "notify" } " its incidents are announced like production's; at " strong { "log" } " they are only recorded on Uptime." }
            @if wire {
                (crate::components::action_dialog(
                    &crate::components::ActionDialog {
                        id: "add-check",
                        icon: "plus",
                        label: "Check an environment",
                        action: &action,
                        submit: "Save the check",
                        note: html! { "Its incidents show on Uptime." },
                        open: false,
                    },
                    html! {
                        input type="hidden" name="action" value="monitor";
                        div.form-grid {
                            (env_select(&EnvPick { name: "env", id: "monitor-env", label: "Environment", ignore: false, production: false }, e, er, html! { "Not production: it uses the app address." }))
                            label.field { "Address" input type="url" name="url" required maxlength="200" placeholder="https://staging.example.com"; small { "Checked every minute, with the same health path." } }
                            fieldset.field {
                                legend { "Alerts" }
                                div.seg {
                                    label { input type="radio" name="level" value=(LOG) checked; "log only" }
                                    label { input type="radio" name="level" value=(NOTIFY); "notify" }
                                }
                            }
                        }
                    },
                ))
            }
            @if e.monitors.is_empty() { p.muted.small { "No environment besides production is checked." } } @else {
                div.table-scroll { table.plain {
                    thead { tr { th { "Environment" } th { "Address" } th { "Alerts" } @if wire { th { span.sr-only { "Actions" } } } } }
                    tbody { @for m in &e.monitors {
                        tr {
                            td { (m.env) } td.mono { (m.url) }
                            td.small { @if m.level == NOTIFY { "notify" } @else { "log only" } }
                            @if wire { td { (action_form(base, "unmonitor", &[("env", m.env.as_str())], "Remove")) } }
                        }
                    } }
                } }
            }
            p.muted.small { "Agents: " code { "openlens-cli env list" } ", " code { "env rule <host> <env>" } ", " code { "env relabel <host> --dry-run" } ", " code { "env alias <from> <to>" } ", " code { "env hide <env>" } ", " code { "env monitor <env> <url> --level notify" } ", " code { "env allow <hosts…>" } ", or the MCP tool " code { "environments" } "." }
        }
    }
}

/// Hosts listed on the notice of hosts without a rule, at most.
const UNCLASSIFIED_FORMS: usize = 10;

/// The hosts stored as `unknown` with no rule (#802): for who may wire, each
/// with its environment and the re-classification of the events it
/// already sent (ticked, with their count); for others, the list.
fn unclassified(base: &str, wire: bool, e: &Environments) -> Markup {
    let events = |host: &str| -> i64 {
        e.hosts
            .iter()
            .filter(|h| h.host == host && h.environment == "unknown")
            .map(|h| h.events)
            .sum()
    };
    html! {
        div.notice role="status" {
            p { (e.unclassified.len()) " host(s) without a rule, stored as unknown. Say which environment each one is:" }
            @if wire {
                @for h in e.unclassified.iter().take(UNCLASSIFIED_FORMS) {
                    form.inline method="post" action={ (base) "/environments" } {
                        input type="hidden" name="action" value="rule";
                        input type="hidden" name="host" value=(h);
                        span.mono { (h) } " "
                        select name="env" aria-label={ "Environment of " (h) } {
                            @for n in ["production", "staging", "preview", "development", "ignore"] { option value=(n) { (n) } }
                        }
                        " "
                        label.check { input type="checkbox" name="relabel" value="1" checked; " also re-classify the " (compact(events(h))) " events already received" }
                        " "
                        button.ghost type="submit" { "Save" }
                    }
                }
            } @else {
                p.small { @for (i, h) in e.unclassified.iter().enumerate() { @if i > 0 { ", " } span.mono { (h) } } }
            }
        }
    }
}

/// *Re-label past events* (#484): a dry run first (a plain GET of the
/// page), then a confirm button that posts the rewrite.
fn relabel_card(
    base: &str,
    e: &Environments,
    relabel: Option<&Result<Relabelled, String>>,
) -> Markup {
    let (host, days) = match relabel {
        Some(Ok(r)) => (r.host.clone(), r.days),
        _ => (String::new(), RELABEL_DAYS),
    };
    html! {
        section.card.wide #env-relabel {
            h2.violet { (icon("route")) "Re-label past events" }
            p.small { "Rules apply to new events. After changing a host's rule, move that host's events of the last days (at most " (MAX_RELABEL_DAYS) ") to the environment the rules give now. Bots stay bots, and a host the rules ignore keeps its events. What the app set itself moves too: check the preview first." }
            form.form-body method="get" action={ (base) "/environments" } {
                div.form-grid {
                    label.field { "Host" input type="text" name="relabel" required maxlength="253" value=(host) placeholder="app.example.com or *.example.com" list="env-rule-hosts"; small { "A host with a rule." } }
                    label.field { "Days" input type="number" name="days" min="1" max=(MAX_RELABEL_DAYS) value=(days); small { "At most " (MAX_RELABEL_DAYS) "." } }
                }
                datalist id="env-rule-hosts" { @for r in &e.rules { option value=(r.host) {} } }
                (form_foot("Preview", html! { "Nothing moves until you confirm." }))
            }
            @match relabel {
                Some(Err(msg)) => { p.alert role="alert" { (msg) } }
                Some(Ok(r)) if r.events == 0 => {
                    p.notice role="status" { "Nothing to move: the events of " span.mono { (r.host) } " over the last " (r.days) " days already have the environment the rules give." }
                }
                Some(Ok(r)) => {
                    p.notice role="status" { (r.events) " event(s) of " span.mono { (r.host) } " over the last " (r.days) " days would move:" }
                    div.table-scroll { table.plain {
                        thead { tr { th { "Stored as" } th { "Moves to" } (crate::glossary::th_num("Events")) } }
                        tbody { @for m in &r.moves {
                            tr { td { (m.from) } td { (m.to) } td.num { (m.events) } }
                        } }
                    } }
                    form.inline method="post" action={ (base) "/environments" } {
                        input type="hidden" name="action" value="relabel";
                        input type="hidden" name="host" value=(r.host);
                        input type="hidden" name="days" value=(r.days);
                        button type="submit" { "Re-label " (r.events) " event(s)" }
                    }
                }
                None => {}
            }
        }
    }
}

/// *Allowed hosts* (#485): the list, whether it drops anything now, what
/// it dropped, and for who may wire a preview of a new list over the last 24
/// hours before it is saved.
fn allow_card(
    base: &str,
    wire: bool,
    tz: &str,
    a: &AllowReport,
    preview: Option<&Result<AllowPreview, String>>,
) -> Markup {
    let since = local_time(&a.dropped_since, tz, false);
    let draft = match preview {
        Some(Ok(p)) => p.hosts.join(" "),
        _ => a.hosts.join(" "),
    };
    html! {
        section.card.wide #env-allow {
            h2.sun { (icon("shield")) "Allowed hosts" }
            p.small { "When set, events whose page address is on another host are dropped at ingestion, so a copied snippet or a scraper cannot write into this project. Events without a page address (server SDKs) always pass. The list only drops events while one of its hosts has sent events in the last " (ACTIVE_DAYS) " days: until then it is pending and drops nothing, so a typo never locks out the app. A list is saved after a preview of what it would have dropped over the last 24 hours. At most " (MAX_ALLOWED) " hosts; " code { "*.example.com" } " covers the sub-domains." }
            @match a.status {
                AllowStatus::Off => { p.muted.small { "Off: every host is accepted." } }
                AllowStatus::Pending => {
                    p.notice role="status" { "Pending: no host on the list has sent events in the last " (ACTIVE_DAYS) " days, so nothing is dropped. Check the list for a typo." }
                }
                AllowStatus::Active => {
                    p.small { "Active: events of other hosts are dropped." @if let Some(t) = &a.last_listed { " A listed host last sent events at " (local_time(t, tz, false)) "." } }
                }
            }
            @if !a.hosts.is_empty() {
                p { @for (i, h) in a.hosts.iter().enumerate() { @if i > 0 { ", " } span.mono { (h) } } }
            }
            @if !a.dropped.is_empty() || a.dropped_other > 0 {
                h3 { "Dropped since " (since) }
                div.table-scroll { table.plain {
                    thead { tr { th { "Host" } (crate::glossary::th_num("Events")) } }
                    tbody {
                        @for d in &a.dropped { tr { td.mono { (d.host) } td.num { (d.events) } } }
                        @if a.dropped_other > 0 { tr { td.muted { "other hosts" } td.num { (a.dropped_other) } } }
                    }
                } }
            } @else if a.status == AllowStatus::Active {
                p.muted.small { "Nothing dropped since " (since) "." }
            }
            @if wire {
                form.form-body method="get" action={ (base) "/environments" } {
                    div.form-grid {
                        label.field.wide { "Hosts" input type="text" name="allow" maxlength="4000" value=(draft) placeholder="app.example.com *.example.com"; small { "Separated by spaces. Empty: every host is accepted." } }
                    }
                    (form_foot("Preview", html! { "Nothing is saved until you confirm." }))
                }
                @match preview {
                    Some(Err(msg)) => { p.alert role="alert" { (msg) } }
                    Some(Ok(p)) => { (allow_preview_block(base, p)) }
                    None => {}
                }
                @if !a.hosts.is_empty() {
                    (action_form(base, "allow", &[("hosts", "")], "Turn off"))
                }
            }
        }
    }
}

/// The preview of a new list, and the button that saves it.
fn allow_preview_block(base: &str, p: &AllowPreview) -> Markup {
    let hosts = p.hosts.join(" ");
    html! {
        @if p.hosts.is_empty() {
            p.notice role="status" { "An empty list turns the allow-list off: every host is accepted." }
        } @else {
            p.notice role="status" {
                "Over the last " (p.hours) " hours, this list keeps " (p.kept_events) " event(s) and would have dropped " (p.dropped_events) " from " (p.dropped.len()) " other host(s). "
                @match p.status {
                    AllowStatus::Active => { "A listed host sent events recently: the list takes effect once saved." }
                    _ => { strong { "No host on this list sent events in the last " (ACTIVE_DAYS) " days" } ": it stays pending and drops nothing until one does." }
                }
            }
            @if !p.dropped.is_empty() {
                div.table-scroll { table.plain {
                    thead { tr { th { "Host outside the list" } (crate::glossary::th_num("Events")) } }
                    tbody { @for d in &p.dropped { tr { td.mono { (d.host) } td.num { (d.events) } } } }
                } }
            }
        }
        form.inline method="post" action={ (base) "/environments" } {
            input type="hidden" name="action" value="allow";
            input type="hidden" name="hosts" value=(hosts);
            button type="submit" { @if p.hosts.is_empty() { "Turn off" } @else { "Save the list" } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::environments::HostRow;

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
        let html = tab("/p/p1/settings", &v, &e).into_string();
        assert!(!crate::tests::has_iso_time(&html), "{html}");
        // Shown in the reader's zone (Paris is ahead of UTC in November).
        assert!(html.contains("2026-11-26 02:54"), "{html}");
        assert!(html.contains("2026-11-25 09:00"), "{html}");
    }
}
