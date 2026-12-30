//! The Flags page and the form of one flag.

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
