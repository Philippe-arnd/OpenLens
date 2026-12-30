//! The *Alert rules* page (#1140, D-201): what is watched, in plain words,
//! who decided it and why, what each rule last said, its history with an
//! *Undo*, and the drafts. Every change posts to a form over the same
//! engine commands the agent uses. No script: folds are `details`, and
//! trying a value on the history is a GET of the same form.

use crate::draw::Tone;
use crate::rows::{ListLine, line_title, list_line};
use crate::rule_dialog::{RuleForm, rule_dialog};
use crate::*;
use openlens_engine::commands::rules::{ChangeView, Declined, RuleView};
use openlens_engine::rules::drafts::{Draft, Drafts};
use openlens_engine::rules::pass::Outcome;
use openlens_engine::rules::replay::Replay;
use openlens_engine::rules::{Condition, State};

/// Which of the facts told without any rule are switched on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlwaysOn {
    /// The app does not answer.
    pub down: bool,
    /// Its certificate ends soon.
    pub cert: bool,
    /// Its availability target has no time left.
    pub budget_spent: bool,
}

/// What the page shows.
#[derive(Debug, Clone, Default)]
pub struct RulesPage<'a> {
    /// The rules stored, by key.
    pub rules: &'a [RuleView],
    /// The keys of those that cannot be read: nothing checks them.
    pub unreadable: &'a [String],
    /// The last changes of each rule, newest first, removed ones too.
    pub changes: &'a [ChangeView],
    /// The changes could not be read.
    pub changes_lost: bool,
    /// The drafts; none when the project wants no rule and nobody asked, or
    /// when they cannot be read.
    pub drafts: Option<&'a Drafts>,
    /// The drafts cannot be read.
    pub drafts_lost: bool,
    /// They are being read now.
    pub reading: bool,
    /// The project said that it wants no rule.
    pub declined: Option<&'a Declined>,
    /// Drafts made from the alerts an upgrade stopped, still to review.
    pub stopped: usize,
    /// Dismissed drafts were asked for too.
    pub dismissed: bool,
    /// The facts told without a rule; none when the settings cannot be read.
    pub always: Option<AlwaysOn>,
    /// The reader may change them.
    pub admin: bool,
    /// The reader's time zone.
    pub tz: &'a str,
    /// What was just done, for the message at the top.
    pub done: Option<&'a str>,
    /// Why the rules cannot be read, when only the form can show.
    pub rules_lost: Option<&'a str>,
    /// What OpenLens may do by itself; none when it is not read.
    pub orders: Option<&'a crate::OrdersView>,
    /// The rule being added or changed, in a dialog over the page.
    pub form: Option<&'a RuleForm<'a>>,
}

/// The alerts an upgrade stopped, until someone has decided on each draft
/// (#1143): shown on the board, the alert settings and the rules page.
pub(crate) fn stopped_notice(pid: &str, n: usize) -> Markup {
    let page = format!("/p/{}/rules?drafts=1#drafts", url_enc(pid));
    html! {
        @if n > 0 {
            p.alert role="status" {
                strong { @if n == 1 { "1 alert stopped with the upgrade." } @else { (n) " alerts stopped with the upgrade." } }
                " OpenLens no longer chooses what is abnormal for this app. Each one waits as a draft with its former values, and sends nothing until it is accepted. "
                a href=(page) { "Review the drafts" }
            }
        }
    }
}

fn when(t: i64, tz: &str) -> String {
    chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| {
        local_time(&d.format("%Y-%m-%d %H:%M:%S").to_string(), tz, false)
    })
}

fn base(p: &ProjectInfo<'_>) -> String {
    format!("/p/{}/rules", url_enc(p.id))
}

/// What the last check said, in words.
fn check_words(r: &RuleView, tz: &str) -> Option<String> {
    let c = r.check.as_ref().filter(|_| r.state == State::Active)?;
    let said = match c.outcome {
        Outcome::Ok => "nothing to report",
        Outcome::Firing => "the condition holds",
        Outcome::SmallSample | Outcome::NoData => "no verdict",
        Outcome::OutsideHours => "not watching now",
        Outcome::NotRead | Outcome::NotHeard => "not measured",
    };
    Some(format!("Checked {}: {said}, {}", when(c.at, tz), c.text))
}

/// The message after a change.
fn done_words(done: &str) -> Option<&'static str> {
    Some(match done {
        "saved" => "Rule saved.",
        "paused" => "Rule paused.",
        "resumed" => "The rule watches again.",
        "removed" => "Rule removed. Its history brings it back.",
        "restored" => "Change undone.",
        "dismissed" => "Suggestion dismissed.",
        "declined" => "Recorded: this project wants no rule.",
        _ => return None,
    })
}

/// A day in words: "18 December".
fn day(t: i64, tz: &str) -> String {
    let at = when(t, tz);
    let day = at.split(' ').next().unwrap_or(&at);
    crate::days_read(day, day)
}

/// How a rule stands, in words. Only an open alert has a colour, and
/// "Quiet" is said of a rule that was read, never of the others.
fn standing(r: &RuleView, tz: &str) -> (String, Tone) {
    let words = match (r.state, r.check.as_ref().map(|c| c.outcome)) {
        _ if r.firing => return ("Alert open".into(), Tone::Worse),
        (State::Paused, _) => match r.rule.paused_until {
            Some(t) => format!("Paused until {}", when(t, tz)),
            None => "Paused until someone resumes it".into(),
        },
        (State::Draft | State::Dismissed, _) => "Not watching".into(),
        (State::Active, None) => "Not checked yet".into(),
        (State::Active, Some(Outcome::Ok)) => "Quiet".into(),
        (State::Active, Some(Outcome::Firing)) => "Past the limit, not told yet".into(),
        (State::Active, Some(Outcome::OutsideHours)) => "Not watching now".into(),
        (
            State::Active,
            Some(Outcome::SmallSample | Outcome::NoData | Outcome::NotRead | Outcome::NotHeard),
        ) => "Not measured".into(),
    };
    (words, Tone::Quiet)
}

/// `n` things, in words.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The *Alert rules* page.
pub fn rules_page(p: &ProjectInfo<'_>, v: &RulesPage<'_>) -> Markup {
    let base = base(p);
    let mut live: Vec<&RuleView> = v
        .rules
        .iter()
        .filter(|r| matches!(r.state, State::Active | State::Paused))
        .collect();
    live.sort_by_key(|r| !r.firing);
    let watching = live.iter().filter(|r| r.state == State::Active).count();
    let open = live.iter().filter(|r| r.firing).count();
    layout(
        "Alert rules",
        Some(p),
        html! {
            (page_head(&PageHead {
                title: "Alert rules",
                about: Some(html! {
                    "What you want to be warned about, with your own limits. Only production is watched. OpenLens measures; you and your agent decide. Agents read and change the same rules with "
                    code { "alert_rules" } " and " code { "set_alert_rule" } "."
                }),
                line: html! {
                    (count(watching, "rule watches", "rules watch")) " production, "
                    (count(open, "alert is open", "alerts are open")) "."
                },
                actions: html! {
                    a.btn.ghost href={ "/p/" (p.id) "/settings/alerts" } { "Where alerts go" }
                    @if v.admin { a.btn.primary href={ (base) "/edit" } { "Add a rule" } }
                },
            }))
            @if let Some(m) = v.done.and_then(done_words) { (flash(m)) }
            (stopped_notice(p.id, v.stopped))
            (unreadable(&base, v))
            @if v.changes_lost {
                p.alert role="status" { "The history of the rules cannot be read now, so nothing can be undone or brought back here." }
            }
            @if let Some(why) = v.rules_lost { p.alert role="status" { "The rules cannot be read now: " (why) } }
            @else if live.is_empty() { (nothing(v)) }
            @else {
                section.card.wide.rules aria-labelledby="rules-h" {
                    h2 #rules-h { "Your rules" (crate::glossary::bubble("rules-i", "Your rules", html! {
                        "The bar is the value now, the mark is the limit. A rule warns when it passes its limit, and again when it comes back."
                    })) }
                    div.rules-head.muted.small aria-hidden="true" { span { "Warn me about" } span { "Now, and the limit" } span {} span { "Last alert" } }
                    div { @for r in &live { (rule(&base, r, v)) } }
                }
            }
            (drafts(&base, v))
            (always(p, v))
            @if let Some(o) = v.orders { (crate::orders::orders_section(p, o)) }
            (folded(&base, v))
            @if let Some(f) = v.form { (rule_dialog(&base, f, (v.orders.is_some_and(|o| f.known && o.uses(f.key)), f.known && paused(f.key, v)), &kept(&base, f.key, v))) }
        },
    )
}

/// Whether the stored rule `key` is paused now.
fn paused(key: &str, v: &RulesPage<'_>) -> bool {
    let of = |r: &RuleView| r.key == key && r.state == State::Paused;
    v.rules.iter().any(of)
}

/// What the dialog of a stored rule adds under its form; nothing for a new
/// rule.
fn kept(base: &str, key: &str, v: &RulesPage<'_>) -> Markup {
    let one = format!("{base}/{}", url_enc(key));
    let watched = |r: &&RuleView| matches!(r.state, State::Active | State::Paused);
    let stored = v.rules.iter().filter(watched).any(|r| r.key == key);
    html! {
        @if stored && v.admin {
            details.r-kept {
                summary { "Pause, remove or undo" }
                (pause_form(&one))
                div.s-act { (undo(&one, key, v)) }
                div { "History: " (history(key, v)) }
            }
        }
    }
}

/// The rules that cannot be read, each with the form that removes it.
fn unreadable(base: &str, v: &RulesPage<'_>) -> Markup {
    html! {
        @if !v.unreadable.is_empty() {
            section.card.table-card.wide aria-labelledby="unread-h" {
                h2 #unread-h { (icon("alert")) "Not watching: these rules cannot be read" }
                p.pad { "Nothing checks them, so they warn of nothing. Remove each one, then add it again." }
                ul.notice-list { @for key in v.unreadable { li {
                    div.notice-head { strong.mono { (key) } }
                    @if v.admin {
                        form.form-body method="post" action={ (base) "/" (url_enc(key)) "/remove" } {
                            div.form-grid { (reason_field("")) }
                            div.form-foot { button.btn.sm type="submit" { "Remove" span.sr-only { " " (key) } } }
                        }
                    }
                } } }
            }
        }
    }
}

/// *Always on*: what is told with no rule at all. The three that can be
/// switched off say how they stand.
fn always(p: &ProjectInfo<'_>, v: &RulesPage<'_>) -> Markup {
    let set = |f: fn(AlwaysOn) -> bool| v.always.map(f);
    let facts = [
        (
            "The app does not answer",
            "Checked every minute, when the app has an address.",
            set(|a| a.down),
        ),
        (
            "The certificate ends soon",
            "Told 14 days before a certificate expires.",
            set(|a| a.cert),
        ),
        (
            "A job fails or is late",
            "It reports a failure, or misses the schedule it declared.",
            Some(true),
        ),
        (
            "The uptime goal is missed",
            "Its time without an answer is used up, when Uptime has a goal.",
            set(|a| a.budget_spent),
        ),
        (
            "Something a goal protects gets worse",
            "The guardrail set with the goal is passed.",
            Some(true),
        ),
    ];
    html! {
        section.card.wide aria-labelledby="always-h" {
            div.section-head {
                h2 #always-h { "Always on" (crate::glossary::bubble("always-i", "Always on", html! {
                    "Facts, not choices: they need no rule. The first two and the uptime goal can be switched off."
                    @for (what, note, _) in &facts { br; strong { (what) } ": " (note) }
                })) }
                a.small href={ "/p/" (p.id) "/settings/alerts" } { "Alert settings" }
            }
            @if v.always.is_none() { p { "The alert settings cannot be read now, so three of them do not say whether they are on." } }
            ul.always {
                @for (what, _, on) in &facts {
                    li {
                        (icon(if *on == Some(true) { "check" } else { "minus" }))
                        span { (what) }
                        @match on { Some(true) => {}, Some(false) => span.muted { "Off" }, None => span.muted { "Not known now" } }
                    }
                }
            }
        }
    }
}

/// The card of a project without a rule.
fn nothing(v: &RulesPage<'_>) -> Markup {
    html! {
        section.card.wide aria-labelledby="none-h" {
            h2 #none-h { "No rule watches this project" }
            p.muted {
                "How long a silence matters and how many errors are too many is yours to choose. "
                @if v.admin { "Add a rule, start from a suggestion below, or ask your agent: it proposes rules from this app's own numbers." }
                @else { "An admin or an agent with a write token adds rules." }
            }
            @if let Some(d) = v.declined {
                p { "This project wants no rule: " (d.reason) span.muted.small { " · recorded by " (d.by) ", " (when(d.at, v.tz)) } }
            }
        }
    }
}

/// A one-button form that posts to `action`.
fn button(action: &str, label: &str, about: &str, class: &str, hidden: &[(&str, &str)]) -> Markup {
    html! {
        form method="post" action=(action) {
            @for (k, x) in hidden { input type="hidden" name=(k) value=(x); }
            button class=(class) type="submit" { (label) span.sr-only { " " (about) } }
        }
    }
}

/// The reason every change asks for.
fn reason_field(value: &str) -> Markup {
    html! {
        label.field { "Why"
            input type="text" name="reason" maxlength="500" required value=(value) placeholder="Too noisy at night";
            small { "Kept in the rule's history." }
        }
    }
}

/// What a rule watches, then its limit in words. A rule on silence is one
/// sentence.
fn title(r: &RuleView) -> Markup {
    let what = r.rule.measure.words(r.rule.subject.as_deref());
    let limit = r
        .words
        .strip_prefix(&what)
        .map(|rest| rest.trim_start_matches([':', ' ']));
    match limit {
        Some(rest) if !rest.is_empty() => {
            let mut said = rest.to_owned();
            if let Some(c) = said.get_mut(..1) {
                c.make_ascii_uppercase();
            }
            line_title(&what, &said)
        }
        _ => line_title(&r.words, ""),
    }
}

/// The value of the last check beside the limit, with the bar.
fn now(r: &RuleView) -> Markup {
    let tone = if r.firing { Tone::Worse } else { Tone::Use };
    html! {
        span.r-now {
            @match (&r.gauge, &r.no_gauge) {
                (Some(g), _) => {
                    strong.num { (g.value) }
                    (crate::bars::limit_bar(&r.words, (g.value_at, g.value.as_str()), (g.limit_at, g.limit.as_str()), tone))
                },
                (None, Some(why)) if r.check.is_some() && r.state == State::Active => span.muted.small { (why) },
                _ => span.muted.small { "No value now" },
            }
        }
    }
}

/// A rule: a line that opens on who set it, why, and its last check.
fn rule(base: &str, r: &RuleView, v: &RulesPage<'_>) -> Markup {
    let (words, tone) = standing(r, v.tz);
    let mut facts = vec![
        ("Why", html! { (r.reason) }),
        ("Set by", html! { (r.by) ", " (when(r.updated_at, v.tz)) }),
    ];
    if let Some(c) = check_words(r, v.tz) {
        facts.push(("Last check", html! { (c) "." }));
    }
    if let Some(t) = r.last_fired {
        facts.push(("Last alert", html! { (when(t, v.tz)) }));
    }
    if r.rule.min_sample > 0 {
        facts.push((
            "Sample",
            html! { "At least " (r.rule.min_sample) ", else it says nothing" },
        ));
    }
    if r.rule.wait_minutes > 0 {
        facts.push((
            "Told",
            html! { "After " (r.rule.wait_minutes) " min past the limit" },
        ));
    }
    if r.rule.urgent {
        facts.push(("Urgent", html! { "Quiet hours do not hold it" }));
    }
    let history = history(&r.key, v);
    if !history.0.is_empty() {
        facts.push(("History", history));
    }
    let id = format!("rule-{}", r.key);
    list_line(&ListLine {
        id: Some(&id),
        cells: html! {
            (title(r)) (now(r)) (crate::rows::state(&words, tone))
            span.r-last { @match r.last_fired { Some(t) => { span.sr-only { "Last alert " } (day(t, v.tz)) }, None => span.muted { "Never fired" } } }
        },
        facts,
        actions: html! { @if v.admin { (actions(base, r)) } },
        open: false,
    })
}

/// What an admin does with a rule.
fn actions(base: &str, r: &RuleView) -> Markup {
    let one = format!("{base}/{}", url_enc(&r.key));
    html! {
        a.btn.sm href={ (base) "/edit?key=" (url_enc(&r.key)) } { "Edit" span.sr-only { " " (r.key) } }
        @if r.state == State::Paused { (button(&format!("{one}/resume"), "Resume", &r.key, "btn sm", &[])) }
    }
}

/// Pause a rule, or remove it: both ask why.
fn pause_form(one: &str) -> Markup {
    html! {
        form.form-body method="post" action={ (one) "/pause" } {
            div.form-grid {
                (reason_field(""))
                label.field { "Pause for (minutes)"
                    input type="number" name="minutes" min="1" max="525600" placeholder="until resumed";
                }
            }
            div.form-foot {
                button.btn.sm type="submit" { "Pause" }
                button.btn.sm.ghost type="submit" formaction={ (one) "/remove" } { "Remove" }
            }
        }
    }
}

/// The changes of `key`, newest first, folded.
fn history(key: &str, v: &RulesPage<'_>) -> Markup {
    let changes: Vec<&ChangeView> = v.changes.iter().filter(|c| c.key == key).collect();
    html! {
        @if !changes.is_empty() {
            details {
                summary { (count(changes.len(), "change", "changes")) span.sr-only { " of " (key) } }
                ol.notice-updates { @for c in &changes { li {
                    strong { (c.action) } " by " (c.by) ", " (when(c.at, v.tz)) ": " (c.reason)
                    @if !c.moved.is_empty() {
                        br;
                        span.muted {
                            @for (i, m) in c.moved.iter().enumerate() {
                                @if i > 0 { " · " }
                                (m.field) ": " (m.before.to_string()) " → " (m.after.to_string())
                            }
                        }
                    } @else if let Some(w) = c.after.as_deref().or(c.before.as_deref()) { br; span.muted { (w) } }
                } } }
            }
        }
    }
}

/// The *Undo* of the last change of `key`.
fn undo(one: &str, key: &str, v: &RulesPage<'_>) -> Markup {
    html! {
        @if let Some(last) = v.changes.iter().find(|c| c.key == key) {
            (button(&format!("{one}/restore"), "Undo the last change", &format!("of {key}"), "btn sm ghost", &[("change", &last.id.to_string())]))
        }
    }
}

/// What is read rarely, folded at the end: the rules removed, the
/// suggestions dismissed, and that the project wants no rule.
fn folded(base: &str, v: &RulesPage<'_>) -> Markup {
    let mut gone: Vec<&ChangeView> = Vec::new();
    for c in v.changes {
        let there = v.rules.iter().any(|r| r.key == c.key) || v.unreadable.contains(&c.key);
        if !there && gone.iter().all(|g| g.key != c.key) {
            gone.push(c);
        }
    }
    let dismissed: Vec<&Draft> = v
        .drafts
        .iter()
        .flat_map(|d| &d.drafts)
        .filter(|d| d.rule.state == State::Dismissed)
        .collect();
    let none = v.rules.is_empty() && v.declined.is_none() && v.admin;
    if gone.is_empty() && !none && !v.dismissed && v.drafts.is_none() {
        return html! {};
    }
    html! {
        section.card.wide.rules-end aria-label="More about the rules" {
            @if !gone.is_empty() {
                details {
                    summary id="gone-h" { "Removed rules (" (gone.len()) ")" }
                    ul.suggest { @for c in gone { li {
                        div.s-what { strong { (c.before.as_deref().unwrap_or(&c.key)) }
                            p.small { (c.reason) span.muted { " · " (c.action) " by " (c.by) ", " (when(c.at, v.tz)) } } }
                        @if v.admin && c.before.is_some() {
                            div.s-act { (button(&format!("{base}/{}/restore", url_enc(&c.key)), "Bring it back", &c.key, "btn sm", &[("change", &c.id.to_string())])) }
                        }
                    } } }
                }
            }
            @if v.dismissed {
                details open {
                    summary id="dismissed" { "Dismissed suggestions (" (dismissed.len()) ")" }
                    @if dismissed.is_empty() { p.muted { "None." } }
                    ul.suggest { @for d in dismissed { (draft(base, d, v)) } }
                }
            } @else if v.drafts.is_some() {
                p { a href={ (base) "?drafts=1&dismissed=1#dismissed" } { "Dismissed suggestions" } }
            }
            @if none {
                details {
                    summary { "This project wants no rule" }
                    form.form-body method="post" action={ (base) "/decline" } {
                        div.form-grid { (reason_field("")) }
                        div.form-foot { button.btn.sm type="submit" { "Record it" } p { "Your agent then stops asking. You can still add a rule later." } }
                    }
                }
            }
        }
    }
}

/// The replay in words, then when: a few times as a line, more of them
/// folded.
pub(crate) fn replay_words(r: &Replay) -> Markup {
    html! {
        p.small { (r.words()) "." }
        @if let Some(n) = r.note.as_ref().filter(|_| r.read) { p.muted.small { (n) "." } }
        @match r.firings.as_slice() {
            [] => {},
            few if few.len() <= 3 => ul.when { @for f in few { li.small { (f.when) } } },
            many => details {
                summary.small { "When" }
                ul { @for f in many { li.small { (f.when) } } }
                @if r.times > many.len() { p.muted.small { "The latest " (many.len()) " of " (r.times) "." } }
            },
        }
    }
}

/// *Suggested by your numbers*: the drafts that wait for a decision.
fn drafts(base: &str, v: &RulesPage<'_>) -> Markup {
    let waiting = v.rules.iter().filter(|r| r.state == State::Draft).count();
    html! {
        section.card.wide id="drafts" aria-labelledby="drafts-h" {
            div.title-row {
                h2 #drafts-h { "Suggested by your numbers" }
                (crate::glossary::bubble("drafts-about", "a suggestion", html! { "A suggestion sends nothing until someone accepts it. Its limit is the edge of what the last weeks held, a place to start from." }))
            }
            @if v.drafts_lost { p { "The suggestions cannot be read now." } }
            @else if let Some(d) = v.drafts {
                @if v.reading {
                    p role="status" { (icon("clock")) " "
                        @if d.at == 0 { "Being computed: OpenLens is reading the last weeks of this app. " }
                        @else { "Being computed again: OpenLens is reading the last weeks. " }
                        "You can leave this page: what it finds is kept. "
                        a href={ (base) "?drafts=1#drafts" } { "Look again" }
                    }
                }
                @if d.at > 0 { p.muted.small {
                    "Read from the last " (d.history_days) " days, on " (when(d.at, v.tz)) "."
                    @if !d.complete { " Some suggestions may be missing, as not everything could be read in time: ask again later." }
                } }
                @if d.at > 0 && d.drafts.iter().all(|x| x.rule.state == State::Dismissed) { p { "No suggestion: each one was already decided on." } }
                ul.suggest { @for x in d.drafts.iter().filter(|x| x.rule.state != State::Dismissed) { (draft(base, x, v)) } }
            } @else {
                p.muted {
                    "This project wants no rule, so OpenLens does not look for any. "
                    @if waiting > 0 { (count(waiting, "suggestion still waits", "suggestions still wait")) " for a decision. " }
                }
                p { a.btn href={ (base) "?drafts=1#drafts" } { "Look for suggestions" } }
            }
        }
    }
}

fn draft(base: &str, d: &Draft, v: &RulesPage<'_>) -> Markup {
    let one = format!("{base}/{}", url_enc(&d.key));
    let fields = serde_json::to_string(&d.rule).unwrap_or_default();
    let edit = format!(
        "{base}/edit?key={}&fields={}",
        url_enc(&d.key),
        url_enc(&fields)
    );
    let complete = d.rule.value.is_some() || d.rule.condition == Condition::Nothing;
    let dismissed = d.rule.state == State::Dismissed;
    html! {
        li id={ "draft-" (d.key) } {
            div.s-what { strong { (d.words) } p.small.muted { (d.evidence) } }
            div.s-when { (replay_words(&d.replay)) }
            @if v.admin {
                div.s-act {
                    @if !dismissed { (button(&format!("{one}/dismiss"), "Dismiss", &d.key, "btn sm ghost", &[])) }
                    a.btn.sm href=(edit) { @if complete { "Adjust" } @else { "Choose its value" } span.sr-only { " " (d.key) } }
                    @if complete {
                        (button(&format!("{one}/accept"), "Accept", &d.key, "btn sm", &[("fields", &fields), ("evidence", &d.evidence)]))
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use openlens_engine::rules::Rule;

    fn info() -> ProjectInfo<'static> {
        ProjectInfo {
            id: "shop",
            name: "Shop",
            key: "k",
        }
    }

    fn view(key: &str, rule: Rule) -> RuleView {
        RuleView {
            key: key.into(),
            state: rule.state,
            words: rule.words(),
            rule,
            updated_at: 1_774_000_000,
            by: "token wiring".into(),
            reason: "office <hours>".into(),
            check: None,
            gauge: None,
            no_gauge: None,
            last_fired: None,
            firing: false,
        }
    }

    #[test]
    fn with_no_rule_the_page_says_what_is_watched_and_how_to_add_one() {
        let v = RulesPage {
            admin: true,
            tz: "UTC",
            always: Some(AlwaysOn {
                down: true,
                cert: false,
                budget_spent: true,
            }),
            ..RulesPage::default()
        };
        let html = rules_page(&info(), &v).into_string();
        assert!(html.contains("No rule watches this project"));
        let facts = &html[html.find("id=\"always-h\"").unwrap()..];
        assert!(facts.contains("a certificate expires"));
        assert_eq!(facts.matches("<span class=\"muted\">Off</span>").count(), 1);
        assert!(html.contains("href=\"/p/shop/rules/edit\""));
        assert!(html.contains("action=\"/p/shop/rules/decline\""));
        // Settings that cannot be read are not settings switched off.
        let lost = RulesPage { always: None, ..v };
        let html = rules_page(&info(), &lost).into_string();
        assert!(html.contains("cannot be read now") && !html.contains(">Off</span>"));
    }

    /// Saving a rule makes it warn: the dialog of a paused one says so first.
    #[test]
    fn the_dialog_of_a_paused_rule_says_that_saving_starts_it() {
        let said = |state: State| {
            let rule = Rule {
                state,
                ..Rule::default()
            };
            let rules = [view("silence", rule.clone())];
            let form = crate::RuleForm {
                key: "silence",
                known: true,
                rule,
                tz: "UTC",
                ..crate::RuleForm::default()
            };
            let v = RulesPage {
                admin: true,
                tz: "UTC",
                rules: &rules,
                form: Some(&form),
                ..RulesPage::default()
            };
            let html = rules_page(&info(), &v).into_string();
            html.contains("It warns again as soon as you save it.")
        };
        assert!(said(State::Paused));
        assert!(!said(State::Active));
    }

    #[test]
    fn a_rule_shows_its_words_author_reason_and_undo_to_an_admin_only() {
        let rule = Rule {
            state: State::Active,
            condition: Condition::Nothing,
            window_minutes: 120,
            ..Rule::default()
        };
        let rules = [view("silence", rule)];
        let changes = [ChangeView {
            id: 7,
            key: "silence".into(),
            at: 1_774_000_000,
            by: "token wiring".into(),
            action: "create".into(),
            reason: "office <hours>".into(),
            before: None,
            after: Some("No event for 2 h".into()),
            moved: Vec::new(),
        }];
        let mut v = RulesPage {
            rules: &rules,
            changes: &changes,
            admin: true,
            tz: "UTC",
            ..RulesPage::default()
        };
        let html = rules_page(&info(), &v).into_string();
        for part in [
            "No event for 2 h",
            "token wiring",
            "office &lt;hours&gt;",
            "Never fired",
            "/p/shop/rules/edit?key=silence",
        ] {
            assert!(html.contains(part), "{part}");
        }
        assert!(!html.contains("<hours>"));
        // Pause, remove and undo are in the dialog of the rule, and in that
        // of a new one there is nothing to undo.
        let form = RuleForm {
            key: "silence",
            known: true,
            ..RuleForm::default()
        };
        v.form = Some(&form);
        let html = rules_page(&info(), &v).into_string();
        for part in [
            "/p/shop/rules/silence/restore",
            "name=\"change\" value=\"7\"",
            "/p/shop/rules/silence/pause",
            "/p/shop/rules/silence/remove",
        ] {
            assert!(html.contains(part), "{part}");
        }
        let form = RuleForm::default();
        v.form = Some(&form);
        let html = rules_page(&info(), &v).into_string();
        assert!(!html.contains("/restore") && !html.contains("/pause"));
        v.form = None;
        v.admin = false;
        let html = rules_page(&info(), &v).into_string();
        assert!(html.contains("No event for 2 h"));
        assert!(
            !html.contains("/rules/silence/"),
            "a viewer changes nothing"
        );
    }

    /// "Quiet" is said of a rule that was read, and only an open alert has
    /// a colour.
    #[test]
    fn only_a_rule_that_was_read_is_quiet_and_only_an_open_alert_is_red() {
        let rule = Rule {
            state: State::Active,
            value: Some(5.0),
            ..Rule::default()
        };
        let mut r = view("events", rule);
        assert_eq!(standing(&r, "UTC").0, "Not checked yet");
        for (outcome, words) in [
            (Outcome::Ok, "Quiet"),
            (Outcome::SmallSample, "Not measured"),
            (Outcome::NoData, "Not measured"),
            (Outcome::NotRead, "Not measured"),
            (Outcome::NotHeard, "Not measured"),
            (Outcome::OutsideHours, "Not watching now"),
            (Outcome::Firing, "Past the limit, not told yet"),
        ] {
            r.check = Some(openlens_engine::rules::pass::Check {
                outcome,
                ..Default::default()
            });
            assert_eq!(standing(&r, "UTC"), (words.to_owned(), Tone::Quiet));
        }
        r.firing = true;
        assert_eq!(standing(&r, "UTC"), ("Alert open".to_owned(), Tone::Worse));
        // The alerts that are open come first.
        let rules = [view("a", r.rule.clone()), r];
        let v = RulesPage {
            rules: &rules,
            tz: "UTC",
            ..RulesPage::default()
        };
        let html = rules_page(&info(), &v).into_string();
        assert!(html.find("id=\"rule-events\"") < html.find("id=\"rule-a\""));
        assert!(html.contains("1 alert is open"), "{html}");
    }

    #[test]
    fn kept_drafts_say_their_date_and_what_could_not_be_read() {
        let page = |d: &Drafts, reading| {
            let v = RulesPage {
                drafts: Some(d),
                reading,
                tz: "UTC",
                ..RulesPage::default()
            };
            rules_page(&info(), &v).into_string()
        };
        let none = page(&Drafts::default(), true);
        assert!(none.contains("Being computed") && none.contains("OpenLens is reading"));
        assert!(!none.contains("already decided on"), "{none}");
        let kept = Drafts {
            at: 1_774_000_000,
            history_days: 28,
            ..Drafts::default()
        };
        let html = page(&kept, false);
        assert!(html.contains(&when(kept.at, "UTC")));
        assert!(html.contains("Some suggestions may be missing"));
        assert!(!html.contains("OpenLens is reading"), "{html}");
    }
}
