//! The lookups `trend`, `page` and `feedback` (#1435, D-431): what the model
//! reads of them, their facts, and the curve kept with the answer.

use openlens_engine::commands::Command;
use openlens_engine::commands::ask::lookups as cmd;
use openlens_engine::releases::PRODUCTION;
use openlens_engine::session_digest::Kind;
use openlens_engine::shares::words;
use openlens_engine::trend::{DAYS, Total, TrendDay};
use openlens_ui::{AskChart, AskFact, compact, url_enc};
use serde_json::Value;

use super::facts::{fact, people};
use super::tools::{Found, failed};
use super::{Caller, MAX_ROWS};
use crate::AppState;
use crate::llm::Call;

/// Releases a trend names, the latest.
const RELEASES: usize = 5;
/// Themes given for a feature.
const THEMES: usize = 5;

/// Run `c`, one of the three.
pub(super) async fn run(state: &AppState, project: &str, admin: bool, c: &Call) -> Found {
    let arg = |k: &str| c.args.get(k).and_then(Value::as_str).map(str::to_owned);
    let project_id = project.to_owned();
    let base = format!("/p/{project}");
    match c.name.as_str() {
        "trend" => {
            let input = cmd::TrendInput {
                project: project_id,
                measure: arg("measure"),
                feature: arg("feature"),
            };
            match Box::pin(cmd::GetTrend::run(state, &Caller::default(), input)).await {
                Ok(t) => trend(&t, &base),
                Err(e) => Found::words(failed(&e)),
            }
        }
        "page" => {
            let input = cmd::PageInput {
                project: project_id,
                path: arg("path").unwrap_or_default(),
            };
            match Box::pin(cmd::GetPage::run(state, &Caller::default(), input)).await {
                Ok(p) => page(&p, &base),
                Err(e) => Found::words(failed(&e)),
            }
        }
        _ => {
            // The names of the themes are for admins (D-184).
            let caller = Caller {
                detail: admin,
                ..Caller::default()
            };
            let input = cmd::FeedbackInput {
                project: project_id,
                feature: arg("feature"),
            };
            match Box::pin(cmd::GetFeedback::run(state, &caller, input)).await {
                Ok(f) => feedback(&f, &base),
                Err(e) => Found::words(failed(&e)),
            }
        }
    }
}

/// A text of the app in a cell of a table.
fn cell(s: &str) -> String {
    let short: String = s.chars().take(100).collect();
    short.replace(['\t', '\n', '\r'], " ")
}

fn shown(value: Option<f64>, share: bool) -> String {
    match value {
        None => "—".into(),
        Some(v) if share => words(v),
        Some(v) => compact(v as i64),
    }
}

/// What the values of a trend are, after a value: `people used Export`.
fn what(t: &cmd::Trend, n: i64) -> String {
    let who = people(n, t.trend.a_day);
    if let Some((_, name)) = &t.feature {
        return format!("{who} used {name}");
    }
    match t.measure.as_deref() {
        Some("sessions") if n == 1 => "session".into(),
        Some("sessions") => "sessions".into(),
        Some("errors") => "of sessions had an error".into(),
        Some("finished") if t.trend.completion => "of the tasks started were finished".into(),
        Some("finished") => "of sessions completed a task".into(),
        _ => format!("{who} used the app"),
    }
}

fn title(t: &cmd::Trend) -> String {
    if let Some((_, name)) = &t.feature {
        return format!("People who used {name}, each day");
    }
    let of = match t.measure.as_deref() {
        Some("sessions") => "Sessions",
        Some("errors") => "Sessions with an error",
        Some("finished") if t.trend.completion => "Tasks finished",
        Some("finished") => "Sessions with a completed task",
        _ => "People who used the app",
    };
    format!("{of}, each day")
}

fn trend(t: &cmd::Trend, base: &str) -> Found {
    let d = &t.trend;
    let day = |x: Option<&TrendDay>| x.map_or("", |x| x.day.as_str()).to_owned();
    let (from, to) = (day(d.days.first()), day(d.days.last()));
    let before_from = day(d.earlier.first());
    // Nothing before `days`: no period to compare with.
    let first = d.first();
    let compared = first.is_some_and(|x| x < from.as_str());
    let title = title(t);

    let mut text = format!("{title} (UTC)\nday\tvalue");
    if compared {
        text.push_str(&format!("\tday, {DAYS} days before\tvalue"));
    }
    for (i, x) in d.days.iter().enumerate() {
        text.push_str(&format!("\n{}\t{}", x.day, shown(x.value, d.share)));
        if let Some(b) = d.earlier.get(i).filter(|_| compared) {
            text.push_str(&format!("\t{}\t{}", b.day, shown(b.value, d.share)));
        }
    }
    let total = |x: &Total| {
        let of = x.of.map_or_else(String::new, |n| format!(" of {n}"));
        format!("{}{of}", shown(x.value, d.share))
    };
    text.push_str(&format!("\nthe {DAYS} days: {}", total(&d.now)));
    if compared {
        text.push_str(&format!("\nthe {DAYS} days before: {}", total(&d.before)));
    }
    match first {
        None => text.push_str(&format!(
            "\nnothing was measured from {before_from} to {to}"
        )),
        Some(first) if first > before_from.as_str() => {
            text.push_str(&format!("\nnothing before {first}"));
        }
        Some(_) => {}
    }
    match &d.releases {
        None => text.push_str("\nthe releases could not be read"),
        Some(all) => {
            for r in all.iter().rev().take(MAX_ROWS) {
                text.push_str(&format!(
                    "\nrelease\t{}\t{}",
                    cell(&r.release),
                    r.first_seen
                ));
            }
        }
    }

    let link = match &t.feature {
        Some((key, _)) => format!("{base}/features/{}?env={PRODUCTION}", url_enc(key)),
        None => format!("{base}?env={PRODUCTION}&from={from}&to={to}"),
    };
    let period = |to: &str| format!("{DAYS} days to {to}");
    let of = |x: &Total, to: &str| {
        let value = x.value?;
        let text = what(t, value as i64);
        let shown = Some(shown(Some(value), d.share));
        Some(fact(shown, text, "Trend", &period(to), &link))
    };
    let mut facts: Vec<AskFact> = Vec::new();
    if first.is_some() {
        facts.extend(of(&d.now, &to));
    }
    if compared {
        facts.extend(of(&d.before, &day(d.earlier.last())));
    }
    let releases = d.releases.as_deref().unwrap_or_default();
    let at = format!("{base}/releases");
    facts.extend(releases.iter().rev().take(RELEASES).map(|r| {
        let on = r.first_seen.get(..10).unwrap_or(&r.first_seen);
        fact(
            None,
            format!("Release {} went out", r.release),
            "Releases",
            on,
            &at,
        )
    }));

    let values = |half: &[TrendDay]| half.iter().map(|x| x.value).collect::<Vec<_>>();
    let chart = first.map(|_| AskChart {
        title: title.clone(),
        share: d.share,
        now: values(&d.days),
        before: if compared {
            values(&d.earlier)
        } else {
            Vec::new()
        },
        before_from: if compared { before_from } else { String::new() },
        releases: releases
            .iter()
            .filter_map(|r| {
                let on = r.first_seen.get(..10)?;
                let place = d.days.iter().position(|x| x.day == on)?;
                Some((place, cell(&r.release)))
            })
            .collect(),
        from,
    });
    Found {
        chart,
        ..Found::new(text, title, link, facts)
    }
}

/// What a kind of friction is, in words, on `element`.
fn struggle(kind: Kind, element: Option<&str>) -> String {
    let with = |words: &str| element.map_or_else(|| words.to_owned(), |e| format!("{words}: {e}"));
    match kind {
        Kind::DeadClick => with("a click that did nothing"),
        Kind::Rage => with("the same click again and again"),
        Kind::UTurn => "a quick way back".into(),
        Kind::Correction => with("a field corrected"),
        Kind::Idle => "a long pause".into(),
        Kind::Error => with("an error"),
        Kind::FailedRequest => with("a request that failed"),
        Kind::SearchNoResult => "a search that found nothing".into(),
        Kind::Help => with("a click on the help"),
        _ => "a difficulty".into(),
    }
}

fn page(p: &cmd::Page, base: &str) -> Found {
    let mut text = format!("clicks over the last {DAYS} days\nelement\tclicks\trepeated fast");
    for x in &p.clicked {
        text.push_str(&format!("\n{}\t{}\t{}", cell(&x.name), x.clicks, x.rage));
    }
    if p.clicked.is_empty() && p.few == 0 {
        text.push_str("\nno click on this path");
    }
    if p.few > 0 {
        text.push_str(&format!(
            "\nleft out, clicked by fewer than 5 people each: {} elements",
            p.few
        ));
    }
    let days = cmd::FRICTION_DAYS;
    match &p.frictions {
        None => text.push_str("\nwhere people struggled could not be read"),
        Some(all) => {
            text.push_str(&format!(
                "\n\nstruggles in the recorded sessions of the last {days} days\nwhat\tsessions with it\trecorded sessions on the page"
            ));
            for x in all {
                let what = cell(&struggle(x.kind, x.element.as_deref()));
                text.push_str(&format!("\n{what}\t{}\t{}", x.sessions, x.of));
            }
            if all.is_empty() {
                text.push_str("\nnone");
            }
        }
    }
    let at = format!("{base}/heatmap?path={}&env={PRODUCTION}", url_enc(&p.path));
    let frictions = p.frictions.as_deref().unwrap_or_default();
    // Both in what is offered: the clicks do not push the frictions out.
    let facts = p.clicked.iter().take(8).map(|x| {
        let clicks = if x.clicks == 1 { "click" } else { "clicks" };
        let mut text = format!("{clicks} on {}, on the page {}", cell(&x.name), p.path);
        if x.rage > 0 {
            text.push_str(&format!("; {} of them repeated fast", compact(x.rage)));
        }
        let period = format!("last {DAYS} days");
        fact(Some(compact(x.clicks)), text, "Pages", &period, &at)
    });
    let struggles = frictions.iter().take(7).map(|x| {
        let what = cell(&struggle(x.kind, x.element.as_deref()));
        let n = compact(i64::try_from(x.sessions).unwrap_or(i64::MAX));
        let text = format!("of {} recorded sessions on {} had {what}", x.of, p.path);
        let link = format!("{base}/pages?env={PRODUCTION}");
        fact(
            Some(n),
            text,
            "Struggle",
            &format!("last {days} days"),
            &link,
        )
    });
    let facts = facts.chain(struggles).collect();
    Found::new(text, format!("Page {}", p.path), at.clone(), facts)
}

/// `3 rated 1 of 5, 2 rated 5 of 5`: the ratings that somebody gave.
fn ratings(all: &[(i64, i64)]) -> String {
    let given = all.iter().filter(|(_, n)| *n > 0);
    given
        .map(|(r, n)| format!("{n} rated {r} of 5"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn feedback(f: &cmd::Feedback, base: &str) -> Found {
    let mut text = format!(
        "feedback of the last {} days, counted (you cannot read what was written)\nfeature\tfeedbacks\tratings\twithout a rating\ttexts after Not great\trecorded by an agent",
        f.days
    );
    let name = |x: &cmd::FeedbackOf| {
        let key = x.feature.as_deref();
        x.name
            .as_deref()
            .or(key)
            .map_or_else(|| "no feature".to_owned(), cell)
    };
    for x in f.features.iter().take(MAX_ROWS) {
        text.push_str(&format!(
            "\n{}\t{}\t{}\t{}\t{}\t{}",
            name(x),
            x.total,
            ratings(&x.by_rating),
            x.unrated,
            x.not_great,
            x.recorded
        ));
    }
    let mean = f
        .mean
        .map_or_else(String::new, |m| format!(", mean rating {m:.1} of 5"));
    text.push_str(&format!("\nall: {} feedbacks{mean}", f.total));
    if f.capped {
        text.push_str("\nthere was more than what is read: the oldest are not counted");
    }
    match f.themes {
        cmd::Themes::Off => text.push_str("\nthemes: off for this project"),
        cmd::Themes::Admins => text.push_str("\nthemes: only an admin can ask about them"),
        cmd::Themes::Unread => text.push_str("\nthe themes could not be read"),
        cmd::Themes::Renewed => {
            text.push_str("\nthemes: being made again, somebody was erased within the hour");
        }
        cmd::Themes::Given => {
            text.push_str("\n\nfeature\ttheme\ttexts");
            for x in f.features.iter().take(MAX_ROWS) {
                for (theme, n) in x.themes.iter().take(THEMES) {
                    text.push_str(&format!("\n{}\t{}\t{n}", name(x), cell(theme)));
                }
            }
        }
    }
    let at = format!("{base}/feedback");
    let period = format!("last {} days", f.days);
    let of = |value: i64, text: String| fact(Some(compact(value)), text, "Feedback", &period, &at);
    let word = |n: i64| if n == 1 { "feedback" } else { "feedbacks" };
    let mut facts = vec![of(f.total, format!("{} in all{mean}", word(f.total)))];
    for x in f.features.iter().filter(|x| x.feature.is_some()) {
        if x.total > 0 {
            let given = ratings(&x.by_rating);
            let given = if given.is_empty() {
                given
            } else {
                format!(": {given}")
            };
            facts.push(of(
                x.total,
                format!("{} about {}{given}", word(x.total), name(x)),
            ));
        }
        for (theme, n) in x.themes.iter().take(THEMES) {
            let texts = if *n == 1 { "text" } else { "texts" };
            let n = i64::try_from(*n).unwrap_or(i64::MAX);
            facts.push(of(n, format!("{texts} about {}: {}", name(x), cell(theme))));
        }
    }
    Found {
        themes: f.features.iter().any(|x| !x.themes.is_empty()),
        ..Found::new(text, "Feedback", at.clone(), facts)
    }
}
