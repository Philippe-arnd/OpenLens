//! Flags and surveys, pages, errors, replays and the player.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;
use crate::tables::Col;

/// A flag's rollout as a bar and its share (#551): the bar's width is an
/// SVG attribute (the CSP forbids `style`), 100 % fills the track.
fn rollout_bar(rollout: u8) -> Markup {
    let w = f64::from(rollout.min(100)).max(1.5);
    html! {
        div.barcell {
            svg viewBox="0 0 100 6" preserveAspectRatio="none" aria-hidden="true" focusable="false" {
                rect.bg width="100" height="6" rx="3" {}
                rect.fg width=(format!("{w:.1}")) height="6" rx="3" {}
            }
            span.num { (rollout) " %" }
        }
    }
}

/// Feature flags (#551): a table with an on/off tag and the rollout as a
/// bar, each row keeping its two forms (the rollout, the switch).
/// Creating flags is done by agents (API/CLI/MCP) with the code that uses
/// them, or from the editor. `may_change`: an admin or an App maintainer;
/// anyone else reads the table without its forms.
pub fn flags(p: &ProjectInfo<'_>, flags: &[openlens_flags::Flag], may_change: bool) -> Markup {
    layout(
        "Flags",
        Some(p),
        html! {
            div.heading {
                div {
                    h1 { "Flags" }
                    p.muted { "Ship a change to some users first, then compare. Each flag's users show up as their own cohort." }
                }
                @if may_change { a.btn href={ "/p/" (p.id) "/flags-edit" } { (icon("plus")) "New flag" } }
            }
            @if flags.is_empty() {
                section.card.empty aria-labelledby="no-flags" {
                    (crate::tables::empty_art())
                    div {
                        h2 #no-flags { "No flags yet" }
                        p { "Your agent creates them together with the code that checks them, for example:" }
                        pre.snippet { code { "openlens-cli flags set new-editor --rollout 10" } }
                        @if may_change { div.actions { a.btn.primary href={ "/p/" (p.id) "/flags-edit" } { (icon("plus")) "New flag" } } }
                    }
                }
            } @else {
                (crate::tables::TableCard {
                    label: "Flags",
                    head: html! {},
                    cols: &[
                        Col::Shown("Flag"), Col::Shown("Who"), Col::Shown("Rollout"),
                        Col::Shown("State"), Col::Hidden("Actions"),
                    ],
                    body: html! { @for f in flags {
                        // What the forms change: refused if it is another
                        // flag by then (D-351).
                        @let seen = openlens_engine::commands::flags::mark(f);
                        tr {
                            th scope="row" { a href={ "/p/" (p.id) "/flags-edit?key=" (url_enc(&f.key)) } title=(if may_change { "Edit" } else { "Open" }) { code { (f.key) } } @if !f.description.is_empty() { br; span.muted.small { (f.description) } } }
                            td.small { @if f.roles.is_empty() { "every role" } @else { (f.roles.join(", ")) }
                                @if !f.accounts.is_empty() { br; span.muted { "+ " (f.accounts.len()) (if f.accounts.len() == 1 { " account" } else { " accounts" }) } }
                                @for r in &f.rules { br; code { (r) } } }
                            td.rollout {
                                (rollout_bar(f.rollout))
                                @if may_change { form.inline method="post" action={ "/p/" (p.id) "/flags/" (url_enc(&f.key)) } {
                                    input type="hidden" name="seen" value=(seen);
                                    @if f.enabled { input type="hidden" name="enabled" value="on"; }
                                    input type="number" name="rollout" min="0" max="100" value=(f.rollout) aria-label={ "Rollout percentage of " (f.key) };
                                    " % " button.ghost type="submit" { "Save" }
                                } }
                            }
                            td { @if f.enabled { span.tag.tone-good { (icon("task")) "on" } } @else { span.tag { (icon("ban")) "off" } } }
                            td { @if may_change { form.inline method="post" action={ "/p/" (p.id) "/flags/" (url_enc(&f.key)) } {
                                input type="hidden" name="seen" value=(seen);
                                @if !f.enabled { input type="hidden" name="enabled" value="on"; }
                                input type="hidden" name="rollout" value=(f.rollout);
                                button type="submit" { (if f.enabled { "Switch off" } else { "Switch on" }) }
                            } } }
                        }
                    } },
                    foot: html! { div.pager { span { (flags.len()) " flags · the rollout is the share of eligible users who get the flag" } } },
                }
                .render())
            }
        },
    )
}

/// A flag form that was not saved, to show it again.
pub struct FlagRefused<'a> {
    /// Why.
    pub why: &'a str,
    /// The key of the flag it changes; empty for a new one.
    pub original: &'a str,
    /// The mark of the flag it was made from (D-351).
    pub seen: &'a str,
}

/// Create or edit a flag (#220). `flag` is None for a new one. Delete
/// sits in the danger zone; `confirm` opens its dialog (#545). Without
/// `may_change` (an admin or an App maintainer) only its results show.
/// `refused`: `flag` is what was typed, and it was not saved.
pub fn flag_edit(
    p: &ProjectInfo<'_>,
    flag: Option<&openlens_flags::Flag>,
    refused: Option<&FlagRefused<'_>>,
    readout: &[openlens_engine::VariantRow],
    confirm: Option<Confirm>,
    may_change: bool,
) -> Markup {
    use crate::detail::{confirm_dialog, confirm_href, danger_item, danger_zone, typed_form};
    use openlens_engine::commands::flags::{NO_FLAG, mark};
    let new = flag.is_none_or(|f| f.key.is_empty());
    let (original, seen) = match (refused, flag) {
        (Some(r), _) => (r.original, r.seen.to_owned()),
        (None, Some(f)) => (f.key.as_str(), mark(f)),
        (None, None) => ("", NO_FLAG.to_owned()),
    };
    let f = flag.cloned().unwrap_or(openlens_flags::Flag {
        key: String::new(),
        description: String::new(),
        enabled: false,
        rollout: 0,
        roles: Vec::new(),
        accounts: Vec::new(),
        variants: Vec::new(),
        rules: Vec::new(),
        users: Vec::new(),
        holdout: 0,
    });
    let action = format!("/p/{}/flags-edit", p.id);
    let variants = f
        .variants
        .iter()
        .map(|v| format!("{}:{}", v.key, v.weight))
        .collect::<Vec<_>>()
        .join(", ");
    layout(
        "Flags",
        Some(p),
        html! {
            div.heading { div {
                h1 { @if new { "New flag" } @else { "Flag " code { (f.key) } } }
                p.muted { a href={ "/p/" (p.id) "/flags" } { "← Flags" } " · the code checks it with " code { "openlens.isEnabled(\"" (if f.key.is_empty() { "key" } else { &f.key }) "\")" } }
            } }
            @if let Some(r) = refused { p.alert role="alert" { (r.why) } }
            @if !may_change {
                section.card { p.muted { "Admins and App maintainers create and change flags." } }
            } @else { section.card.wide {
                form.settings method="post" action=(action) {
                    input type="hidden" name="original" value=(original);
                    input type="hidden" name="seen" value=(seen);
                    label { "Key " input type="text" name="key" value=(f.key) required maxlength="64" pattern="[a-z0-9_-]+" placeholder="new-editor"; }
                    label { "What it is for " input type="text" name="description" value=(f.description) maxlength="200"; }
                    label { "Rollout % " input type="number" name="rollout" min="0" max="100" value=(f.rollout); }
                    label { "Only roles " input type="text" name="roles" value=(openlens_flags::names_text(&f.roles)) placeholder="every role"; }
                    label { "Always on for accounts " input type="text" name="accounts" value=(openlens_flags::names_text(&f.accounts)) placeholder="none"; }
                    label.wide { "Variants (experiment) " input type="text" name="variants" value=(variants) placeholder="control:50, short:50"; }
                    label.wide { "Only users whose properties match (one rule per line, all must match) "
                        textarea name="rules" rows="3" spellcheck="false" placeholder="plan in pro, team\ncountry not in FR" { (f.rules.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")) } }
                    label { "Holdout % " input type="number" name="holdout" min="0" max="50" value=(f.holdout); }
                    @if !f.users.is_empty() { p.small.wide { "Only " strong { (f.users.len()) } " listed users (made from the churn page's quiet users); " (f.holdout) "% of them are kept off as a control group." } }
                    label.check { input type="checkbox" name="enabled" checked[f.enabled]; " On" }
                    button type="submit" { (if new { "Create" } else { "Save" }) }
                }
                p.muted.small { "Roles are the feature map's canonical roles; lists are comma-separated. Users in the rollout keep their bucket when you raise it. Variants split the users who get the flag (weights add up to 100); the code reads " code { "openlens.variant(\"key\")" } " and events carry the variant. Rules test " code { "plan" } ", " code { "country" } " (from the address when the app does not send it), " code { "role" } ", " code { "account" } " or any property passed to " code { "identify" } "; a user who did not send the property does not get the flag. Values with a comma go in a list after a colon: " code { "account in: [\"Acme, Inc\"]" } "; the boxes of roles and accounts take a list too: " code { "[\"Acme, Inc\"]" } "." }
            } }
            @if !readout.is_empty() {
                section.card.wide {
                    h2.violet { (icon("funnel")) "Variants, last 30 days" }
                    div.table-scroll { table.plain {
                        thead { tr { th { "Variant" } (th_num("All visitors")) (th_num("Reached value")) (th_def("vs baseline")) (th_num("Sessions with errors")) (th_def("vs baseline")) } }
                        tbody { @for r in readout {
                            tr {
                                th scope="row" { code { (r.variant) } @if r.baseline { " " span.chip { "baseline" } } }
                                td.num { (compact(r.all_visitors)) }
                                td.num { strong { (pct(r.value_rate)) } }
                                td.small { (versus(r.value.as_ref())) }
                                td.num { (pct(r.error_rate)) }
                                td.small { (versus(r.error.as_ref())) }
                            }
                        } }
                    } }
                    p.muted.small { "An arm counts everyone who got it, logged in or not, from their first event with it. Reached value: a success event of the feature map (any feature use when none is declared). Each arm is compared with the baseline (" code { "control" } ", else the first variant) with a two-proportion test: the difference in points, its 95% interval and its p. Each p is for one arm alone: with several arms, one low p comes more easily by chance." }
                }
            }
            @if !new && may_change {
                @let page = format!("/p/{}/flags-edit?key={}", p.id, url_enc(&f.key));
                (danger_zone("flag-danger", "Danger zone", danger_item("Delete the flag",
                    html! { "The code then gets " code { "false" } " for it. Its past cohort stays in the data." },
                    html! { a.btn.danger-btn href=(confirm_href(&page, Confirm::Delete)) { "Delete…" } })))
                @if confirm == Some(Confirm::Delete) {
                    (confirm_dialog(&format!("Delete the flag {}?", f.key),
                        html! { "The code then gets " code { "false" } " for it. Its past cohort stays in the data." },
                        typed_form(&format!("/p/{}/flags/{}/delete", p.id, url_enc(&f.key)), &f.key, "Delete", &page)))
                }
            }
        },
    )
}

/// The answer types of a survey: (form value, label).
pub(crate) const SURVEY_KINDS: [(&str, &str); 4] = [
    ("rating", "Rating 1–5"),
    ("yes_no", "Yes / no"),
    ("choice", "One choice"),
    ("text", "Free text"),
];

/// The cohorts a follow-up question can ask (#1131), as the editor
/// offers them.
pub(crate) const SURVEY_COHORTS: [(&str, &str); 4] = [
    ("abandoned", "Left a task of a feature unfinished"),
    ("at_risk", "Users of an account at risk, as you define it"),
    ("churned", "Sent the churn event"),
    ("not_great", "Answered Not great to the mood check"),
];

/// The answer type checked in the editor: the stored one, or a rating for
/// a value the form does not offer, so exactly one option is checked.
fn survey_kind(kind: &str) -> &'static str {
    SURVEY_KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("rating", |(k, _)| k)
}

/// Create or edit a micro-survey (#220). Without `may_change` (an admin
/// or an App maintainer) the form does not show.
pub fn survey_edit(
    p: &ProjectInfo<'_>,
    survey: Option<&openlens_flags::survey::Survey>,
    error: Option<&str>,
    confirm: Option<Confirm>,
    may_change: bool,
) -> Markup {
    use crate::detail::{confirm_dialog, confirm_href, danger_item, danger_zone, typed_form};
    let new = survey.is_none_or(|s| s.key.is_empty());
    let s = survey.cloned().unwrap_or(openlens_flags::survey::Survey {
        key: String::new(),
        question: String::new(),
        kind: "rating".into(),
        choices: Vec::new(),
        trigger: String::new(),
        enabled: false,
        sample: 10,
        roles: Vec::new(),
        target: None,
    });
    let t = s.target.as_ref();
    let cohort = t.map_or("", |t| t.cohort.as_str());
    let (t_feature, t_step) = (
        t.and_then(|t| t.feature.as_deref()).unwrap_or(""),
        t.and_then(|t| t.step.as_deref()).unwrap_or(""),
    );
    let limit = |v: Option<u8>| v.map_or_else(String::new, |n| n.to_string());
    let (t_idle, t_drop) = (
        limit(t.and_then(|t| t.idle_days)),
        limit(t.and_then(|t| t.min_drop)),
    );
    layout(
        "Surveys",
        Some(p),
        html! {
            div.heading { div {
                h1 { @if new { "New survey" } @else { "Survey " code { (s.key) } } }
                p.muted { a href={ "/p/" (p.id) "/surveys" } { "← Surveys" } " · one question, right after a moment of value, once per user" }
            } }
            @if let Some(e) = error { p.alert role="alert" { (e) } }
            // The form card (#551): the answer type is a segmented control,
            // radio inputs carrying the select's name and values.
            @if !may_change {
                section.card { p.muted { "Admins and App maintainers create and change surveys." } }
            } @else { form.card.wide.form-card method="post" action={ "/p/" (p.id) "/surveys-edit" } aria-labelledby="survey-h" {
                input type="hidden" name="original" value=(if new { "" } else { survey.map_or("", |x| x.key.as_str()) });
                div.section-head { h2 #survey-h { (icon("idea")) "Question" } }
                div.form-grid {
                    label.field { "Key" input type="text" name="key" value=(s.key) required maxlength="64" pattern="[a-z0-9_-]+" placeholder="writing-usefulness"; small { "Lowercase letters, digits, - and _." } }
                    label.field.wide { "Question" input type="text" name="question" value=(s.question) required maxlength="200" placeholder="How useful was writing today?"; }
                    fieldset.field.wide {
                        legend { "Answer" }
                        div.seg {
                            @for (k, l) in SURVEY_KINDS {
                                label { input type="radio" name="kind" value=(k) checked[survey_kind(&s.kind) == k]; (l) }
                            }
                        }
                    }
                    label.field { "Choices" input type="text" name="choices" value=(openlens_flags::names_text(&s.choices)) placeholder="for One choice: 2 to 6"; small { "One choice only: 2 to 6, comma-separated." } }
                    label.field { "After the event" input type="text" name="trigger" value=(s.trigger) required maxlength="100" placeholder="entry_saved"; small { "Asked right after this event, once per user." } }
                    label.field { "Ask % of users" input type="number" name="sample" min="0" max="100" value=(s.sample); }
                    label.field { "Only roles" input type="text" name="roles" value=(openlens_flags::names_text(&s.roles)) placeholder="every role"; small { "Comma-separated. Empty: every role." } }
                    // A follow-up question (#1131, D-186): one cohort only.
                    label.field { "Who is asked"
                        select name="cohort" {
                            option value="" selected[cohort.is_empty()] { "Everyone the event reaches" }
                            @for (k, l) in SURVEY_COHORTS { option value=(k) selected[cohort == k] { (l) } }
                        }
                        small { "A cohort read from the last 30 days makes it a follow-up question." }
                    }
                    label.field { "Feature" input type="text" name="target_feature" value=(t_feature) maxlength="64" placeholder="export"; small { "Left unfinished only: the feature's key in the map." } }
                    label.field { "Step event" input type="text" name="target_step" value=(t_step) maxlength="100" placeholder="export_started"; small { "Optional: the step they stopped after." } }
                    label.field { "Days without activity" input type="number" name="target_idle_days" min="1" max="30" value=(t_idle) placeholder="14"; small { "Account at risk only: nobody in it was active for this many days or more." } }
                    label.field { "Points of active users lost" input type="number" name="target_min_drop" min="1" max="100" value=(t_drop) placeholder="30"; small { "Account at risk only: against the 30 days before. Give one of the two, or both." } }
                }
                label.switch {
                    input type="checkbox" role="switch" name="enabled" checked[s.enabled];
                    span { b { "On" } small { "Off: nobody is asked. A follow-up question is saved off: an admin switches it on from the Surveys page." } }
                }
                (crate::project_settings::form_foot(if new { "Create" } else { "Save" }, html! {
                    "Answers are " code { "$survey" } " events: " a href={ "/p/" (p.id) "/events?event=%24survey" } { "see them in Events" } ", export them from Settings."
                }))
            } }
            @if !new && may_change {
                @let page = format!("/p/{}/surveys-edit?key={}", p.id, url_enc(&s.key));
                @let what = "Nobody is asked any more. The answers already given stay (they are events).";
                (danger_zone("survey-danger", "Danger zone", danger_item("Delete the survey",
                    html! { (what) },
                    html! { a.btn.danger-btn href=(confirm_href(&page, Confirm::Delete)) { "Delete…" } })))
                @if confirm == Some(Confirm::Delete) {
                    (confirm_dialog(&format!("Delete the survey {}?", s.key), html! { (what) },
                        typed_form(&format!("/p/{}/surveys/{}/delete", p.id, url_enc(&s.key)), &s.key, "Delete", &page)))
                }
            }
        },
    )
}

/// Friction groups listed on the Pages page, the most widespread first.
const STRUGGLE_ROWS: usize = 8;

/// The heatmap of one page, with the filters of the page that links to it.
pub(crate) fn heatmap_href(pid: &str, path: &str, f: &Filters) -> String {
    crate::explore::filtered_href(pid, "/heatmap", f, &[("path", path)])
}

/// Per-page hotspots (#548: one table): views as a bar, scroll depth, the
/// most clicked element, rage clicks, the Web Vitals measured on the page
/// (`vitals`: the vitals report, whose worst pages carry a p75 per page)
/// and a link to the page's heatmap, under the Web Vitals of the whole
/// site (the board's card until #620; none when they could not be read)
/// and where people struggle
/// (`struggle`: `frictions.list` over its longest window, #1062; none
/// when the recordings could not be read), then the searches with no
/// result and the help asked for (`searches`, #1104), when there are any.
pub fn pages(
    p: &ProjectInfo<'_>,
    b: &Board,
    list: &[openlens_engine::PageStats],
    vitals: Option<&[openlens_engine::VitalReport]>,
    struggle: Option<&openlens_engine::commands::frictions::Frictions>,
    searches: Option<&openlens_engine::searches::Searches>,
    f: &Filters,
) -> Markup {
    let max = list.iter().map(|x| x.views).max().unwrap_or(1).max(1) as f64;
    let read = vitals.unwrap_or_default();
    let page_vitals = |path: &str| -> Vec<&openlens_engine::PageVital> {
        read.iter()
            .flat_map(|r| r.worst_pages.iter())
            .filter(|v| v.path == path)
            .collect()
    };
    // Where the slow first bytes of each page went (#971).
    let page_ttfb = |path: &str| -> Option<&openlens_engine::ttfb::PageTtfb> {
        read.iter()
            .filter_map(|r| r.ttfb.as_ref())
            .flat_map(|t| t.pages.iter())
            .find(|t| t.path == path)
    };
    // A column empty on every row is left out (no scroll or click
    // tracking received yet), and one line under the table says why.
    let scroll = list.iter().any(|pg| pg.median_scroll >= 0.0);
    let clicks = list.iter().any(|pg| !pg.hotspots.is_empty());
    let measured = list
        .iter()
        .any(|pg| !page_vitals(&pg.path).is_empty() || page_ttfb(&pg.path).is_some());
    let mut cols = vec![
        Col::Shown("Page"),
        Col::Shown("Views"),
        Col::Num("All visitors"),
    ];
    if scroll {
        cols.extend([Col::Num("Reach half"), Col::Num("Reach the end")]);
    }
    if clicks {
        cols.extend([Col::Shown("Most clicked"), Col::Num("Rage clicks")]);
    }
    if measured {
        cols.push(Col::Shown("Web Vitals"));
    }
    cols.push(Col::Hidden("Heatmap"));
    let missing: Vec<&str> = [(scroll, "scroll depth"), (clicks, "clicks")]
        .into_iter()
        .filter_map(|(seen, what)| (!seen).then_some(what))
        .collect();
    layout_in(
        "Pages",
        Some(p),
        context_bar(p.id, b, f, "/pages", false),
        html! {
            div.heading { div { h1 { "Pages" } p.muted { "How far people scroll, what they click, where they get frustrated. Last 30 days; Web Vitals: p75 over 7 days, on the pages with the most slow measurements." } } }
            (crate::vitals::web_vitals(p.id, f, vitals))
            (crate::struggle::section(
                p.id,
                openlens_engine::frictions::MAX_DAYS,
                struggle.map(|x| (x.groups.as_slice(), x.sample.kept)),
                STRUGGLE_ROWS,
                &format!("No recorded session in the last {} days: with session replay on, this shows where people struggle.", openlens_engine::frictions::MAX_DAYS),
            ))
            @if let Some(x) = searches { (crate::searches::section(x, true, &f.tz)) }
            @if list.is_empty() {
                @let install = format!("/p/{}/settings/install", p.id);
                (empty_state("route", "No page views yet: they arrive as soon as the SDK runs on a page.", Some(("Check the install", install.as_str()))))
            } @else {
                (crate::tables::TableCard {
                    label: "Pages",
                    head: html! {},
                    cols: &cols,
                    body: html! { @for pg in list {
                        @let rage: i64 = pg.hotspots.iter().map(|h| h.rage).sum();
                        tr {
                            (crate::tables::path_cell(Some(&pg.path)))
                            td.views { (crate::board::bar_with(pg.views as f64 / max, &compact(pg.views))) }
                            td.num { (compact(pg.all_visitors)) }
                            @if scroll && pg.median_scroll >= 0.0 {
                                td.num { (pct(pg.reach_half)) }
                                td.num { (pct(pg.reach_end)) }
                            } @else if scroll {
                                td.num.muted { "—" }
                                td.num.muted { "—" }
                            }
                            @if clicks {
                            td { @match pg.hotspots.first() {
                                Some(h) => { (h.label) " " span.muted { "(" (compact(h.clicks)) ")" } },
                                None => span.muted { "—" },
                            } }
                            td.num { @if rage > 0 { span.status.bad { (icon("alert")) (compact(rage)) } } @else { span.muted { "0" } } }
                            }
                            @if measured {
                            td.vitals { @let vs = page_vitals(&pg.path);
                                @let slow_ttfb = page_ttfb(&pg.path);
                                @if vs.is_empty() && slow_ttfb.is_none() { span.muted { "—" } }
                                @for v in vs {
                                    span class={ "vital " (match v.rating { "good" => "good", "poor" => "bad", _ => "warn" }) } title={ (v.samples) " measurements" } {
                                        (v.name) " " (openlens_engine::vitals::show(&v.name, v.p75))
                                    }
                                    " "
                                }
                                @if let Some((t, part)) = slow_ttfb.and_then(|t| Some((t, t.breakdown.leading()?))) {
                                    span.small.muted title=(t.sentence()) {
                                        "Slow first byte: " (openlens_engine::ttfb::short(part))
                                    }
                                }
                            }
                            }
                            td { a.btn.sm href=(heatmap_href(p.id, &pg.path, f)) { (icon("spark")) "Heatmap" } }
                        }
                    } },
                    foot: html! {
                        @if !missing.is_empty() {
                            // The pager's bar: a muted line under the table.
                            p.pager { "No " (missing.join(" or ")) " received yet; the browser SDK's auto-capture sends them." }
                        }
                    },
                }
                .render())
            }
        },
    )
}

/// Where an error group was raised (#624): a tag.
fn origin_tag(server: bool) -> Markup {
    html! {
        @if server {
            span.tag.tone-accent title="Raised on a server, sent by a server SDK" { (icon("code")) "Server" }
        } @else {
            span.tag.tone-info title="Raised in the browser" { (icon("globe")) "Browser" }
        }
    }
}

/// The browser sessions of a server error group (#624): a replay link
/// when the session was recorded, else its user; or why there are none.
fn linked_sessions(pid: &str, g: &openlens_engine::ErrorGroup) -> Markup {
    html! {
        @if g.linked.is_empty() {
            span.muted.small { "No browser session linked: the requests carried no OpenLens session and no trace id the browser also sent." }
        } @else {
            span.small { "Browser sessions: " }
            @for (i, s) in g.linked.iter().enumerate() {
                @if i > 0 { ", " }
                @if s.replay {
                    a.small href={ "/p/" (pid) "/replays/" (url_enc(&s.session)) "?at=" (url_enc(&s.last_seen)) } title="Replay this session" {
                        (icon("play")) " " (s.user.as_deref().unwrap_or("Replay"))
                    }
                } @else {
                    span.small.mono title="Not recorded" { (s.user.as_deref().unwrap_or(s.session.get(..8).unwrap_or(&s.session))) }
                }
                @if s.interrupted {
                    span.small.muted title="Linked only through requests the visitor interrupted: the page was hidden or the request aborted" { " (interrupted by the visitor)" }
                }
            }
        }
    }
}

/// Error groups, most users first, of one origin or all (#624).
pub fn errors(
    p: &ProjectInfo<'_>,
    b: &Board,
    groups: &[openlens_engine::ErrorGroup],
    original: &[Option<openlens_errors::Original>],
    f: &Filters,
    origin: openlens_engine::Origin,
    backend: ErrorsBackend<'_>,
) -> Markup {
    use openlens_engine::Origin;
    let list = |v: &[(String, i64)]| {
        v.iter()
            .map(|(k, n)| format!("{k} ({n})"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let action = match origin {
        Origin::All => "/errors".to_owned(),
        o => format!("/errors?origin={}", o.as_str()),
    };
    let origin_href = |o: Origin| match o {
        Origin::All => crate::explore::filtered_href(p.id, "/errors", f, &[]),
        o => crate::explore::filtered_href(p.id, "/errors", f, &[("origin", o.as_str())]),
    };
    let none = match origin {
        Origin::All => "No errors in the last 30 days. Nice.",
        Origin::Browser => "No browser errors in the last 30 days.",
        Origin::Server => {
            "No server errors in the last 30 days. A server SDK sends them (see sdk/SERVER.md)."
        }
    };
    layout_in(
        "Errors",
        Some(p),
        context_bar(p.id, b, f, &action, false),
        html! {
            div.heading {
                div { h1 { "Errors" } p.muted { "Uncaught errors grouped by cause, most users first, last 30 days. A server error links to the browser sessions that made the request." } }
            }
            nav.section-tabs aria-label="Origin" {
                @for (o, label) in [(Origin::All, "All"), (Origin::Browser, "Browser"), (Origin::Server, "Server")] {
                    a href=(origin_href(o)) aria-current=[(o == origin).then_some("page")] { (label) }
                }
            }
            @if groups.is_empty() {
                (empty_state("alert", none, None))
            } @else {
                (crate::tables::TableCard {
                    label: "Error groups",
                    head: html! {},
                    cols: &[
                        Col::Shown("Error"), Col::Num("Users"), Col::Num("Sessions"), Col::Num("Times"),
                        Col::Shown("Roles"), Col::Shown("Releases"), Col::Shown("Where"), Col::Shown("Last seen"),
                        Col::Shown("Last user"), Col::Hidden("Replay"),
                    ],
                    body: html! { @for (i, g) in groups.iter().enumerate() {
                        tr {
                            th scope="row" {
                                span.ev.ev-error title="Error" { (icon("alert")) span.sr-only { "Error: " } (g.sample.chars().take(160).collect::<String>()) }
                                " " (origin_tag(g.server))
                                br;
                                @if g.server { (linked_sessions(p.id, g)) br; }
                                @if let Some(Some(o)) = original.get(i) {
                                    span.small.mono title="Resolved with the release's source map" {
                                        (icon("route")) " " (o.source) ":" (o.line) @if let Some(n) = &o.name { " · " (n) }
                                    }
                                } @else {
                                    @let place = g.fingerprint.rsplit(" @ ").next().unwrap_or("");
                                    @if place != "?" { span.muted.small.mono { (place) } }
                                }
                            }
                            td.num { strong { (compact(g.users)) } }
                            td.num { (compact(g.sessions)) }
                            td.num.muted { (compact(g.count)) }
                            td.small { (list(&g.roles)) }
                            td.small { (list(&g.releases)) }
                            td.path { (list(&g.places)) }
                            td.when.muted { (local_time(&g.last_seen, &f.tz, false)) }
                            td { @if let Some(u) = &g.last_user { (crate::tables::user_cell(p.id, u)) } }
                            td { @if let Some(s) = &g.last_session {
                                a.icon-link href={ "/p/" (p.id) "/replays/" (url_enc(s)) "?at=" (url_enc(&g.last_seen)) } title="Replay the latest occurrence" aria-label="Replay the latest occurrence" { (icon("play")) }
                            } }
                        }
                    } },
                    foot: html! { div.pager { span { (groups.len()) (if groups.len() == 1 { " group" } else { " groups" }) " · most users first · times in " (f.tz) } } },
                }
                .render())
            }
            @if !backend.unread.is_empty() {
                p.alert role="alert" { "Could not be read now: " (backend.unread.join(", ")) "." }
            }
            @if let Some(r) = backend.failed.filter(|r| origin != Origin::Server && r.failed + r.interrupted > 0) {
                (failed_requests(r, &f.tz))
            }
            @if let Some(r) = backend.routes.filter(|r| !r.routes.is_empty()) {
                (server_routes(p.id, r))
            }
            @if let Some(d) = backend.dependencies {
                (crate::dependencies_table::dependencies(d))
            }
        },
    )
}

/// The browser's failed requests on the Errors page (#971): the real
/// failures, and apart those the visitor interrupted, which are not errors.
/// The real ones split by whether the server saw them (#959), with the
/// latest traced ones.
fn failed_requests(r: &openlens_engine::FailedRequests, tz: &str) -> Markup {
    html! {
        section.card { p {
            (icon("globe")) " Browser: " strong { (compact(r.failed)) }
            (if r.failed == 1 { " failed request" } else { " failed requests" })
            " (" (compact(r.failed_users)) (if r.failed_users == 1 { " user" } else { " users" }) ") over the last 30 days."
            @if r.interrupted > 0 {
                " " span.muted {
                    (compact(r.interrupted)) " more interrupted by the visitor ("
                    (compact(r.interrupted_users)) (if r.interrupted_users == 1 { " user" } else { " users" })
                    "): the page was hidden or the request aborted. Not counted as errors."
                }
            }
        }
        @if !r.recent.is_empty() {
            (reach_split(&r.reach, &r.recent, tz))
        } }
    }
}

/// Whether the server saw the browser's failed requests (#959, D-157):
/// never received (the network or the device), received, unknown; then
/// the latest traced ones with the server's side when it kept one.
fn reach_split(
    s: &openlens_engine::ReachSplit,
    recent: &[openlens_engine::reach::read::Classified],
    tz: &str,
) -> Markup {
    use openlens_engine::reach::{Reach, Why};
    let why = |w: Option<Why>| match w {
        Some(Why::NoTrace) => "unknown: no trace id",
        Some(Why::NotARoute) => "unknown: not a route the server SDK counts",
        Some(Why::NoFilter) => "unknown: no server filter for that time",
        Some(Why::Saturated) => "unknown: the server's filter was full",
        Some(Why::Restart) => "unknown: a server process restarted then",
        Some(Why::TooRecent) => "unknown: too recent, check again in a few minutes",
        None => "unknown",
    };
    html! {
        p {
            "Did the server see them? "
            strong { (compact(s.not_received)) } " never reached it ("
            (compact(s.not_received_users)) (if s.not_received_users == 1 { " user" } else { " users" })
            "): the network or the device, not the app. "
            strong { (compact(s.received)) } " reached it (probably). "
            span.muted { (compact(s.unknown)) " unknown." }
            @if s.capped { " " span.muted { "Only the latest traced requests were checked." } }
        }
        table.small {
            thead { tr { th { "When" } th { "Request" } th { "Browser got" } th { "Server" } } }
            tbody {
                @for c in recent {
                    tr {
                        td.when.muted { (local_time(&c.time, tz, true)) }
                        td.path { (c.method.as_deref().unwrap_or("")) " " (c.path.as_deref().unwrap_or("?")) }
                        td.num { @if c.status == 0 { "no response" } @else { (c.status) } }
                        td {
                            @match c.reach {
                                Reach::NotReceived => strong { "never reached the server" },
                                Reach::Received => {
                                    "received (probably)"
                                    @if let Some(x) = &c.server {
                                        span.muted { ": " (x.route) " answered " (x.status) " in " (format!("{:.0} ms", x.ms)) }
                                    }
                                },
                                Reach::Unknown => span.muted { (why(c.why)) },
                            }
                            br; code.small title="Trace id: select it to copy" { (c.trace_id) }
                        }
                    }
                }
            }
        }
    }
}

/// The server routes on the Errors page (#594): one line and a link, the
/// table lives on Quality › Routes (#622).
fn server_routes(pid: &str, r: &openlens_engine::commands::routes::Routes) -> Markup {
    html! {
        section.card { p {
            (icon("route")) " Server: " strong { (pct(r.errors as f64 / r.requests.max(1) as f64)) }
            " of " (compact(r.requests)) " requests answered 5xx over the last " (r.days) " days"
            ". " a href={ "/p/" (pid) "/routes" } { "Routes →" }
        } }
    }
}

/// What each replay row shows besides its recording.
#[derive(Debug, Clone, Copy)]
pub struct ReplayRows<'a> {
    /// Comments per session.
    pub comments: &'a [(String, i64)],
    /// Frictions and errors per session, when derived already (#1061).
    pub tallies:
        &'a std::collections::BTreeMap<String, openlens_engine::session_digest::story::Tally>,
}

/// Recorded sessions, most recent or most active first, optionally only
/// those with more than some active time (#404).
pub fn replays(
    p: &ProjectInfo<'_>,
    list: &[openlens_replay::Summary],
    who: Option<&str>,
    view: openlens_replay::View,
    tz: &str,
    rows: ReplayRows<'_>,
    rate: &openlens_engine::ReplayRate,
) -> Markup {
    let ReplayRows { comments, tallies } = rows;
    let min_minutes = view.min_active_secs / 60;
    let cols = [
        Col::Shown("Started"),
        Col::Shown("User"),
        Col::Shown("Frictions"),
        Col::Num("Active time"),
        Col::Num("Size"),
        Col::Num("Comments"),
        Col::Hidden("Play"),
    ];
    // (UTC start as `local_time` reads it, the recording).
    let rows: Vec<(String, &openlens_replay::Summary)> = list
        .iter()
        .map(|r| (r.started.format("%Y-%m-%d %H:%M:%S").to_string(), r))
        .collect();
    let row = |(_, r): &(String, &openlens_replay::Summary), time: &str| {
        let secs = (r.updated - r.started).num_seconds().max(0) as f64;
        html! {
            tr {
                td.when.muted { (time) }
                td { a.mono href=(crate::replay_story::list_href(p.id, Some(&r.distinct_id), view)) title="Only this user's recordings" { (r.distinct_id) } }
                // Counted once derived (D-155); a row not derived yet is left blank.
                td.tallies { @if let Some(t) = tallies.get(&r.session_id) { (crate::replay_story::tally_tags(t)) } }
                td.num { @match r.active_secs {
                    Some(a) if (a as f64) + 60.0 < secs => { (duration(a as f64)) " active" br; span.muted.small { "open " (duration(secs)) } }
                    Some(a) => { (duration(a.max(1) as f64)) }
                    None => { (duration(secs)) }
                } }
                td.num.muted { (compact((r.bytes / 1024) as i64)) " kB" }
                td.num { @match comments.iter().find(|(s, _)| *s == r.session_id) {
                    Some((_, n)) => { (n) span.sr-only { " comments" } },
                    None => span.muted { "—" },
                } }
                td { a.btn.sm href={ "/p/" (p.id) "/replays/" (url_enc(&r.session_id)) } { (icon("play")) "Play" } }
            }
        }
    };
    // Day groups only when the rows are in time order.
    let body = if view.by_active {
        html! { @for x in &rows { (row(x, &local_time(&x.0, tz, false))) } }
    } else {
        crate::tables::day_rows(&rows, |x| x.0.as_str(), tz, cols.len(), row)
    };
    layout(
        "Replays",
        Some(p),
        html! {
            div.heading {
                div {
                    h1 { "Replays" }
                    p.muted {
                        "Recorded sessions, " (if view.by_active { "most active first" } else { "most recent first" }) ". Inputs are always masked."
                    }
                    p.muted { "Frictions are dead clicks, rage clicks, U-turns and corrected fields. A row shows them once its recording has been read for the board's insights or the frictions tool, and stays blank until then." }
                    p.muted { (rate_reason(rate)) }
                }
            }
            form.card.refine method="get" action={ "/p/" (p.id) "/replays" } aria-label="Sort and filter" data-autosubmit {
                @if let Some(w) = who { input type="hidden" name="u" value=(w); }
                label { "Sort"
                    select name="sort" {
                        option value="recent" selected[!view.by_active] { "Most recent first" }
                        option value="active" selected[view.by_active] { "Most active first" }
                    }
                }
                label { "More than (min active)"
                    input type="number" name="active" min="0" max="1440" step="1" value=[(min_minutes > 0).then_some(min_minutes)] placeholder="0";
                }
                button type="submit" { "Show" }
            }
            @if let Some(w) = who {
                p.active-filters { "Only " strong { (w) } a href=(crate::replay_story::list_href(p.id, None, view)) aria-label="Show everyone" { "Show everyone ×" } }
            }
            @if list.is_empty() {
                @if min_minutes > 0 {
                    @let text = format!("No recording has more than {min_minutes} min of active time: lower it to see shorter sessions.");
                    @let all = format!("/p/{}/replays", p.id);
                    (empty_state("play", &text, Some(("Show every recording", all.as_str()))))
                } @else {
                    @let install = format!("/p/{}/settings/install", p.id);
                    (empty_state("play", "No recordings yet: the SDK records sessions once a page has loaded, and they show up here within seconds.", Some(("Check the install", install.as_str()))))
                }
            } @else {
                (crate::tables::TableCard {
                    label: "Recorded sessions",
                    head: html! {},
                    cols: &cols,
                    body,
                    foot: crate::tables::pager(&format!("{} recording{} · times in {}", list.len(), if list.len() == 1 { "" } else { "s" }, tz_label(tz)), &[]),
                }
                .render())
            }
        },
    )
}

/// Why sessions are recorded at the current rate (#327, D-035).
fn rate_reason(r: &openlens_engine::ReplayRate) -> String {
    let budget = r.budget;
    let triggers = "plus every session with an error or a rage click";
    if r.rate < 1.0 {
        let share = pct(r.rate);
        format!(
            "{budget} recordings a day budget: {share} of yesterday's {} active users, {triggers}.",
            crate::compact(r.active_users)
        )
    } else if r.day.is_empty() {
        format!(
            "Every session is recorded until a day of activity is counted. Above {budget} active users a day, a share is recorded, {triggers}."
        )
    } else {
        format!(
            "Every session is recorded: yesterday's {} active users fit the {budget} recordings a day budget. Above it, a share is recorded, {triggers}.",
            crate::compact(r.active_users)
        )
    }
}

/// The replay player page. The player script (rrweb Replayer, MIT) is the
/// only script the dashboard serves (D-011). `comments` is none when they
/// cannot be read.
pub fn player(
    p: &ProjectInfo<'_>,
    session: &str,
    at: Option<&str>,
    t: Option<u64>,
    comments: Option<&[openlens_meta::ReplayComment]>,
    viewer: RowActions<'_>,
    view: &crate::ReplayView<'_>,
) -> Markup {
    use crate::replay_story as story;
    let (unread, comments) = (comments.is_none(), comments.unwrap_or_default());
    let who = view
        .recordings
        .iter()
        .find(|r| r.session_id == session)
        .map(|r| r.distinct_id.as_str());
    let base = format!("/p/{}/replays/{}", p.id, url_enc(session));
    let may_delete = |c: &openlens_meta::ReplayComment| {
        viewer
            .me
            .is_some_and(|(id, admin)| admin || id == c.user_id)
    };
    // `?confirm=delete&item=<id>`: the dialog deleting that comment (#681).
    let deleting = comments.iter().find(|c| {
        may_delete(c) && Pending::asks(viewer.pending, Confirm::Delete, &c.id.to_string())
    });
    let data: Vec<serde_json::Value> = comments
        .iter()
        .map(|c| serde_json::json!({ "id": c.id, "ms": c.at_ms, "body": c.body, "author": c.author }))
        .collect();
    let data = serde_json::Value::Array(data).to_string();
    // The trail ends on the person (#1061): `… › Replays › u276`.
    let mut crumbs = crate::shell::Crumbs::of("Replays", Some(p));
    if let Some(last) = crumbs.0.last_mut() {
        last.1 = Some(format!("/p/{}/replays", p.id));
    }
    crumbs.0.push((who.unwrap_or(session).to_owned(), None));
    crate::shell::layout_with(
        "Replay",
        Some(p),
        &crumbs,
        html! {
            (story::header(p, who.unwrap_or("A visitor"), view, session))
            link rel="stylesheet" href=(crate::player_css_href());
            div.replay-grid {
                section.card.replay-main aria-label="Recording (masked inputs)" {
                    div #ol-player data-src={ (base) "/events.json" } data-timeline={ (base) "/timeline.json" } data-at=[at] data-t=[t] data-comments=(data) data-frictions=[story::markers(view)] {
                        p.muted { "Loading the recording…" }
                    }
                }
                (story::panel(&base, view))
            }
            (story::same_error(p, view))
            section.card.wide.comments {
                h2.violet { (icon("idea")) "Comments" span.muted.small { " · pinned to a moment" } }
                @if unread { p.muted.small { "The comments cannot be read right now." } }
                @else if comments.is_empty() { p.muted.small { "None yet. Pause where something happens and say what you see." } }
                @else {
                    ol.comment-list {
                        @for c in comments {
                            li id={ "c" (c.id) } {
                                a.ol-c-at href={ (base) "?t=" (c.at_ms) "#c" (c.id) } data-t=(c.at_ms) { (duration(c.at_ms as f64 / 1000.0)) }
                                " "
                                span.comment-body { (c.body) }
                                span.muted.small { " — " (c.author) " · " (local_time(&c.created_at, view.tz, false)) }
                                @if may_delete(c) {
                                    " "
                                    a.btn.ghost href=(crate::detail::confirm_item_href(&base, Confirm::Delete, &c.id.to_string())) aria-label="Delete this comment" { "Delete…" }
                                }
                            }
                        }
                    }
                }
                form #ol-comment.comment-form method="post" action={ (base) "/comments" } {
                    input type="hidden" name="at" value=(t.unwrap_or(0));
                    label for="ol-comment-body" { "Comment at the current moment" }
                    textarea #ol-comment-body name="body" required maxlength="2000" rows="2" placeholder="The form error shows here" {}
                    button type="submit" { "Add" }
                }
            }
            script src=(crate::player_js_src()) defer {}
            @if let Some(c) = deleting {
                (crate::detail::word_dialog("Delete this comment?", html! { "“" (c.body) "” leaves the recording." },
                    &format!("{base}/comments/{}/delete", c.id), Confirm::Delete, "Delete", &base))
            }
        },
    )
}

#[cfg(test)]
mod tests {
    /// Just before midnight UTC is the next day in Paris.
    #[test]
    fn a_comment_has_the_day_of_the_reader() {
        let c = openlens_meta::ReplayComment {
            id: 1,
            session: "s1".into(),
            at_ms: 0,
            user_id: "owner".into(),
            author: "owner".into(),
            body: "Here".into(),
            created_at: "2026-11-01T23:30:00.5+00:00".into(),
        };
        let page = |tz: &str, comments: Option<&[openlens_meta::ReplayComment]>| {
            let view = crate::ReplayView {
                recordings: &[],
                digest: Err("not read"),
                tz,
            };
            let p = crate::ProjectInfo {
                id: "d",
                name: "D",
                key: "k",
            };
            let viewer = crate::RowActions {
                me: None,
                pending: None,
            };
            super::player(&p, "s1", None, None, comments, viewer, &view).into_string()
        };
        let one = Some(std::slice::from_ref(&c));
        assert!(page("UTC", one).contains("2026-11-01"));
        // The player writes its own clock from it.
        assert!(page("UTC", one).contains("data-t=\"0\""));
        assert!(page("Europe/Paris", one).contains("2026-11-02"));
        // Comments that cannot be read are not "none".
        assert!(page("UTC", Some(&[])).contains("None yet"));
        assert!(!page("UTC", None).contains("None yet"));
    }

    #[test]
    fn the_rate_reason_names_the_budget_in_force() {
        let floor = openlens_engine::replay_rate::DAILY_BUDGET;
        let r = openlens_engine::ReplayRate {
            rate: 0.5,
            active_users: 10_000,
            day: "2026-11-26".into(),
            budget: floor * 3,
            sample_rate: 0.2,
        };
        let why = super::rate_reason(&r);
        assert!(why.contains(&r.budget.to_string()), "{why}");
        assert!(!why.contains(&format!("{floor} recordings")), "{why}");
    }
}
