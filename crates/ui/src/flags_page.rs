//! The Flags page and the form of one flag.

use openlens_engine::commands::flags::{Difference, Effect, Effects, Listed, NoEffect};

use super::*;
use crate::draw::Tone;
use crate::list_cells::{Column, bar_cell, cell, count_of, names, on_off, switch_button, switched};
use crate::rows::{SettingRow, line_title, link_line, setting_rows, state};

/// What is known of what the flags change.
#[derive(Debug, Clone, Copy)]
pub enum FlagEffects<'a> {
    /// Being read: the list goes out before it.
    Comparing,
    /// Read.
    Read(&'a Effects),
    /// It could not be read.
    Unread,
}

/// What the Flags page shows.
#[derive(Debug, Clone, Copy)]
pub struct FlagsView<'a> {
    /// The flags, by key.
    pub flags: &'a [Listed],
    /// What each changes.
    pub effects: FlagEffects<'a>,
    /// An admin or an App maintainer; anyone else reads the list without its
    /// switches.
    pub may_change: bool,
    /// The reader's time zone.
    pub tz: &'a str,
}

const PEOPLE: Column<'static> = ("People who get it", true);
const EFFECT: Column<'static> = ("Effect", true);

/// "+8 points": a difference of two shares, with a decimal under one point.
fn points(by: f64) -> String {
    let p = by * 100.0;
    let sign = if p < 0.0 { "\u{2212}" } else { "+" };
    let p = p.abs();
    if p < 1.0 {
        format!("{sign}{p:.1} points")
    } else {
        format!("{sign}{p:.0} points")
    }
}

/// A difference in words. It has a direction only when its 95% range leaves
/// out zero.
fn difference(d: &Difference) -> Markup {
    let tone = if d.low > 0.0 {
        Tone::Better
    } else if d.high < 0.0 {
        Tone::Worse
    } else {
        return state("Too close to call", Tone::Close);
    };
    state(&format!("{} finished", points(d.by)), tone)
}

/// Why a flag has no difference, in words.
fn no_effect(x: &Listed, e: &Effect) -> String {
    match e.why_none {
        Some(NoEffect::Variants) => {
            format!(
                "{}, on its page",
                count_of(e.variants as i64, "variant", "variants")
            )
        }
        Some(NoEffect::NobodyWith) if x.dates.never_on => "Never on".into(),
        Some(NoEffect::NobodyWith) => "Nobody with it".into(),
        Some(NoEffect::NobodyWithout) => "Nobody without it yet".into(),
        Some(NoEffect::NothingToCompare) => "Nothing to compare yet".into(),
        Some(NoEffect::Unread) | None => "Not read".into(),
    }
}

/// What a flag changes, in one cell.
fn effect(x: &Listed, effects: FlagEffects<'_>) -> Markup {
    let read = match effects {
        FlagEffects::Comparing => return html! { span.muted { "Being compared" } },
        FlagEffects::Unread => None,
        FlagEffects::Read(all) => all.flags.iter().find(|e| e.flag == x.flag.key),
    };
    let Some(e) = read else {
        return html! { span.muted { "Not read" } };
    };
    html! {
        @match &e.finished {
            Some(d) => {
                (difference(d))
                @if !e.random_split { " " span.muted.small { "Not a random split" } }
            }
            None => span.muted { (no_effect(x, e)) },
        }
    }
}

fn flag_line(pid: &str, x: &Listed, v: &FlagsView<'_>) -> Markup {
    let f = &x.flag;
    let share = f64::from(f.rollout.min(100)) / 100.0;
    let line = link_line(
        &format!("/p/{pid}/flags-edit?key={}", url_enc(&f.key)),
        html! {
            (line_title(&f.key, &f.description))
            (bar_cell(PEOPLE.0, &format!("{}%", f.rollout), share, Tone::Use))
            (cell(EFFECT, effect(x, v.effects)))
        },
    );
    let switch = if v.may_change {
        // What it changes: refused if it is another flag by then (D-351).
        switch_button(
            &format!("/p/{pid}/flags/{}", url_enc(&f.key)),
            "enabled",
            f.enabled,
            &format!("Flag {}", f.key),
            html! { input type="hidden" name="seen" value=(x.mark); },
        )
    } else {
        on_off(f.enabled)
    };
    switched(line, switch)
}

/// The flag that everyone has had for the longest time.
fn everyone_has_it(v: &FlagsView<'_>) -> Markup {
    let first = v
        .flags
        .iter()
        .filter_map(|x| Some((x.dates.everyone_since.as_deref()?, &x.flag.key)))
        .min();
    let Some((since, key)) = first else {
        return html! {};
    };
    let at = local_time(since, v.tz, false);
    let day = at.get(..10).unwrap_or(&at);
    list_sentence(html! {
        strong { code { (key) } } " has reached everyone since " (crate::days_read(day, day))
        ". Its old version may still be in the code."
    })
}

/// The flags of a project, one line each (#551, #1397). Agents create most of
/// them with the code that checks them. While the effects are read, the list
/// is in the panel that the whole page takes the place of (D-073).
pub fn flags(p: &ProjectInfo<'_>, v: &FlagsView<'_>) -> Markup {
    let comparing = matches!(v.effects, FlagEffects::Comparing);
    let content = flags_content(p, v, comparing);
    layout(
        "Flags",
        Some(p),
        html! { @if comparing { div.list-waiting { (content) } } @else { (content) } },
    )
}

/// `comparing`: without the ⓘ, whose ids the whole page holds too.
fn flags_content(p: &ProjectInfo<'_>, v: &FlagsView<'_>, comparing: bool) -> Markup {
    let on = v.flags.iter().filter(|x| x.flag.enabled).count();
    let new = html! {
        @if v.may_change { a.btn.primary href={ "/p/" (p.id) "/flags-edit" } { (icon("plus")) "New flag" } }
    };
    html! {
        (page_head(&PageHead {
            title: "Flags",
            about: (!comparing).then(|| html! {
                "Show a change to some people first, compare, then decide. An agent creates a flag with the code that checks it."
            }),
            line: html! { @if !v.flags.is_empty() { (on) " on, " (v.flags.len() - on) " off." } },
            actions: if v.flags.is_empty() { html! {} } else { new.clone() },
        }))
        @if v.flags.is_empty() {
            section.card.empty aria-labelledby="no-flags" {
                (crate::tables::empty_art())
                div {
                    h2 #no-flags { "No flags yet" }
                    p { "Your agent creates them together with the code that checks them, for example:" }
                    pre.snippet { code { "openlens-cli flags set new-editor --rollout 10" } }
                    div.actions { (new) }
                }
            }
        } @else {
            section.card {
                div.title-row {
                    h2 { "All flags" }
                    @if !comparing {
                        (crate::glossary::bubble("flags-list", "this list", html! {
                            "The bar is the share of people who get it. The effect is the share of tasks finished in the sessions with the flag, less the share in the others, over the last 30 days in production. "
                            "It is too close to call when its 95% range holds zero. When a flag names roles, accounts or rules, chance does not choose who gets it: another difference between these people may explain the effect."
                        }))
                    }
                }
                @if matches!(v.effects, FlagEffects::Unread) {
                    p.muted { "The effects could not be read now. The flags are as they are." }
                }
                (everyone_has_it(v))
                (switched(names("Flag", &[PEOPLE, EFFECT]), html! { span.muted.small aria-hidden="true" { "State" } }))
                @for x in v.flags { (flag_line(p.id, x, v)) }
            }
        }
    }
}

/// Who gets a flag, for a reader who may not change it.
fn who_gets(f: &openlens_flags::Flag) -> Markup {
    let row = |label: &'static str, value: Markup| SettingRow {
        label,
        value,
        note: "",
        action: html! {},
    };
    let mut rows = vec![
        row("State", on_off(f.enabled)),
        row("People who get it", html! { (f.rollout) "%" }),
        row(
            "Roles",
            html! {
                @if f.roles.is_empty() { "Every role" } @else { (f.roles.join(", ")) }
            },
        ),
    ];
    if !f.accounts.is_empty() {
        let n = count_of(f.accounts.len() as i64, "account", "accounts");
        rows.push(row("Always on for", html! { (n) }));
    }
    if !f.rules.is_empty() {
        rows.push(row(
            "Rules",
            html! {
                ul.plain-list { @for r in &f.rules { li { code { (r) } } } }
            },
        ));
    }
    setting_rows(&rows)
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
                section.card {
                    @if let Some(f) = flag { (who_gets(f)) }
                    p.muted { "Admins and App maintainers create and change flags." }
                }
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

#[cfg(test)]
#[path = "flags_page_tests.rs"]
mod tests;
