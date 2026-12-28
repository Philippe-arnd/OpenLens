//! "Production right now" (#614): the status strip at the top of the
//! board, one cell per question (is the app up, what was concluded on the
//! latest release (#1145), how are the key actions doing (#623), what
//! incident is open, what setup is left). Each cell has a dot, a word or a
//! number (the colour is never the only cue), one line of detail and a
//! link. A release and the key actions are green only when a finding says
//! so: a number alone has no colour. On a share link
//! the cells are not links and Setup is left out.

use crate::*;
use openlens_engine::board_backend::ServerLine;
use openlens_engine::board_verdict::LatestRelease;
use openlens_engine::verdict::Report;

/// One cell: tone (`good`, `warn`, `bad`, `muted`), what it is about,
/// the state in a word or two, one line of detail and where to act.
struct Cell {
    tone: &'static str,
    key: String,
    word: String,
    detail: String,
    href: String,
}

/// A Unix time in the reader's zone.
fn since(t: i64, tz: &str) -> String {
    chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| {
        local_time(&d.format("%Y-%m-%d %H:%M:%S").to_string(), tz, false)
    })
}

/// ` No event since …`, once the last event is an hour old: a figure next
/// to the state, which only the probe decides (#1143).
fn quiet(s: &openlens_engine::commands::alerts::Status, tz: &str) -> String {
    s.last_event
        .filter(|t| chrono::Utc::now().timestamp() - t >= 3600)
        .map(|t| format!(" · no event since {}", since(t, tz)))
        .unwrap_or_default()
}

/// The app: up, down, under maintenance, or not watched. Missing traffic
/// is an open incident, not an outage (#1151, D-196).
fn app(pid: &str, s: &openlens_engine::commands::alerts::Status, tz: &str) -> Cell {
    let at = s.since.map(|t| since(t, tz)).unwrap_or_default();
    let uptime = format!("/p/{pid}/uptime");
    let (tone, word, detail, href) = match s.state {
        "up" => (
            "good",
            "Up",
            format!("Its checks pass{}", quiet(s, tz)),
            uptime,
        ),
        "down" => ("bad", "Down", format!("Down since {at}"), uptime),
        "maintenance" => (
            "info",
            "Maintenance",
            format!("Planned work since {at}"),
            uptime,
        ),
        "off" => (
            "muted",
            "Not watched",
            format!("No app address to check{}", quiet(s, tz)),
            format!("/p/{pid}/settings#project"),
        ),
        _ => ("muted", "Waiting", "No check yet".to_owned(), uptime),
    };
    Cell {
        tone,
        key: "App".into(),
        word: word.into(),
        detail,
        href,
    }
}

/// The error share of a release, before and now, with its samples: what
/// the cell gives while nobody has concluded.
fn error_share(r: &Report) -> String {
    let Some(c) = r.checks.iter().find(|c| c.key == "error_rate") else {
        return "Not analysed yet; no session to compare".to_owned();
    };
    match c.previous {
        Some(p) => format!(
            "Sessions with errors {} → {} (n {} → {})",
            pct(p),
            pct(c.current),
            c.n_previous.unwrap_or(0),
            c.n.unwrap_or(0)
        ),
        None => format!(
            "Sessions with errors {} (n {})",
            pct(c.current),
            c.n.unwrap_or(0)
        ),
    }
}

/// The newest release of the environment, and what its finding concludes.
fn release(pid: &str, env: &str, l: &LatestRelease) -> Cell {
    let href = format!("/p/{pid}/releases?env={}", url_enc(env));
    let (tone, key, word, detail) = match l {
        LatestRelease::NoRelease => (
            "muted",
            "Latest release".to_owned(),
            "None yet".to_owned(),
            format!("No release with traffic in {env} lately"),
        ),
        LatestRelease::Unavailable { .. } => (
            "muted",
            "Latest release".to_owned(),
            "Not compared".to_owned(),
            "It could not be compared now".to_owned(),
        ),
        LatestRelease::Compared(r) => {
            let key = format!("Release {}", r.release);
            match &r.finding {
                Some(f) => {
                    let said = &f.latest.said;
                    let tone = match said.conclusion.as_str() {
                        "regressed" => "bad",
                        "healthy" => "good",
                        _ => "muted",
                    };
                    let mut word = said.conclusion.replace('_', " ");
                    if let Some(c) = word.get_mut(..1) {
                        c.make_ascii_uppercase();
                    }
                    // A shared board says the conclusion, never who wrote what.
                    let detail = if shared() {
                        error_share(r)
                    } else {
                        format!("{} ({})", said.reason, f.byline())
                    };
                    (tone, key, word, detail)
                }
                None => (
                    "muted",
                    key,
                    openlens_engine::verdict::NOT_ANALYSED.to_owned(),
                    error_share(r),
                ),
            }
        }
    };
    Cell {
        tone,
        key,
        word,
        detail,
        href,
    }
}

/// The key actions (#594 B, #623): the lowest success rate against the
/// length before, with its requests, or none declared (a link to the
/// feature map where they are declared). Numbers, and no word on them
/// (#1145).
fn key_actions(pid: &str, s: &ServerLine) -> Cell {
    let routes = format!("/p/{pid}/routes");
    let seen = s.key_actions.iter().filter(|k| k.requests > 0).count();
    let (tone, word, detail, href) = match s.lowest() {
        _ if s.declared == 0 => (
            "muted",
            "None declared".to_owned(),
            "Mark the routes that must never fail in the feature map".to_owned(),
            format!("/p/{pid}/features"),
        ),
        None => (
            "muted",
            "No requests".to_owned(),
            "No server request to a key action in this window".to_owned(),
            routes,
        ),
        Some(k) => {
            let now = pct(k.success_rate().unwrap_or(1.0));
            let was = k
                .previous_success_rate()
                .map(|p| format!(", was {} of {}", pct(p), compact(k.previous_requests)))
                .unwrap_or_default();
            // A shared route counts once; its other features are named
            // (#999).
            let shared = if k.shared_with.is_empty() {
                String::new()
            } else {
                format!("; shared with {}", k.shared_with.join(", "))
            };
            let lowest = if seen > 1 {
                format!("The lowest of {seen}: ")
            } else {
                String::new()
            };
            (
                "muted",
                format!("{} {now}", k.name),
                format!(
                    "{lowest}{now} of {} requests succeed{was}{shared}",
                    compact(k.requests)
                ),
                routes,
            )
        }
    };
    Cell {
        tone,
        key: "Key actions".into(),
        word,
        detail,
        href,
    }
}

/// The open incidents: how many, and of which kinds.
fn incidents(pid: &str, s: &openlens_engine::commands::alerts::Status) -> Cell {
    let n = s.open.len();
    let mut kinds: Vec<&str> = Vec::new();
    for (rule, _, _) in &s.open {
        let k = crate::live_screens::incident_kind(rule);
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    // An alert channel that failed its last messages (#800): alerts may
    // reach no one, so the cell says it and leads to the Alerts tab.
    // Never on a shared board: labels and hosts are the team's.
    let failing: &[String] = if shared() { &[] } else { &s.failing_channels };
    if n == 0 && !failing.is_empty() {
        return Cell {
            tone: "warn",
            key: "Incidents".into(),
            word: "Alerts failing".to_owned(),
            detail: format!("No open incident; not delivered to {}", failing.join(", ")),
            href: format!("/p/{pid}/settings/alerts#channels"),
        };
    }
    let (tone, word, detail) = if n == 0 {
        ("good", "None".to_owned(), "No open incident".to_owned())
    } else {
        let outage = s.open.iter().any(|o| o.0 == "down");
        let mut detail = kinds
            .iter()
            .take(3)
            .copied()
            .collect::<Vec<_>>()
            .join(" · ");
        if let Some(c) = detail.get_mut(..1) {
            c.make_ascii_uppercase();
        }
        if !failing.is_empty() {
            detail.push_str(" · alert channel failing");
        }
        (
            if outage { "bad" } else { "warn" },
            format!("{n} open"),
            detail,
        )
    };
    Cell {
        tone,
        key: "Incidents".into(),
        word,
        detail,
        href: format!("/p/{pid}/uptime"),
    }
}

/// The setup: required steps left (admins only know them), raw roles the
/// feature map does not name. Nothing once all is done: a cell that says
/// the same every day does not belong on the board (ui-v2.1 §1).
fn setup(pid: &str, b: &Board) -> Option<Cell> {
    let gaps = b.role_gaps.len();
    let roles = |n: usize| {
        if n == 1 {
            "1 unmapped role".to_owned()
        } else {
            format!("{n} unmapped roles")
        }
    };
    let settings = format!("/p/{pid}/settings");
    let map = format!("/p/{pid}/features");
    let (tone, word, detail, href) = match b.setup {
        Some((done, total)) if done < total => (
            "warn",
            format!("{done} of {total} done"),
            if gaps > 0 {
                format!("Required steps left, and {}", roles(gaps))
            } else {
                "Required steps left in Settings".to_owned()
            },
            settings,
        ),
        _ if gaps > 0 => (
            "warn",
            roles(gaps),
            "Roles the feature map does not name yet".to_owned(),
            map,
        ),
        _ if b.map_version.is_none() => (
            "muted",
            "No map".to_owned(),
            "Roles and features come raw: no feature map yet".to_owned(),
            map,
        ),
        _ => return None,
    };
    Some(Cell {
        tone,
        key: "Setup".into(),
        word,
        detail,
        href,
    })
}

/// The strip; nothing when the server set none of its sources (the
/// engine's own board).
pub(super) fn strip(pid: &str, f: &Filters, b: &Board) -> Markup {
    let mut cells = Vec::new();
    if let Some(s) = &b.alerts {
        cells.push(app(pid, s, &f.tz));
    }
    if let Some(l) = &b.latest_release {
        cells.push(release(pid, &f.environment, l));
    }
    if let Some(s) = b
        .server
        .as_ref()
        .filter(|_| b.alerts.is_some() || b.latest_release.is_some())
    {
        cells.push(key_actions(pid, s));
    }
    if let Some(s) = &b.alerts {
        cells.push(incidents(pid, s));
    }
    if !shared() && (b.alerts.is_some() || b.latest_release.is_some()) {
        cells.extend(setup(pid, b));
    }
    if cells.is_empty() {
        return html! {};
    }
    html! {
        section.card.now aria-label="Production right now" {
            @for c in &cells {
                @let body = html! {
                    span.k { span.state-dot aria-hidden="true" {} (c.key) }
                    strong.v { (c.word) }
                    span.s { (c.detail) }
                };
                @if shared() {
                    div class={ "tone-" (c.tone) } { (body) }
                } @else {
                    a class={ "tone-" (c.tone) } href=(c.href) { (body) }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{between, compared, full, page};
    use super::*;
    use openlens_engine::board_backend::KeyAction;

    fn sign_in(errors: i64, before: i64) -> KeyAction {
        KeyAction {
            feature: "sign-in".into(),
            name: "Sign-in".into(),
            requests: 1_000,
            errors,
            previous_requests: 1_000,
            previous_errors: before,
            shared_with: Vec::new(),
        }
    }

    /// The Key actions cell of a board with this server side.
    fn cell(s: ServerLine) -> String {
        let b = Board {
            latest_release: Some(compared(8)),
            server: Some(s),
            ..full()
        };
        let html = page(&b);
        let strip = between(&html, r#"aria-label="Production right now""#, "</section>");
        strip
            .split(r#"class="tone-"#)
            .find(|c| c.contains("Key actions"))
            .unwrap_or_default()
            .to_owned()
    }

    #[test]
    fn the_key_actions_cell_gives_the_lowest_with_its_numbers_or_links_to_the_map() {
        // Its name, its success rate now and before, with the requests, and
        // no word on whether that is bad.
        let c = cell(ServerLine {
            declared: 1,
            key_actions: vec![sign_in(84, 1)],
            ..ServerLine::default()
        });
        assert!(c.starts_with("muted"), "{c}");
        let (now, was) = (pct(1.0 - 84.0 / 1_000.0), pct(1.0 - 1.0 / 1_000.0));
        assert!(c.contains(&format!("Sign-in {now}")), "{c}");
        assert!(
            c.contains(&format!("was {was} of {}", compact(1_000))),
            "{c}"
        );
        assert!(c.contains("/p/p1/routes"), "{c}");
        // None declared: says so and leads to the feature map.
        let c = cell(ServerLine::default());
        assert!(
            c.contains("None declared") && c.contains("/p/p1/features"),
            "{c}"
        );
        assert!(!c.contains('%'), "no empty number: {c}");
        // Declared, but no request in the window: no number either.
        let c = cell(ServerLine {
            declared: 1,
            ..ServerLine::default()
        });
        assert!(c.contains("No requests") && !c.contains('%'), "{c}");
    }

    /// #999: a key action on a shared route names the features sharing it.
    #[test]
    fn a_shared_key_action_names_the_features_sharing_it() {
        let c = cell(ServerLine {
            declared: 2,
            key_actions: vec![KeyAction {
                shared_with: vec!["reopen-task".into()],
                ..sign_in(84, 1)
            }],
            ..ServerLine::default()
        });
        assert!(c.contains("Sign-in") && c.contains("reopen-task"), "{c}");
    }

    #[test]
    fn a_board_that_did_not_read_the_server_side_has_no_key_actions_cell() {
        let b = Board {
            latest_release: Some(compared(8)),
            ..full()
        };
        let html = page(&b);
        let strip = between(&html, r#"aria-label="Production right now""#, "</section>");
        assert!(!strip.contains("Key actions"), "{strip}");
    }
}
