//! The dialog of one alert rule (#1378), over the Alert rules page: what,
//! above or below, the limit, over how long and when to watch. Everything
//! else is under *More options*, open as soon as one of them is in use, so
//! that nothing set is out of sight. *Check it* sends the same fields with
//! GET and shows how often the rule would have warned; it stores nothing.

use crate::detail::{DIALOG_END, DIALOG_START};
use crate::measure::{Chart, Day, GoalLine, limit_chart};
use crate::rules_page::replay_words;
use crate::*;
use openlens_engine::commands::rules::Replayed;
use openlens_engine::goals::Standing;
use openlens_engine::rules::hours::DAYS;
use openlens_engine::rules::words::{duration, number};
use openlens_engine::rules::{Against, Condition, MEASURES, Measure, Rule};

/// The days and hours that one choice sets.
const OFFICE: (&[&str], u8, u8) = (&["mon", "tue", "wed", "thu", "fri"], 8, 19);

/// The days a choice sets, none for every day, and its first and last hour,
/// none for all day.
pub type DaysAndHours = (&'static [&'static str], Option<(u8, u8)>);

/// When a rule watches, as the first part of the form offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watch {
    /// Every day, all day.
    All,
    /// Monday to Friday, in office hours.
    Office,
    /// The days and hours under *More options*.
    Own,
}

impl Watch {
    /// What `r` has.
    #[must_use]
    pub fn of(r: &Rule) -> Self {
        let (days, from, to) = OFFICE;
        if r.days.is_empty() && r.from_hour.is_none() && r.to_hour.is_none() {
            Self::All
        } else if (r.from_hour, r.to_hour) == (Some(from), Some(to))
            && r.days.len() == days.len()
            && days.iter().all(|d| r.days.iter().any(|x| x == d))
        {
            Self::Office
        } else {
            Self::Own
        }
    }

    /// Its value in the form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Office => "office",
            Self::Own => "own",
        }
    }

    /// The days and the hours it sets; none for those typed in the form.
    #[must_use]
    pub fn sets(self) -> Option<DaysAndHours> {
        match self {
            Self::All => Some((&[], None)),
            Self::Office => Some((OFFICE.0, Some((OFFICE.1, OFFICE.2)))),
            Self::Own => None,
        }
    }

    /// The choice named `s`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        [Self::All, Self::Office, Self::Own]
            .into_iter()
            .find(|w| w.as_str() == s)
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
    /// It is to be kept as a draft.
    pub draft: bool,
    /// Why, as typed.
    pub reason: &'a str,
    /// Why it was refused, or could not be tried.
    pub error: Option<&'a str>,
    /// What trying it on the history said.
    pub tried: Option<&'a Replayed>,
    /// The reader's zone, offered for the hours.
    pub tz: &'a str,
}

impl RuleForm<'_> {
    /// A field under *More options* is in use, or may be the one refused.
    fn more(&self) -> bool {
        let r = &self.rule;
        let none = Rule::default();
        self.error.is_some()
            || self.draft
            || (!self.known && !self.key.is_empty())
            || r.subject.is_some()
            || !matches!(r.condition, Condition::Above | Condition::Below)
            || r.against != none.against
            || r.min_sample > 0
            || r.wait_minutes > 0
            || Watch::of(r) != Watch::All
    }
}

/// The unit of a measure's limit, said beside its name.
fn unit(m: Measure) -> &'static str {
    match m {
        Measure::RouteP95 | Measure::FeatureLcp | Measure::FeatureInp => "ms",
        Measure::WebVital => "ms, or no unit for CLS",
        Measure::ErrorBudget => "days",
        Measure::JobGap | Measure::JobTime => "% of what is usual for it",
        Measure::Rating => "1 to 5",
        m if m.percent() => "%",
        _ => "a count",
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

/// The dialog. `held`: an order waits for this rule. `paused`: the stored
/// rule is paused, and saving it starts it again. `kept` is what a stored rule adds under the form. Its cross
/// and its *Cancel* are links to the page: without a script they close it.
pub(crate) fn rule_dialog(
    base: &str,
    f: &RuleForm<'_>,
    (held, paused): (bool, bool),
    kept: &Markup,
) -> Markup {
    let title = if f.known { "Edit a rule" } else { "Add a rule" };
    let free = f.error.is_none() && f.tried.is_none();
    html! {
        (PreEscaped(DIALOG_START))
        div.scrim.dock {
            dialog.action-dialog id="rule-form" open aria-labelledby="rule-form-h" {
                h2 id="rule-form-h" { (title) }
                div.dialog-x { a.btn.ghost href=(base) data-close aria-label="Close" { (icon("close")) } }
                p.muted.small { @if f.known { code { (f.key) } " · " } "Production only." }
                @if let Some(e) = f.error { p.alert tabindex="-1" autofocus role="alert" { (e) } }
                @if paused { p.notice { (icon("alert")) " This rule is paused. It warns again as soon as you save it." } }
                @if held { p.alert { "OpenLens acts by itself when this rule fires. If you change the rule, it stops acting until someone switches a new order on." } }
                form method="post" action=(base) {
                    @if f.known { input type="hidden" name="key" value=(f.key); input type="hidden" name="known" value="1"; }
                    (first(f, free))
                    @if let Some(t) = f.tried { (tried(t)) }
                    (more(f))
                    label.check { input type="checkbox" name="urgent" value="1" checked[f.rule.urgent]; " Urgent: warn during quiet hours too" }
                    label.field { "Why this rule"
                        input type="text" name="reason" maxlength="500" value=(f.reason);
                        small { "Optional, kept in its history." }
                    }
                    div.form-foot {
                        button.btn.primary type="submit" name="state" value="active" { "Save the rule" }
                        button.btn type="submit" name="try" value="1" formmethod="get" formaction={ (base) "/edit" } formnovalidate { "Check it on the last 28 days" }
                        a.btn.ghost href=(base) { "Cancel" }
                    }
                }
                (kept)
            }
        }
        (PreEscaped(DIALOG_END))
    }
}

/// What most rules need, and nothing else.
fn first(f: &RuleForm<'_>, focus: bool) -> Markup {
    let r = &f.rule;
    let watch = Watch::of(r);
    html! {
        div.form-grid {
            label.field { "Warn me about"
                select name="measure" autofocus[focus] { @for m in MEASURES {
                    option value=(m.as_str()) selected[*m == r.measure] { (m.words(None)) " (" (unit(*m)) ")" }
                } }
                small { "A route, a host, a job or a feature is named in More options." }
            }
            div.field {
                span aria-hidden="true" { "When it is" }
                (crate::rows::segmented_field("When it is", "condition", &[("above", "Above"), ("below", "Below")], r.condition.as_str()))
            }
            div.pair {
                label.field { "Limit"
                    input type="number" name="value" min="0" step="any" value=[r.value.map(|v| v.to_string())];
                    small { "In %, ms, days or a count, as written beside what you chose." }
                }
                label.field { "Over (minutes)"
                    input type="number" name="window_minutes" min="5" max="10080" required value=(r.window_minutes) list="rule-windows";
                    small { "60 is an hour, 1440 a day, 10080 a week." }
                }
            }
            datalist id="rule-windows" { option value="60" { "One hour" } option value="1440" { "One day" } option value="10080" { "One week" } }
            input type="hidden" name="watched" value=(watch.as_str());
            label.field { "Watch"
                select name="watch" {
                    @for (w, words) in [
                        (Watch::All, "All the time"),
                        (Watch::Office, "Monday to Friday, 8:00 to 19:00"),
                        (Watch::Own, "The days and hours of More options"),
                    ] { option value=(w.as_str()) selected[w == watch] { (words) } }
                }
            }
        }
    }
}

/// The rest of the rule.
fn more(f: &RuleForm<'_>) -> Markup {
    let r = &f.rule;
    let day = |i: usize| {
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .get(i)
            .copied()
            .unwrap_or_default()
    };
    html! {
        details.r-more open[f.more()] {
            summary { "More options" }
            div.form-grid {
                @if !f.known {
                    label.field { "Short name"
                        input type="text" name="key" value=(f.key) maxlength="80" pattern="[a-z0-9._\\-]+";
                        small { "a-z, 0-9, - _ and . Your agent uses it to name the rule. Empty: made from what the rule watches." }
                    }
                }
                label.field { "Of what"
                    input type="text" name="subject" value=(r.subject.as_deref().unwrap_or_default()) maxlength="300" placeholder="POST /api/orders";
                    small { "A route, a host, a job, a feature's key, or LCP, INP, CLS, FCP, TTFB. Empty for the whole app, or for any route, host or job." }
                }
                fieldset.field {
                    legend { "Or warn when it" }
                    @for (c, words) in [
                        (Condition::Rises, "Rises by more than the limit, in %"),
                        (Condition::Falls, "Falls by more than the limit, in %"),
                        (Condition::Nothing, "Is nothing at all, for the whole time; leave the limit empty"),
                    ] {
                        label.check { input type="radio" name="condition" value=(c.as_str()) checked[c == r.condition]; " " (words) }
                    }
                }
                label.field { "Compared with"
                    select name="against" { @for a in [Against::Week, Against::Day, Against::Previous] {
                        option value=(a.as_str()) selected[a == r.against] { (a.words()) }
                    } }
                    small { "For a rise or a fall only." }
                }
                label.field { "Smallest sample"
                    input type="number" name="min_sample" min="0" max="1000000" value=(r.min_sample);
                    small { "It says nothing under this many sessions, requests, calls or check-ins. 0: none asked." }
                }
                label.field { "Wait before telling (minutes)"
                    input type="number" name="wait_minutes" min="0" max="1440" value=(r.wait_minutes);
                }
                fieldset.field {
                    legend { "Days" }
                    small.muted { "None ticked: every day." }
                    div.r-days { @for (i, d) in DAYS.iter().enumerate() {
                        label.check { input type="checkbox" name={ "day_" (d) } value="1" checked[r.days.iter().any(|x| x == d)]; " " (day(i)) }
                    } }
                }
                div.pair {
                    label.field { "From" (hour("from_hour", 0..=23, r.from_hour)) }
                    label.field { "Until" (hour("to_hour", 1..=24, r.to_hour)) small { "Before the first hour: the next day." } }
                }
                label.field { "Time zone of the hours and days"
                    (crate::components::zone_field("tz", "", r.tz.as_deref().unwrap_or(f.tz), None, &FormErrors::new()))
                }
                label.check { input type="checkbox" name="draft" value="1" checked[f.draft]; " Keep it as a draft: it sends nothing" }
            }
        }
    }
}

/// What *Check it* found: how many times, when, and the curve with the
/// limit. A rule that could not be read says why instead.
fn tried(t: &Replayed) -> Markup {
    html! {
        section.r-tried tabindex="-1" autofocus aria-labelledby="tried-h" {
            h3 #tried-h { "On the last weeks" }
            p { strong { (t.words) } }
            (replay_words(&t.replay))
            (curve(t))
        }
    }
}

/// The worst value of each day, with the limit. A day that said nothing
/// has no point.
fn curve(t: &Replayed) -> Markup {
    let r = &t.replay;
    let date = |s: &str| s.parse::<chrono::NaiveDate>().ok();
    let ends = (
        r.points.first().and_then(|p| date(&p.day)),
        r.points.last().and_then(|p| date(&p.day)),
    );
    let (Some(from), Some(to), true) = (ends.0, ends.1, r.read) else {
        return html! {};
    };
    let days: Vec<(String, Option<f64>)> = from
        .iter_days()
        .take_while(|d| *d <= to)
        .map(|d| {
            let day = d.to_string();
            let value = r.points.iter().find(|p| p.day == day).map(|p| p.value);
            (day, value)
        })
        .collect();
    let list: Vec<Day<'_>> = days
        .iter()
        .map(|(day, value)| Day {
            day,
            value: *value,
            before: None,
        })
        .collect();
    let subject = t.rule.subject.as_deref();
    let show = |v: f64| match t.rule.condition {
        Condition::Nothing => duration(v.max(0.0).round() as u32),
        c if c.compares() => format!("{}%", number(v)),
        _ => t.rule.measure.show(v, subject),
    };
    let words = r.limit.map(show).unwrap_or_default();
    let name = match t.rule.condition {
        Condition::Nothing => "Longest time without any".to_owned(),
        c if c.compares() => format!("{}, change", t.rule.measure.words(subject)),
        _ => t.rule.measure.words(subject),
    };
    html! {
        p.muted.small { "The value nearest to a warning, each day." }
        (limit_chart(&Chart {
            name: &name,
            days: &list,
            before: "",
            show: &show,
            whole: false,
            goal: r.limit.map(|target| GoalLine { target, words: &words }),
            standing: Standing::None,
            releases: &[],
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::rules::points::Point;
    use openlens_engine::rules::replay::Replay;

    fn dialog(f: &RuleForm<'_>) -> String {
        rule_dialog("/p/shop/rules", f, (false, false), &html! {}).into_string()
    }

    /// The tag of the *More options* fold.
    fn options(html: &str) -> &str {
        let from = &html[html.find("<details class=\"r-more\"").unwrap()..];
        &from[..=from.find('>').unwrap()]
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
        let html = dialog(&f);
        assert!(html.contains("role=\"alert\">hours: wrong"));
        assert!(html.contains("value=\"90\""));
        assert!(html.contains("value=\"nothing\" checked"));
        assert!(html.contains("<option value=\"24\" selected>24:00"));
        assert!(html.contains("name=\"day_sat\" value=\"1\" checked"));
        assert!(html.contains("<option value=\"Europe/Paris\" selected>"));
        assert!(html.contains("<option value=\"own\" selected>"));
        assert!(html.contains("formmethod=\"get\""));
        assert!(html.contains("href=\"/p/shop/rules\" data-close"));
    }

    /// An option in use is never out of sight.
    #[test]
    fn more_options_opens_when_one_of_them_is_in_use() {
        let plain = RuleForm::default();
        assert!(!options(&dialog(&plain)).contains(" open"));
        let below = Rule {
            condition: Condition::Below,
            value: Some(3.0),
            urgent: true,
            ..Rule::default()
        };
        let set = |change: fn(&mut Rule)| {
            let mut rule = below.clone();
            change(&mut rule);
            RuleForm {
                rule,
                ..RuleForm::default()
            }
        };
        assert!(!options(&dialog(&set(|_| {}))).contains(" open"));
        let changes: [fn(&mut Rule); 7] = [
            |r| r.subject = Some("LCP".into()),
            |r| r.condition = Condition::Falls,
            |r| r.against = Against::Day,
            |r| r.min_sample = 20,
            |r| r.wait_minutes = 5,
            |r| r.days = vec!["mon".into()],
            |r| r.to_hour = Some(9),
        ];
        for change in changes {
            let f = set(change);
            assert!(options(&dialog(&f)).contains(" open"), "{:?}", f.rule);
        }
    }

    #[test]
    fn a_check_draws_each_day_with_the_limit_or_says_why_it_cannot() {
        let point = |day: &str, value| Point {
            day: day.into(),
            value,
        };
        let mut t = Replayed {
            words: "Events above 5 over 1 h".into(),
            rule: Rule {
                value: Some(5.0),
                ..Rule::default()
            },
            text: String::new(),
            replay: Replay {
                read: true,
                days: 3,
                times: 1,
                points: vec![point("2026-12-01", 2.0), point("2026-12-03", 7.0)],
                limit: Some(5.0),
                ..Replay::default()
            },
        };
        let html = tried(&t).into_string();
        assert!(html.contains("It would have fired once"), "{html}");
        assert!(html.contains("Limit: 5") && !html.contains("Goal"));
        // The day between said nothing: it has a row and no value.
        assert_eq!(html.matches("<th scope=\"row\">").count(), 3, "{html}");
        t.replay = Replay {
            note: Some("Not enough history".into()),
            ..Replay::default()
        };
        let html = tried(&t).into_string();
        assert!(html.contains("Not enough history") && !html.contains("<svg"));
        assert!(!html.contains("would not have fired"), "{html}");
    }
}
