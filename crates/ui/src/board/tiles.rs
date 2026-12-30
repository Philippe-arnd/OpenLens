//! Is the product getting better? (#616, #1059): five tiles, one number
//! each, How people feel when the mood check asked someone (#1118), and
//! Revenue when there is revenue. The whole tile links to its
//! page (a plain card on a share link); it shows the value and what it
//! is compared with: a delta that carries an icon and a sign besides its
//! colour, a grade against its reference, or nothing (no arrow) when
//! there is no comparison. A tile with a daily series ends with its
//! curve over the window and the days before it, the releases marked.
//! The definition (#405) opens from an ⓘ button as a native popover,
//! next to the link rather than inside it (no nested interactive
//! content).

use crate::*;
use openlens_engine::BoardBlock;

/// How a number moved.
pub(crate) struct Delta {
    /// `good` or `bad` when the range of the change leaves out zero, else
    /// `flat` (D-253).
    pub(crate) tone: &'static str,
    /// `up`, `down` or `right` (the same).
    pub(crate) glyph: &'static str,
    /// The signed change: "+12%", "−0.4 pts".
    pub(crate) text: String,
    /// The 95% range of the change, in words, when it is known.
    pub(crate) range: Option<String>,
}

/// `d` with its sign, a real minus.
fn signed(d: f64, decimals: usize) -> String {
    format!("{d:+.decimals$}").replacen('-', "−", 1)
}

/// A count or an amount against the one before, as a relative change. It has
/// no range, so an arrow and no colour. None when there is nothing to
/// compare with.
pub(crate) fn delta(now: f64, before: f64) -> Option<Delta> {
    if !now.is_finite() || !before.is_finite() || before <= 0.0 {
        return None;
    }
    Some(relative((now - before) / before))
}

/// A relative change, as [`delta`] shows it.
pub(crate) fn relative(change: f64) -> Delta {
    let d = change * 100.0;
    Delta {
        tone: "flat",
        glyph: arrow(d, d.abs() < 0.5),
        text: format!("{}%", signed(d, 0)),
        range: None,
    }
}

/// The arrow of a change; `same` when it is shown as 0.
fn arrow(d: f64, same: bool) -> &'static str {
    if same {
        "right"
    } else if d > 0.0 {
        "up"
    } else {
        "down"
    }
}

/// `k` of `n` against `was_k` of `was_n`, in points, with the 95% range of
/// the change. It is better or worse only when that range leaves out zero.
/// `higher_good`: up is better.
fn share_delta(now: (i64, i64), was: (i64, i64), higher_good: bool) -> Option<Delta> {
    let (low, high) = openlens_engine::stats::difference(now.0, now.1, was.0, was.1)?;
    let d = (now.0 as f64 / now.1 as f64 - was.0 as f64 / was.1 as f64) * 100.0;
    let decimals = if d.abs() < 10.0 { 1 } else { 0 };
    Some(Delta {
        tone: if low <= 0.0 && high >= 0.0 {
            "flat"
        } else if (d > 0.0) == higher_good {
            "good"
        } else {
            "bad"
        },
        glyph: arrow(d, d.abs() < 0.05),
        text: format!("{} pts", signed(d, decimals)),
        range: Some(format!(
            "95% range of the change: {} to {} points",
            signed(low * 100.0, 1),
            signed(high * 100.0, 1)
        )),
    })
}

/// The sessions with an error, of all.
fn failed(s: &openlens_engine::Sessions) -> (i64, i64) {
    ((s.error_rate * s.count as f64).round() as i64, s.count)
}

/// A delta: icon, signed change, and in words, for screen readers and on
/// hover, what the colour or the arrow says, with the range.
pub(crate) fn delta_mark(d: &Delta) -> Markup {
    let word = match d.tone {
        "good" => "better",
        "bad" => "worse",
        _ => match d.glyph {
            "up" => "up",
            "down" => "down",
            _ => "the same",
        },
    };
    let title = d
        .range
        .as_ref()
        .map_or_else(|| word.to_owned(), |r| format!("{word}. {r}"));
    html! {
        span class={ "delta " (d.tone) } title=(title) {
            (icon(d.glyph)) (d.text) span.sr-only { " (" (word) ")" }
        }
    }
}

/// What a tile shows besides its label.
pub(crate) struct Kpi {
    /// The value (a `small` may follow the number).
    pub(crate) value: Markup,
    /// One line under the value.
    pub(crate) sub: String,
    /// The delta and what it is compared with ("vs the 10 days before").
    pub(crate) moved: Option<(Delta, String)>,
    /// A grade instead of a delta (`good`, `needs-improvement`, `poor`)
    /// and its reference ("good ≤ 2.5 s").
    pub(crate) graded: Option<(String, String)>,
    /// A second line under the first (the Quality tile's server side).
    pub(crate) more: Option<String>,
}

/// The ids of a tile's definition button and popover.
fn def_id(label: &str) -> String {
    let slug: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("kpi-{slug}")
}

/// A board tile that opens `href` (#409), its daily `curve` last
/// (#1059). No tile stands out: which number matters is for a finding
/// (#1148).
pub(super) fn kpi_to(href: &str, label: &str, k: Kpi, curve: Markup) -> Markup {
    kpi_card(Some(href), label, k, curve)
}

/// A plain tile when `href` is none: a detail page's own numbers (People
/// screens, #550), which lead nowhere else.
pub(crate) fn kpi_tile(href: Option<&str>, label: &str, k: Kpi) -> Markup {
    kpi_card(href, label, k, html! {})
}

fn kpi_card(href: Option<&str>, label: &str, k: Kpi, curve: Markup) -> Markup {
    let id = def_id(label);
    let inner = html! {
        div.kpi-head { span { (label) } }
        div.kpi-value { (k.value) }
        @if !k.sub.is_empty() { p.kpi-sub { (k.sub) } }
        @if let Some(m) = &k.more { p.kpi-sub { (m) } }
        @if let Some((d, against)) = &k.moved {
            div.kpi-foot { (delta_mark(d)) span { (against) } }
        } @else if let Some((rating, against)) = &k.graded {
            div.kpi-foot { (status(rating)) span { (against) } }
        }
        (curve)
    };
    html! {
        div.kpi-slot {
            @match href.filter(|_| !shared()) {
                Some(href) => a.card.kpi href=(href) { (inner) },
                None => div.card.kpi { (inner) },
            }
            @if let Some(def) = crate::glossary::definition(label) {
                button.info type="button" id={ (id) "-btn" } popovertarget=(id) aria-label={ "Definition: " (label) } { (icon("info")) }
                div.kpi-pop popover="auto" id=(id) { strong { (label) } " " (def) }
            }
        }
    }
}

/// "no value yet": a tile with nothing to count says so instead of a
/// zero (rule 11).
fn none_yet() -> Markup {
    html! { "—" }
}

/// A tile whose block could not be read (D-269): the note at the top of the
/// board says why.
fn unread_tile() -> Kpi {
    Kpi {
        value: none_yet(),
        sub: "could not be read now".to_owned(),
        moved: None,
        graded: None,
        more: None,
    }
}

/// The Reach line under the active users: known users, the role split
/// and today's active users so far (#613: never the headline).
fn reach_sub(b: &Board, f: &Filters, period: &str) -> String {
    let users = &b.users;
    // With anonymous users (D-322), the headline is of an average day, and
    // the known people are no total it is a part of.
    let average = b.population.is_some();
    let mut parts = vec![if average {
        format!("a day on average, {period}")
    } else {
        period.to_owned()
    }];
    if users.known > 0 {
        parts.push(if average {
            format!("{} known in detail", compact(users.known))
        } else {
            format!("of {} known", compact(users.known))
        });
    }
    // The split is of everyone: with a role filter it says nothing more.
    if f.role.is_none() {
        let roles: Vec<String> = b
            .roles
            .iter()
            .filter(|r| r.users > 0)
            .filter_map(|r| Some(format!("{}: {}", r.role.as_deref()?, compact(r.users))))
            .take(3)
            .collect();
        if !roles.is_empty() {
            parts.push(roles.join(", "));
        }
    }
    // With anonymous users, `dau` is the larger of two days.
    parts.push(if average {
        format!(
            "{} on the fuller of today and yesterday",
            compact(users.dau)
        )
    } else {
        format!("{} today, so far", compact(users.dau))
    });
    parts.join(" · ")
}

/// The Quality tile's server side (#623): the share of server requests
/// answered 5xx over the same window, or that there is none to read;
/// nothing when the board did not read them.
fn server_line(b: &Board) -> Option<String> {
    if b.is_unread(BoardBlock::Server) {
        return Some("The server requests could not be read now".to_owned());
    }
    let s = b.server.as_ref()?;
    Some(match s.error_rate() {
        Some(r) => format!("{} of server requests answered 5xx", pct(r)),
        None => "No server request stats in this window".to_owned(),
    })
}

/// The *Active accounts* tile (#1060, D-216): how many of the listed
/// accounts had an active user in the last 30 days, and the largest falls
/// of their share of active users (accounts with fewer than 3 users are
/// never named). No colour: the number is not judged. A share link names no
/// account.
fn accounts_tile(a: &openlens_engine::board_focus::AccountsTile) -> Kpi {
    let falls: Vec<String> = a
        .falls
        .iter()
        .map(|(name, change)| format!("{name} ↓ {:.0} pts", -change * 100.0))
        .collect();
    Kpi {
        value: html! { (a.active) small { "of " (compact(a.listed as i64)) } },
        sub: if shared() {
            "had an active user, 30 days".to_owned()
        } else if falls.is_empty() {
            "none lost active users, 30 days".to_owned()
        } else {
            falls.join(", ")
        },
        moved: None,
        graded: None,
        more: a
            .truncated
            .then(|| "Only part of the accounts could be read".to_owned()),
    }
}

/// The *How people feel* tile (#1118, D-178, D-215): the mood check's net
/// score and its range, and the difference with the window before, in
/// points with its own range. Neither is called good or bad.
fn mood_tile(m: &openlens_engine::mood_score::MoodScore, period: &str) -> Kpi {
    use openlens_engine::mood_score::show;
    let asked = m
        .answer_rate
        .map(|r| format!("{} of those asked answered", pct(r)));
    let Some(n) = m.net else {
        return Kpi {
            value: none_yet(),
            sub: format!("No answer, {period}"),
            moved: None,
            graded: None,
            more: asked,
        };
    };
    let moved = m.change.zip(m.before).map(|(d, before)| {
        let glyph = if d.score > 0.0 {
            "up"
        } else if d.score < 0.0 {
            "down"
        } else {
            "right"
        };
        let delta = Delta {
            tone: "flat",
            glyph,
            text: format!("{} pts", signed(d.score, 0)),
            range: None,
        };
        let was = format!(
            "was {}; the difference is {} to {}",
            show(before.score),
            show(d.low),
            show(d.high)
        );
        (delta, was)
    });
    Kpi {
        value: html! { (show(n.score)) small { "net" } },
        sub: format!(
            "range {} to {} · {} {}, {period}",
            show(n.low),
            show(n.high),
            compact(m.answers),
            if m.answers == 1 { "answer" } else { "answers" }
        ),
        moved,
        graded: None,
        more: asked,
    }
}

/// The outcomes.
pub(super) fn outcomes(
    pid: &str,
    f: &Filters,
    b: &Board,
    revenue: Option<&openlens_engine::Revenue>,
) -> Markup {
    // The window and the one before, when the board compares them and
    // the earlier one had sessions.
    let compared = b.window.as_ref().and_then(|w| {
        let before = w.previous.as_ref().filter(|p| p.sessions.count > 0)?;
        Some((w, before))
    });
    let against = compared.map(|(w, _)| format!("vs the {} before", super::days_before(w)));
    let now = &b.sessions;
    let period = |fixed: &str| super::period(b, fixed);
    let moved = |now: f64, then: f64| Some((delta(now, then)?, against.clone()?));
    // Reach: the window's users (#613), else the last 30 days' (MAU).
    let reach = match &b.window {
        Some(w) => Kpi {
            value: html! { (compact(w.current.users)) },
            sub: reach_sub(b, f, &period("")),
            // With anonymous users, the change is made before the averages
            // are rounded (D-322).
            moved: compared.and_then(|(w, before)| match w.users_change {
                Some(c) => Some((relative(c), against.clone()?)),
                None => moved(w.current.users as f64, before.users as f64),
            }),
            graded: None,
            more: None,
        },
        None => Kpi {
            value: html! { (compact(b.users.mau)) },
            sub: reach_sub(b, f, "last 30 days"),
            moved: None,
            graded: None,
            more: None,
        },
    };
    // Value (D-165): task completion, else the share of sessions with a
    // completed task, against the window before. A share moves in points.
    let v = now.value;
    let value = match v.rate {
        _ if now.count == 0 => Kpi {
            value: none_yet(),
            sub: format!("no session {}", period("in the last 7 days")),
            moved: None,
            graded: None,
            more: None,
        },
        None => Kpi {
            value: none_yet(),
            // A session still open is not counted yet (D-252).
            sub: if v.completion {
                format!("no task started {}", period("in the last 7 days"))
            } else {
                format!("no session over yet {}", period("in the last 7 days"))
            },
            moved: None,
            graded: None,
            more: None,
        },
        Some(rate) => {
            let vs = compared.and_then(|(_, before)| {
                let then = before.sessions.value;
                if then.completion != v.completion {
                    return None;
                }
                let d = share_delta(
                    (v.completed, v.started),
                    (then.completed, then.started),
                    true,
                )?;
                Some((d, against.clone()?))
            });
            let sub = if v.completion {
                format!(
                    "{} of {} started tasks completed, {}",
                    compact(v.completed),
                    compact(v.started),
                    period("last 7 days")
                )
            } else {
                format!(
                    "{} of {} sessions, {} (no success event in the map)",
                    compact(v.completed),
                    compact(v.started),
                    period("last 7 days")
                )
            };
            Kpi {
                value: ranged(rate, v.rate_range),
                sub,
                moved: vs,
                graded: None,
                more: None,
            }
        }
    };
    // Retention: the Churn page's rate and median lifetime; no comparison.
    let retention = match b.churn.as_ref().and_then(|c| Some((c, c.rate()?))) {
        Some((c, rate)) => {
            let mut sub = format!(
                "{} of {} users left in {} days",
                compact(c.churned_recent),
                compact(c.active_at_start),
                c.window
            );
            if let Some(d) = c.median_days {
                sub.push_str(&format!(" · half are gone by day {d}"));
            }
            Kpi {
                value: ranged(rate, c.churn_rate_range),
                sub,
                moved: None,
                graded: None,
                more: None,
            }
        }
        None if b.is_unread(BoardBlock::Churn) => unread_tile(),
        None => Kpi {
            value: none_yet(),
            sub: format!(
                "nobody was active {} days ago yet",
                b.churn.as_ref().map_or(14, |c| c.window)
            ),
            moved: None,
            graded: None,
            more: None,
        },
    };
    // Quality: sessions with errors against the window before.
    let quality = Kpi {
        value: if now.count == 0 {
            none_yet()
        } else {
            ranged(now.error_rate, now.error_rate_range)
        },
        sub: period("last 7 days"),
        moved: compared.and_then(|(_, before)| {
            let was = before.sessions.error_rate;
            Some((
                share_delta(failed(now), failed(&before.sessions), false)?,
                format!("was {}", pct(was)),
            ))
        }),
        graded: None,
        more: server_line(b),
    };
    // Speed: LCP at p75, graded against its public threshold.
    let lcp = b.vitals.iter().find(|v| v.name == "LCP" && v.samples > 0);
    let good = openlens_engine::vitals_guide("LCP").map_or(2500.0, |g| g.good);
    let speed = match lcp {
        Some(v) => Kpi {
            value: html! { (format!("{:.1}", v.p75 / 1000.0)) small { "s" } },
            sub: format!("{} measurements, last 7 days", compact(v.samples)),
            moved: None,
            graded: Some((v.rating.clone(), format!("good ≤ {} s", good / 1000.0))),
            more: None,
        },
        None if b.is_unread(BoardBlock::Vitals) => unread_tile(),
        None => Kpi {
            value: none_yet(),
            sub: "no measurement in the last 7 days: they arrive when visitors leave a page"
                .to_owned(),
            moved: None,
            graded: None,
            more: None,
        },
    };
    // Revenue: a sixth tile only when there is revenue, or when nobody can
    // say that there is none.
    let beside = super::unread_beside(b);
    let money_tile = revenue.and_then(|r| {
        let m = r.totals.first()?;
        let mut sub = format!(
            "{} payers · {} per active user, last 30 days",
            compact(m.payers),
            money(m.per_active_user, &m.currency)
        );
        if r.totals.len() > 1 {
            sub.push_str(&format!(" · {} more currencies", r.totals.len() - 1));
        }
        Some(Kpi {
            value: html! { (money(m.total, &m.currency)) },
            sub,
            moved: None,
            graded: None,
            more: None,
        })
    });
    // Plans (#712, D-113): a tile only when the feature map declares plans.
    let plans_tile = b.plans.as_ref().map(|p| {
        let mut sub = format!("{} downgrades, last 30 days", compact(p.downgrades));
        if !p.gaps.is_empty() {
            sub.push_str(&format!(
                " · {} plan values the map does not match",
                p.gaps.len()
            ));
        }
        Kpi {
            value: html! { (compact(p.upgrades)) },
            sub,
            moved: delta(p.upgrades as f64, p.prev_upgrades as f64).map(|d| {
                (
                    d,
                    format!("was {} the 30 days before", compact(p.prev_upgrades)),
                )
            }),
            graded: None,
            more: None,
        }
    });
    // How people feel (#1118): only when the mood check asked someone or
    // got an answer in the window or the one before.
    let mood = b
        .mood
        .as_ref()
        .map(|m| mood_tile(m, &period("last 7 days")));
    use super::charts::tile_curve;
    // The Accounts section of Audience.
    let accounts_href = format!("{}#acc-h", detail_url(pid, "/audience", f));
    html! {
        section.outcomes.stack aria-labelledby="out-h" {
            div.section-head {
                h2 id="out-h" { "Is the product getting better?" } // no_detail: each tile opens its page
                @if let Some(c) = &b.curves {
                    span.legend aria-hidden="true" {
                        "Curves: the last " (c.series.len()) " whole days"
                        svg width="14" height="12" { line.rel x1="7" x2="7" y1="0" y2="12" {} }
                        "releases"
                    }
                }
            }
            div.kpis {
                (kpi_to(&detail_url(pid, "/audience", f), "Active users", reach, tile_curve(b, |d| Some(d.users as f64))))
                (kpi_to(&detail_url(pid, "/features", f), if v.completion { "Task completion" } else { "Sessions with a completed task" }, value, tile_curve(b, |d| d.value.rate)))
                // Active accounts in the third place when the app sends
                // accounts (#1060, the v3 mockup), else the churn rate; both
                // when the accounts could not be read (D-281).
                @if let Some(a) = &b.accounts {
                    (kpi_to(&accounts_href, "Active accounts", accounts_tile(a), html! {}))
                } @else if !super::few_people(b) {
                    @if beside.accounts {
                        (kpi_to(&accounts_href, "Active accounts", unread_tile(), html! {}))
                    }
                    (kpi_to(&detail_url(pid, "/churn", f), "Churn rate", retention, html! {}))
                }
                (kpi_to(&detail_url(pid, "/errors", f), "Sessions with errors", quality, tile_curve(b, openlens_engine::CurveDay::error_rate)))
                (kpi_to(&detail_url(pid, "/pages", f), "Largest paint p75", speed, tile_curve(b, |d| d.lcp_p75)))
                @if let Some(k) = mood {
                    // no_detail: no page of the answers yet; the tile says it all.
                    (kpi_card(None, "How people feel", k, tile_curve(b, openlens_engine::CurveDay::mood_net)))
                }
                @if let Some(k) = money_tile.or_else(|| beside.revenue.then(unread_tile)) {
                    (kpi_to(&detail_url(pid, "/revenue", f), "Revenue", k, html! {}))
                }
                @if let Some(k) = plans_tile {
                    (kpi_to(&detail_url(pid, "/audience", f), "Upgrades", k, html! {}))
                }
            }
            (super::seen::seen(b))
        }
    }
}
