//! The *Alert rules* page (#1140, D-201): what is watched, in plain words,
//! who decided it and why, what each rule last said, its history with an
//! *Undo*, and the drafts. Every change posts to a form over the same
//! engine commands the agent uses. No script: folds are `details`, and
//! trying a value on the history is a GET of the same form.

use crate::*;
use openlens_engine::commands::rules::{ChangeView, Declined, Replayed, RuleView};
use openlens_engine::rules::drafts::{Draft, Drafts};
use openlens_engine::rules::hours::DAYS;
use openlens_engine::rules::pass::Outcome;
use openlens_engine::rules::replay::Replay;
use openlens_engine::rules::{Against, Condition, MEASURES, Rule, State};

/// What the page shows.
#[derive(Debug, Clone, Default)]
pub struct RulesPage<'a> {
    /// The rules stored, by key.
    pub rules: &'a [RuleView],
    /// The keys of those that cannot be read: nothing checks them.
    pub unreadable: &'a [String],
    /// The last changes of each rule, newest first, removed ones too.
    pub changes: &'a [ChangeView],
    /// The drafts, when they were asked for.
    pub drafts: Option<&'a Drafts>,
    /// They are being read now.
    pub reading: bool,
    /// The project said that it wants no rule.
    pub declined: Option<&'a Declined>,
    /// Drafts made from the alerts an upgrade stopped, still to review.
    pub stopped: usize,
    /// Dismissed drafts were asked for too.
    pub dismissed: bool,
    /// The reader may change them.
    pub admin: bool,
    /// The reader's time zone.
    pub tz: &'a str,
    /// What was just done, for the message at the top.
    pub done: Option<&'a str>,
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

/// The state of a rule, as a tag: firing first.
fn state_tag(r: &RuleView) -> Markup {
    let (tone, word) = match r.state {
        _ if r.firing => ("bad", "Firing"),
        State::Active => ("good", "Active"),
        State::Paused => ("warn", "Paused"),
        State::Draft => ("info", "Draft"),
        State::Dismissed => ("muted", "Dismissed"),
    };
    html! { span class={ "tag tone-" (tone) } { (word) } }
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
        "dismissed" => "Draft dismissed.",
        "declined" => "Recorded: this project wants no rule.",
        _ => return None,
    })
}

/// The *Alert rules* page.
pub fn rules_page(p: &ProjectInfo<'_>, v: &RulesPage<'_>) -> Markup {
    let base = base(p);
    let live: Vec<&RuleView> = v
        .rules
        .iter()
        .filter(|r| matches!(r.state, State::Active | State::Paused))
        .collect();
    let waiting = v.rules.iter().filter(|r| r.state == State::Draft).count();
    layout(
        "Alert rules",
        Some(p),
        html! {
            (crate::page_parts::page_header(
                "Alert rules",
                html! {
                    "What this project wants to be warned about, in its own values. OpenLens measures; you and your agent decide. Agents read and change the same rules with "
                    code { "alert_rules" } " and " code { "set_alert_rule" } "."
                },
                html! { @if v.admin { a.btn.primary href={ (base) "/edit" } { (icon("plus")) "Add a rule" } } },
            ))
            @if let Some(m) = v.done.and_then(done_words) { (flash(m)) }
            (stopped_notice(p.id, v.stopped))
            (unreadable(&base, v))
            @if live.is_empty() { (nothing(p, &base, v)) } @else {
                section.card.table-card.wide aria-labelledby="rules-h" {
                    h2 #rules-h { (icon("alert")) "Watched" }
                    ul.notice-list { @for r in &live { (rule(&base, r, v)) } }
                    p.muted.small.pad { (facts()) " " a href={ "/p/" (p.id) "/settings/alerts" } { "Alert settings" } }
                }
            }
            (drafts(&base, v, waiting))
            (removed(&base, v))
        },
    )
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

/// What is watched with no rule at all.
fn facts() -> &'static str {
    "Without any rule, OpenLens still tells you facts: the app does not answer, a certificate expires, a job reports a failure or misses the schedule it declared, an availability budget is spent, a goal's guardrail is breached."
}

fn nothing(p: &ProjectInfo<'_>, base: &str, v: &RulesPage<'_>) -> Markup {
    html! {
        section.card.wide aria-labelledby="none-h" {
            h2 #none-h { (icon("alert")) "No rule watches this project" }
            p { (facts()) " Most can be switched off in the " a href={ "/p/" (p.id) "/settings/alerts" } { "alert settings" } "." }
            p.muted {
                "Everything else is yours to choose: how long a silence matters, how many errors are too many. "
                @if v.admin { "Add a rule, start from the drafts below, or ask your agent: it proposes rules from this app's own numbers." }
                @else { "An admin or an agent with a write token adds rules." }
            }
            @if let Some(d) = v.declined {
                p { "This project wants no rule: " (d.reason) span.muted.small { " · recorded by " (d.by) ", " (when(d.at, v.tz)) } }
            } @else if v.admin {
                details {
                    summary.small { "This project wants no rule" }
                    form.form-body method="post" action={ (base) "/decline" } {
                        div.form-grid { (reason_field("")) }
                        div.form-foot { button.btn.sm type="submit" { "Record it" } p { "Your agent then stops asking. You can still add a rule later." } }
                    }
                }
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

fn rule(base: &str, r: &RuleView, v: &RulesPage<'_>) -> Markup {
    let one = format!("{base}/{}", url_enc(&r.key));
    html! {
        li id={ "rule-" (r.key) } {
            div.notice-head {
                (state_tag(r))
                strong { (r.words) }
                @if r.state == State::Paused {
                    span.muted.small { @match r.rule.paused_until { Some(t) => { "until " (when(t, v.tz)) }, None => "until someone resumes it" } }
                }
            }
            p.small { (r.reason) span.muted { " · set by " (r.by) ", " (when(r.updated_at, v.tz)) } }
            p.muted.small {
                @match r.last_fired { Some(t) => { "Last fired " (when(t, v.tz)) "." }, None => "Never fired." }
                @if let Some(c) = check_words(r, v.tz) { " " (c) "." }
                @if r.rule.min_sample > 0 { " Needs a sample of " (r.rule.min_sample) "." }
                @if r.rule.wait_minutes > 0 { " Announced after " (r.rule.wait_minutes) " min." }
                @if r.rule.urgent { " Urgent: quiet hours do not hold it." }
            }
            @if v.admin {
                div.row-actions {
                    a.btn.sm href={ (base) "/edit?key=" (url_enc(&r.key)) } { "Edit" span.sr-only { " " (r.key) } }
                    @if r.state == State::Paused {
                        (button(&format!("{one}/resume"), "Resume", &r.key, "btn sm", &[]))
                    }
                }
                details {
                    summary.small { "Pause or remove" span.sr-only { " " (r.key) } }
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
            (history(&one, &r.key, v))
        }
    }
}

/// The changes of `key`, the last one with its *Undo*.
fn history(one: &str, key: &str, v: &RulesPage<'_>) -> Markup {
    let changes: Vec<&ChangeView> = v.changes.iter().filter(|c| c.key == key).collect();
    html! {
        @if !changes.is_empty() {
            details {
                summary.small { "History" span.sr-only { " of " (key) } }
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
            @if let Some(last) = changes.first().filter(|_| v.admin) {
                div.row-actions {
                    (button(&format!("{one}/restore"), "Undo the last change", &format!("of {key}"), "btn sm ghost", &[("change", &last.id.to_string())]))
                }
            }
        }
    }
}

/// The rules removed lately, to bring back.
fn removed(base: &str, v: &RulesPage<'_>) -> Markup {
    let mut gone: Vec<&ChangeView> = Vec::new();
    for c in v.changes {
        let there = v.rules.iter().any(|r| r.key == c.key) || v.unreadable.contains(&c.key);
        if !there && gone.iter().all(|g| g.key != c.key) {
            gone.push(c);
        }
    }
    html! {
        @if !gone.is_empty() {
            section.card.table-card.wide aria-labelledby="gone-h" {
                h2 #gone-h { (icon("clock")) "Removed" }
                ul.notice-list { @for c in gone { li {
                    div.notice-head { strong { (c.before.as_deref().unwrap_or(&c.key)) } }
                    p.small { (c.reason) span.muted { " · " (c.action) " by " (c.by) ", " (when(c.at, v.tz)) } }
                    @if v.admin && c.before.is_some() {
                        div.row-actions { (button(&format!("{base}/{}/restore", url_enc(&c.key)), "Bring it back", &c.key, "btn sm", &[("change", &c.id.to_string())])) }
                    }
                } } }
            }
        }
    }
}

/// The replay in words, with the dates folded.
fn replay_words(r: &Replay) -> Markup {
    html! {
        p.small { (r.words()) "." }
        @if let Some(n) = r.note.as_ref().filter(|_| r.read) { p.muted.small { (n) "." } }
        @if !r.firings.is_empty() {
            details {
                summary.small { "When" }
                ul { @for f in &r.firings { li.small { (f.when) } } }
                @if r.times > r.firings.len() { p.muted.small { "The latest " (r.firings.len()) " of " (r.times) "." } }
            }
        }
    }
}

fn drafts(base: &str, v: &RulesPage<'_>, waiting: usize) -> Markup {
    let ask = html! { a.btn href={ (base) "?drafts=1#drafts" } { (icon("idea")) "Suggest rules from this app's history" } };
    html! {
        section.card.table-card.wide id="drafts" aria-labelledby="drafts-h" {
            h2 #drafts-h { (icon("idea")) "Drafts" }
            @match v.drafts {
                None => {
                    p.pad {
                        @match waiting {
                            0 => "OpenLens can propose rules from the last 28 days, with how often each would have fired. ",
                            1 => "1 draft waits for a decision. A draft never sends anything. ",
                            n => { (n) " drafts wait for a decision. A draft never sends anything. " }
                        }
                    }
                    div.pad { @if waiting > 0 { a.btn.primary href={ (base) "?drafts=1#drafts" } { "Review the drafts" } } @else { (ask) } }
                }
                Some(d) => {
                    @if v.reading {
                        p.pad role="status" {
                            @if d.at == 0 { "OpenLens is reading the last weeks of this app to propose rules. " }
                            @else { "OpenLens is reading them again. " }
                            "You can leave this page: what it finds is kept. "
                            a href={ (base) "?drafts=1#drafts" } { "Look again" }
                        }
                    }
                    @if d.at > 0 { p.muted.small.pad {
                        "Read " (when(d.at, v.tz)) ". A draft never sends anything. Its value is the edge of what the last " (d.history_days) " days held, a place to start from. "
                        @if !d.complete { "Some drafts may be missing, as not everything could be read in time: ask again later. " }
                        @if !v.dismissed { a href={ (base) "?drafts=1&dismissed=1#drafts" } { "Show the dismissed ones too" } }
                    } }
                    @if d.at > 0 && d.drafts.is_empty() { p.pad { "No draft: each one was already decided on." } }
                    ul.notice-list { @for x in &d.drafts { (draft(base, x, v)) } }
                }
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
            div.notice-head {
                @if dismissed { span.tag.tone-muted { "Dismissed" } } @else { span.tag.tone-info { "Draft" } }
                strong { (d.words) }
            }
            p.small { (d.evidence) }
            (replay_words(&d.replay))
            @if v.admin {
                div.row-actions {
                    @if complete {
                        (button(&format!("{one}/accept"), "Accept", &d.key, "btn sm primary", &[("fields", &fields), ("evidence", &d.evidence)]))
                    }
                    a.btn.sm href=(edit) { @if complete { "Adjust" } @else { "Choose its value" } span.sr-only { " " (d.key) } }
                    @if !dismissed { (button(&format!("{one}/dismiss"), "Dismiss", &d.key, "btn sm ghost", &[])) }
                }
            }
        }
    }
}

/// The form of one rule.
#[derive(Debug, Clone, Default)]
pub struct RuleForm<'a> {
    /// Its key, when it has one.
    pub key: &'a str,
    /// The key names a rule or a draft already: it is not typed.
    pub known: bool,
    /// The rule as filled in.
    pub rule: Rule,
    /// Why, as typed.
    pub reason: &'a str,
    /// Why it was refused, or could not be tried.
    pub error: Option<&'a str>,
    /// What trying it on the history said.
    pub tried: Option<&'a Replayed>,
    /// The reader's zone, offered for the hours.
    pub tz: &'a str,
}

fn condition_words(c: Condition) -> &'static str {
    match c {
        Condition::Above => "is above the value",
        Condition::Below => "is below the value",
        Condition::Nothing => "is nothing during the window",
        Condition::Rises => "rises by more than the value, in percent",
        Condition::Falls => "falls by more than the value, in percent",
    }
}

fn hour(name: &str, hours: std::ops::RangeInclusive<u8>, value: Option<u8>) -> Markup {
    html! {
        select name=(name) {
            option value="" selected[value.is_none()] { "All day" }
            @for h in hours { option value=(h) selected[value == Some(h)] { (format!("{h:02}:00")) } }
        }
    }
}

/// The page that adds or edits a rule. *Try it* sends the same fields with
/// GET and shows how often the rule would have fired.
pub fn rule_form(p: &ProjectInfo<'_>, f: &RuleForm<'_>) -> Markup {
    let base = base(p);
    let r = &f.rule;
    let day = |i: usize| {
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .get(i)
            .copied()
            .unwrap_or_default()
    };
    let title = if f.known { "Edit a rule" } else { "Add a rule" };
    layout(
        "Alert rules",
        Some(p),
        html! {
            div.heading { div {
                h1 { (title) }
                p.muted { a href=(base) { "← Alert rules" } @if f.known { " · " code { (f.key) } } " · production only" }
            } }
            @if let Some(e) = f.error { p.alert role="alert" { (e) } }
            @if let Some(t) = f.tried {
                section.card.wide aria-labelledby="tried-h" {
                    h2 #tried-h { (icon("clock")) "On the last weeks" }
                    p { strong { (t.words) } }
                    (replay_words(&t.replay))
                }
            }
            form.card.form-card.wide method="post" action=(base) {
                @if f.known { input type="hidden" name="key" value=(f.key); input type="hidden" name="known" value="1"; }
                div.form-grid {
                    @if !f.known {
                        label.field { "Short name"
                            input type="text" name="key" value=(f.key) required maxlength="80" pattern="[a-z0-9._\\-]+" placeholder="silence";
                            small { "a-z, 0-9, - _ and . Your agent uses it to name the rule." }
                        }
                    }
                    label.field { "Measure"
                        select name="measure" { @for m in MEASURES { option value=(m.as_str()) selected[*m == r.measure] { (m.words(None)) } } }
                    }
                    label.field { "Of what"
                        input type="text" name="subject" value=(r.subject.as_deref().unwrap_or_default()) maxlength="300" placeholder="POST /api/orders";
                        small { "A route, a host, a job, a feature's key, or LCP, INP, CLS, FCP, TTFB. Empty for the whole app, or for any route, host or job." }
                    }
                    label.field { "Warn when it"
                        select name="condition" { @for c in [Condition::Above, Condition::Below, Condition::Nothing, Condition::Rises, Condition::Falls] {
                            option value=(c.as_str()) selected[c == r.condition] { (condition_words(c)) }
                        } }
                    }
                    label.field { "Value"
                        input type="number" name="value" min="0" step="any" value=[r.value.map(|v| v.to_string())];
                        small { "Percent, milliseconds, days, a rating or a count, as the measure. For a job, percent of what is usual for it: 200 is twice as long. Empty for nothing." }
                    }
                    label.field { "Over (minutes)"
                        input type="number" name="window_minutes" min="5" max="10080" required value=(r.window_minutes);
                        small { "60 is an hour, 1440 a day. For nothing: how long the silence lasts." }
                    }
                    label.field { "Compared with"
                        select name="against" { @for a in [Against::Week, Against::Day, Against::Previous] {
                            option value=(a.as_str()) selected[a == r.against] { (a.words()) }
                        } }
                        small { "For a rise or a fall only." }
                    }
                    label.field { "Smallest sample"
                        input type="number" name="min_sample" min="0" max="1000000" value=(r.min_sample);
                        small { "No verdict under this many sessions, requests, calls or check-ins. 0: none asked." }
                    }
                    label.field { "Wait before telling (minutes)"
                        input type="number" name="wait_minutes" min="0" max="1440" value=(r.wait_minutes);
                    }
                    label.field { "Watch from" (hour("from_hour", 0..=23, r.from_hour)) }
                    label.field { "Watch until" (hour("to_hour", 1..=24, r.to_hour)) small { "Before the first hour: the next day." } }
                    label.field { "Time zone of the hours and days"
                        (crate::components::zone_field("tz", "", r.tz.as_deref().unwrap_or(f.tz), None, &FormErrors::new()))
                    }
                    fieldset.field {
                        legend { "Days" }
                        small.muted { "None ticked: every day." }
                        @for (i, d) in DAYS.iter().enumerate() {
                            label.check { input type="checkbox" name={ "day_" (d) } value="1" checked[r.days.iter().any(|x| x == d)]; " " (day(i)) }
                        }
                    }
                    (reason_field(f.reason))
                }
                label.check { input type="checkbox" name="urgent" value="1" checked[r.urgent]; " Urgent: quiet hours never hold it" }
                div.form-foot {
                    button.btn.primary type="submit" name="state" value="active" { "Save and watch" }
                    button.btn type="submit" name="state" value="draft" { "Keep as a draft" }
                    button.btn.ghost type="submit" name="try" value="1" formmethod="get" formaction={ (base) "/edit" } formnovalidate { "Try it on the last weeks" }
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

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
            ..RulesPage::default()
        };
        let html = rules_page(&info(), &v).into_string();
        assert!(html.contains("No rule watches this project"));
        assert!(html.contains("a certificate expires"));
        assert!(html.contains("href=\"/p/shop/rules/edit\""));
        assert!(html.contains("?drafts=1"));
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
            "/p/shop/rules/silence/restore",
            "name=\"change\" value=\"7\"",
        ] {
            assert!(html.contains(part), "{part}");
        }
        assert!(!html.contains("<hours>"));
        v.admin = false;
        let html = rules_page(&info(), &v).into_string();
        assert!(html.contains("No event for 2 h"));
        assert!(
            !html.contains("/rules/silence/"),
            "a viewer changes nothing"
        );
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
        assert!(none.contains("is reading the last weeks"));
        assert!(!none.contains("already decided on"), "{none}");
        let kept = Drafts {
            at: 1_774_000_000,
            history_days: 28,
            ..Drafts::default()
        };
        let html = page(&kept, false);
        assert!(html.contains(&when(kept.at, "UTC")));
        assert!(html.contains("Some drafts may be missing"));
        assert!(!html.contains("OpenLens is reading"), "{html}");
    }

    #[test]
    fn the_form_keeps_what_was_filled_in() {
        let f = RuleForm {
            key: "silence",
            known: true,
            rule: Rule {
                condition: Condition::Nothing,
                window_minutes: 90,
                from_hour: Some(8),
                to_hour: Some(24),
                days: vec!["sat".into()],
                tz: Some("Europe/Paris".into()),
                ..Rule::default()
            },
            error: Some("hours: wrong"),
            tz: "UTC",
            ..RuleForm::default()
        };
        let html = rule_form(&info(), &f).into_string();
        assert!(html.contains("role=\"alert\">hours: wrong"));
        assert!(html.contains("value=\"90\""));
        assert!(html.contains("<option value=\"24\" selected>24:00"));
        assert!(html.contains("name=\"day_sat\" value=\"1\" checked"));
        assert!(html.contains("<option value=\"Europe/Paris\" selected>"));
        assert!(html.contains("formmethod=\"get\""));
    }
}
