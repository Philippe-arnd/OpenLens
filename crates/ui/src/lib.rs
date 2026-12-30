//! Web dashboard: server-rendered HTML (maud) and SVG charts, no client-side
//! JavaScript (D-011).
//!
//! Minimal, colourful and efficient, with a playful touch: stat tiles that
//! tilt a little on hover, a colour-blob logo that slowly changes shape, friendly copy. Motion
//! respects `prefers-reduced-motion`; dark mode follows the system.
//!
//! Layer: L4 (see `docs/architecture.md`).

use maud::{Markup, PreEscaped, html};

mod admin_about;
mod admin_ai;
mod admin_audit;
mod admin_status;
mod admin_storage;
mod admin_tokens;
mod ai_outcomes;
mod alert_channels;
mod alert_routing;
mod analysed;
mod announcements;
mod approvals;
pub use approvals::approvals_card;
mod ask;
mod audit_words;
pub mod bars;
mod board;
mod board_job;
mod capacity;
mod check_ins;
mod components;
mod connect_app;
mod cost;
mod css;
mod delivery;
mod dependencies_table;
mod page_parts;
pub use css::CSS;
mod errors_page;
pub use errors_page::{ErrorsView, errors};
mod detail;
mod entry;
mod environments;
mod events;
mod explore;
mod feature_dots;
mod feature_health;
mod feature_overview;
mod feature_page;
mod features;
mod features_list;
mod form_errors;
mod person_page;
mod person_story;
mod struggle;
pub use form_errors::FormErrors;
mod browser_zone;
mod copy_button;
mod dialog_script;
mod digest_email;
mod digest_page;
mod digest_story;
pub mod draw;
pub mod feature_line;
mod feedback_page;
mod filter_bar;
mod filters_script;
mod flags_page;
mod flow;
mod forms_page;
mod get_started;
mod glossary;
mod goals;
mod goto;
pub use feedback_page::{FeedbackView, feedback_page};
mod handbook;
pub use handbook::handbook_page;
mod heatmap;
mod icons;
mod info_script;
pub use info_script::{INFO_JS, info_file, info_src, info_tag};
mod list_cells;
pub use list_cells::Days;
mod cards_script;
pub use cards_script::{CARDS_JS, cards_file, cards_src, cards_tag};
mod goal_script;
pub use goal_script::{GOAL_JS, goal_file, goal_src, goal_tag};
mod live;
mod live_screens;
mod maintainers;
mod maintenance;
mod manage;
pub mod measure;
mod replay_story;
pub use replay_story::ReplayView;
mod my_tokens;
mod nav_drawer;
mod next_actions;
mod orders;
mod product_memory;
pub use orders::{OrderRule, OrdersView, orders_line};
mod palette_script;
mod password_toggle;
mod player_assets;
mod toast_script;
pub use browser_zone::{TZ_JS, tz_file, tz_src, tz_tag, with_tz_script};
pub use copy_button::{COPY_JS, copy_file, copy_src, copy_tag};
pub use dialog_script::{DIALOG_JS, dialog_file, dialog_src, dialog_tag};
pub use filters_script::{FILTERS_JS, filters_file, filters_src, filters_tag};
pub use palette_script::{PALETTE_JS, palette_file, palette_src, palette_tag};
pub use password_toggle::{
    PASSWORD_TOGGLE_JS, password_toggle_file, password_toggle_src, password_toggle_tag,
};
pub use player_assets::{
    PLAYER_CSS, PLAYER_JS, player_css_file, player_css_href, player_js_file, player_js_src,
};
pub use toast_script::{TOAST_JS, toast_file, toast_src, toast_tag};
mod page_head;
pub use page_head::{PageHead, days_read, list_sentence, moment, page_head, shown_of};
mod pages_page;
mod people;
mod portfolio;
mod profile;
mod project_settings;
mod release_impact;
mod release_notes;
mod release_runtime;
mod release_top;
mod release_verdict;
mod releases;
mod releases_list;
mod replays_page;
mod routes_page;
mod rule_dialog;
mod rules_page;
mod s3_holdings;
mod searches;
mod setting_line;
mod setup_activity;
mod setup_progress;
pub use setup_progress::{SetupProgress, by_words, project_setup_steps, setup_progress_page};
mod shell;
mod table_names;
mod tables;
pub use tables::PeopleNames;
pub(crate) use tables::family_label;
mod instance_status;
pub mod rows;
pub mod shapes;
mod slo;
mod status_page;
mod surveys_page;
pub use instance_status::instance_status_page;
mod team;
mod timeline_page;
mod totp;
mod uptime_page;
mod uptime_views;
mod users_page;
mod vitals;
mod waiting;
pub use waiting::{ShellFilters, waiting_page, waiting_shell};
mod world;
pub use admin_about::*;
pub use admin_ai::*;
pub use admin_audit::*;
pub use admin_status::*;
pub use admin_storage::*;
pub use admin_tokens::*;
pub use alert_channels::{
    CHANNEL_TEST_FAILED, ChannelAddFailed, ChannelsCard, EmailLine, alert_channels_card,
    alert_channels_page, channel_field,
};
pub use announcements::{
    NOTICE_DELETE_WORD, NoticeForm, NoticeRow, NoticesView, OfferRow, linked, notice_page, notices,
};
pub use ask::{AskChart, AskFact, AskTurn, AskView, NOT_APPLIED, ask};
pub use board::*;
pub use board_job::{JobView, board_job};
pub use check_ins::{CheckInRow, CheckInsView, check_ins_card};
pub use components::*;
pub use connect_app::*;
pub use cost::{board_confirm, period_confirm};
pub use detail::{Confirm, Pending, RowActions};
pub use digest_email::{EmailPart, EmailView, email_html};
pub use digest_page::*;
pub use entry::{
    WelcomeAccount, login, login_continue, message, message_html, welcome, welcome_account,
};
pub use events::{Curve, EventCount, EventsView, events};
pub use explore::*;
pub use feature_overview::{FeatureMeasure, FeatureOverview};
pub use feature_page::*;
pub use features::*;
pub use features_list::*;
pub use flags_page::*;
pub use flow::*;
pub use forms_page::*;
pub use get_started::*;
pub(crate) use glossary::{th_def, th_num, vital_info};
pub use goals::*;
pub use goto::{GotoPlace, goto_all, goto_results, goto_sections, set_latest_release_source};
pub use heatmap::*;
pub use icons::icon;
pub use live::{LiveView, live};
pub use maintainers::{MemberStart, SharedProject, invite_maintainers_page, member_start_page};
pub use maintenance::{MaintenanceRow, MaintenanceView};
pub use manage::*;
pub use my_tokens::{MyTokensView, my_tokens};
pub use next_actions::{
    ActionsAt, PastView, RecommendationAt, next_actions, next_history, recommendation,
};
use openlens_engine::{Board, EventRow, Filters};
pub use pages_page::*;
pub use people::*;
pub use person_page::{PersonPage, person};
pub use portfolio::portfolio;
pub use profile::*;
pub use project_settings::*;
pub use release_top::TopRelease;
pub use releases::*;
pub use replays_page::*;
pub use routes_page::{RoutesAsk, routes_page};
pub use rule_dialog::{DaysAndHours, RuleForm, Watch};
pub use rules_page::{AlwaysOn, RulesPage, rules_page};
pub use s3_holdings::S3Holdings;
pub(crate) use shell::{Crumbs, NAV, layout, layout_in, layout_with, population_note};
pub use shell::{
    FILTERS_END, FILTERS_START, MenuProject, NavProject, PAGE_START, set_admin_source,
    set_icon_source, set_name_source, set_nav_project_source, set_payment_source,
    set_population_source, set_portfolio_source, set_projects_source, set_signed_source,
    set_waiting_source,
};
pub use slo::{AvailabilityView, availability_card};
pub use status_page::{StatusComponentRow, StatusPageCard, state_words, status_page};
pub use surveys_page::*;
pub use team::*;
pub use timeline_page::*;
pub use totp::{TotpCard, login_code, totp_recovery_codes};
pub use uptime_page::*;
pub use users_page::*;

/// The stylesheet's file name under `/assets/app/`: the start of its
/// SHA-256 and `.css`. A new release changes the name, so the browser may
/// keep the file for a year (#579).
pub fn css_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| hashed_name(&CSS, "css"))
}

/// An immutable asset's file name: the start of its SHA-256, then `ext`
/// (the stylesheet, the dashboard's scripts, and the SDK's lazy bundles,
/// #675).
pub fn hashed_name(body: &str, ext: &str) -> String {
    use sha2::Digest;
    use std::fmt::Write;
    let digest = sha2::Sha256::digest(body.as_bytes());
    let mut name = String::with_capacity(20);
    for b in digest.iter().take(8) {
        let _ = write!(name, "{b:02x}");
    }
    name.push('.');
    name.push_str(ext);
    name
}

/// Where every page links the stylesheet: `/assets/app/<hash>.css`.
pub fn css_href() -> &'static str {
    static HREF: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HREF.get_or_init(|| format!("/assets/app/{}", css_file()))
}

/// The favicon: the logo blob, still.
pub const FAVICON: &str = include_str!("../assets/favicon.svg");

/// Project summary used in the header and empty states.
pub struct ProjectInfo<'a> {
    /// Id.
    pub id: &'a str,
    /// Display name.
    pub name: &'a str,
    /// Capture key.
    pub key: &'a str,
}

/// A newer release (#198), and whether it fixes security advisories (#416).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    /// Its tag, e.g. `v0.5.0`.
    pub tag: String,
    /// Its notes carry a *Security* section.
    pub security: bool,
}

/// Where the daily check for a newer release stands (#1415).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateCheck {
    /// The checks are turned off (`OPENLENS_UPDATE_CHECK=off`).
    pub off: bool,
    /// The newer release, when one is known.
    pub newer: Option<Update>,
    /// When GitHub last answered, since the server started (Unix seconds).
    pub checked_at: Option<i64>,
    /// The last try got no answer.
    pub failed: bool,
}

static UPDATE: std::sync::RwLock<UpdateCheck> = std::sync::RwLock::new(UpdateCheck {
    off: false,
    newer: None,
    checked_at: None,
    failed: false,
});

/// Record where the check for a newer release stands (the server runs it
/// once a day), for the footer of every page and the About page.
pub fn set_update_check(check: UpdateCheck) {
    if let Ok(mut u) = UPDATE.write() {
        *u = check;
    }
}

fn update_check() -> UpdateCheck {
    UPDATE.read().map(|u| u.clone()).unwrap_or_default()
}

fn update_available() -> Option<Update> {
    update_check().newer
}

/// The footer's update notice: louder for a security release.
fn update_notice(u: &Update) -> Markup {
    let href = format!(
        "https://github.com/Philippe-arnd/OpenLens/releases/tag/{}",
        u.tag
    );
    html! {
        @if u.security {
            " · " a.update-security href=(href) { "Security update available: " (u.tag) " — fixes published advisories, upgrade soon" }
        } @else {
            " · " a href=(href) { "Update available: " (u.tag) }
        }
    }
}

/// Format a count compactly: 1,284 / 12.9K / 4.2M.
pub fn compact(n: i64) -> String {
    let a = n.unsigned_abs() as f64;
    let sign = if n < 0 { "-" } else { "" };
    if a < 10_000.0 {
        let s = n.unsigned_abs().to_string();
        let mut out = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(c);
        }
        format!("{sign}{out}")
    } else if a < 1_000_000.0 {
        format!("{sign}{:.1}K", a / 1_000.0)
    } else {
        format!("{sign}{:.1}M", a / 1_000_000.0)
    }
}

/// Percent-encode a query value or one path segment: everything but the
/// unreserved characters. A slash too, so an id such as `tenant/42` stays
/// in its segment (axum decodes it after matching the route).
pub fn url_enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A share in words, by the one rounding rule (docs/kpis.md, *Rounding*).
pub fn pct(r: f64) -> String {
    openlens_engine::shares::words(r)
}

/// A 95% range in words (#1097): "61% to 78%".
pub(crate) fn range_words(r: openlens_engine::ranges::Range) -> String {
    format!("{} to {}", pct(r.low), pct(r.high))
}

/// A share with its 95% range on hover (#1097, D-240).
pub(crate) fn ranged(share: f64, range: Option<openlens_engine::ranges::Range>) -> Markup {
    html! {
        @match range {
            Some(r) => span title={ "95% range: " (range_words(r)) } { (pct(share)) },
            None => (pct(share)),
        }
    }
}

/// A UTC timestamp (`2026-11-23 10:04:05.123`, `T` or space, optional
/// `Z`) shown in the reader's time zone as `YYYY-MM-DD HH:MM[:SS]` (#215).
/// Unparseable input is shown as it came.
pub fn local_time(ts: &str, tz: &str, seconds: bool) -> String {
    let fmt = if seconds {
        "%Y-%m-%d %H:%M:%S"
    } else {
        "%Y-%m-%d %H:%M"
    };
    let t = ts.trim().trim_end_matches('Z').replace('T', " ");
    let t = t.split('+').next().unwrap_or(&t).to_owned();
    let parsed = chrono::NaiveDateTime::parse_from_str(&t, "%Y-%m-%d %H:%M:%S%.f")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(&t, "%Y-%m-%d %H:%M"));
    match (parsed, tz.parse::<chrono_tz::Tz>()) {
        (Ok(n), Ok(z)) => n.and_utc().with_timezone(&z).format(fmt).to_string(),
        (Ok(n), Err(_)) => n.format(fmt).to_string(),
        _ => ts
            .get(..if seconds { 19 } else { 16 })
            .unwrap_or(ts)
            .to_owned(),
    }
}

/// Short label of a time zone for headers ("Europe/Paris" → "Paris").
fn tz_label(tz: &str) -> &str {
    tz.rsplit('/').next().unwrap_or(tz)
}

/// Format seconds as "4m 12s".
pub fn duration(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m {}s", s / 60, s % 60),
        _ => format!("{}h {}m", s / 3600, (s % 3600) / 60),
    }
}

thread_local! {
    static SHARED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The reader's display choices (#300): the theme and the sidebar. The
/// server says where to read them ([`set_prefs_source`]); `layout()`
/// writes them on `<html>`, so nothing rewrites the page afterwards.
#[derive(Debug, Clone, Copy, Default)]
pub struct Prefs {
    /// `light` or `dark`; `None` follows the system.
    pub theme: Option<&'static str>,
    /// The sidebar is folded.
    pub nav_collapsed: bool,
}

static PREFS: std::sync::OnceLock<fn() -> Prefs> = std::sync::OnceLock::new();

/// Where pages read the current request's [`Prefs`] (the server keeps them
/// per request). Set once; later calls are ignored.
pub fn set_prefs_source(source: fn() -> Prefs) {
    let _ = PREFS.set(source);
}

fn prefs() -> Prefs {
    PREFS.get().map_or_else(Prefs::default, |f| f())
}

/// Is the page being rendered for a share link (#229)?
fn shared() -> bool {
    SHARED.with(std::cell::Cell::get)
}

/// Render a page for a read-only share link (#229): no sidebar, no
/// filters, no links that need a login; a banner says what it is.
pub fn render_shared(f: impl FnOnce() -> Markup) -> Markup {
    SHARED.with(|s| s.set(true));
    let m = f();
    SHARED.with(|s| s.set(false));
    m
}

/// Raw HTML escape hatch for tests.
pub fn render(m: Markup) -> String {
    let PreEscaped(s) = m;
    s
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Whether `html` holds an ISO time (`…6T20:49`) rather than the
    /// `YYYY-MM-DD HH:MM` the screens print (#556).
    pub(crate) fn has_iso_time(html: &str) -> bool {
        html.as_bytes().windows(5).any(|w| {
            w[0].is_ascii_digit()
                && w[1] == b'T'
                && w[2].is_ascii_digit()
                && w[3].is_ascii_digit()
                && w[4] == b':'
        })
    }

    #[test]
    fn a_security_release_gets_a_louder_notice() {
        let plain = update_notice(&Update {
            tag: "v0.5.0".into(),
            security: false,
        })
        .into_string();
        let sec = update_notice(&Update {
            tag: "v0.5.0".into(),
            security: true,
        })
        .into_string();
        assert!(plain.contains("Update available: v0.5.0"));
        assert!(!plain.contains("update-security"));
        assert!(sec.contains("class=\"update-security\""));
        assert!(sec.contains("Security update available: v0.5.0"));
        assert!(sec.contains("releases/tag/v0.5.0"));
    }

    /// Every card of Home opens its detail (#409): a new one leads
    /// somewhere, or says `no_detail` on purpose.
    #[test]
    fn every_card_of_home_leads_somewhere() {
        let src = include_str!("board/mod.rs");
        let body = [
            &src[src.find("pub fn board(").unwrap()..],
            include_str!("board/measures.rs"),
            include_str!("board/features.rs"),
            include_str!("board/tasks.rs"),
            include_str!("board/findings.rs"),
        ]
        .concat();
        // Every card title (`h2.x`, `h2 id=…`, `h2 {`) opens its page, or
        // says why not.
        for line in body.lines().filter(|l| {
            let l = l.trim_start();
            l.starts_with("h2.") || l.starts_with("h2 ") || l.starts_with("h2#")
        }) {
            assert!(line.contains("no_detail"), "card without a detail: {line}");
        }
        // The other cards left for the pages that own them (#620): no
        // disclosure stays on the board, and the one block no card or tile
        // pointed at, the paths to a first success, has its link.
        assert!(!body.contains("details.card"), "a disclosure on the board");
        assert!(body.contains(r#"a href=(detail_url(pid, "/flows?to=success", f))"#));
        let f = Filters {
            environment: "production".into(),
            role: Some("admin".into()),
            internal: true,
            ..Filters::default()
        };
        assert_eq!(
            detail_url("d", "/errors", &f),
            "/p/d/errors?env=production&role=admin&internal=1"
        );
        assert_eq!(
            detail_url("d", "/breakdown?by=role", &f),
            "/p/d/breakdown?by=role&env=production&role=admin&internal=1"
        );
    }
}

#[cfg(test)]
mod pages_page_tests;

#[cfg(test)]
mod behaviour_tests;

#[cfg(test)]
mod colour_tests;

#[cfg(test)]
mod diff_tests {
    #[test]
    fn line_diff_keeps_common_lines() {
        let d = super::line_diff("a\nb\nc\n", "a\nx\nc\nd\n");
        let s: String = d.iter().map(|(c, l)| format!("{c}{l};")).collect();
        assert_eq!(s, " a;-b;+x; c;+d;");
        assert!(super::line_diff("", "").is_empty());
    }
}

#[cfg(test)]
mod feedback_tests;

#[cfg(test)]
mod motion_tests;

#[cfg(test)]
mod script_rule_tests;

#[cfg(test)]
mod css_budget_tests {
    /// The gzip budget of the stylesheet (docs/design/ui-v2/README.md §3.1),
    /// revised in #579 to the pruned size rounded up to the next kB, then
    /// to 24 kB with the owner's OK (#841) for the onboarding's icons and
    /// motion, then to 28 kB for the v3 data views (D-167), then to
    /// 34 kB for UI v4 (D-377): the hashed, immutable URL makes it a
    /// once-per-release download.
    const BUDGET_GZ: usize = 34 * 1024;

    fn gzip_best(s: &str) -> usize {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        gz.write_all(s.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
        gz.finish().unwrap_or_else(|e| panic!("{e}")).len()
    }

    #[test]
    fn the_stylesheet_stays_within_its_gzip_budget() {
        let size = gzip_best(&crate::CSS);
        assert!(
            size <= BUDGET_GZ,
            "the stylesheet is {size} bytes gzipped, over its {BUDGET_GZ}-byte budget (§3.1)"
        );
    }
}
