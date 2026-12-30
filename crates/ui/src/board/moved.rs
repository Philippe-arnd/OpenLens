//! The blocks that left Home for the page that owns them (#1317). They read
//! the board of Home, kept in the cache of the server, and what is read
//! aside from it (#1318). A page asks for them and does not wait: until they
//! are there, the block says that it is being counted, and the rest of the
//! page shows.

use openlens_engine::goals::Standing;
use openlens_engine::mood_score::{MoodScore, show};
use openlens_engine::{BoardBlock, UnreadReason, WithAside};

use super::tiles::{Delta, delta, signed};
use super::{Kpi, agent_visitors, kpi_tile, lifecycle, period, seen, states, tasks, visitors};
use crate::measure::{Chart, Day, big_chart};
use crate::*;

/// The board of Home as another page got it: a [`Board`], or [`WithAside`]
/// for a page that shows a block of it that Home does not read.
#[derive(Debug, Clone)]
pub enum FromHome<T> {
    /// Read. A block may still be missing, and says so.
    Read(Box<T>),
    /// The server counts it in the background.
    BeingCounted,
    /// It could not be read, and why.
    Unread(UnreadReason),
}

impl<T> FromHome<T> {
    /// `what` ("Visitors") drawn from the board, or a line that says why it
    /// is not there. `unread` is why the board lacks it, if it does.
    pub(crate) fn show(
        &self,
        what: &str,
        unread: impl FnOnce(&T) -> Option<UnreadReason>,
        draw: impl FnOnce(&T) -> Markup,
    ) -> Markup {
        let why = match self {
            Self::BeingCounted => {
                return html! {
                    p.muted.small role="status" { (what) ": being counted. Reload the page in a moment." }
                };
            }
            Self::Unread(why) => Some(*why),
            Self::Read(b) => unread(b),
        };
        match (self, why) {
            (Self::Read(b), None) => draw(b),
            (_, why) => html! {
                p.muted.small role="status" {
                    (icon("alert")) " " (what) ": could not be read now"
                    @if let Some(w) = why { ", " (w.words()) }
                    "."
                }
            },
        }
    }
}

/// Why a board could not read `block`; none when it did.
fn lacks(block: BoardBlock) -> impl Fn(&WithAside) -> Option<UnreadReason> {
    move |w| {
        let unread = w.home.unread.iter().find(|u| u.block == block);
        unread.map(|u| u.reason)
    }
}

/// On Acquisition: who came, signed up, paid and stayed, then where the
/// visitors who have no account came from.
pub(crate) fn acquisition(home: &FromHome<WithAside>) -> Markup {
    html! {
        (home.show("Lifecycle", lacks(BoardBlock::Lifecycle), lifecycle::lifecycle))
        (home.show("Visitors", lacks(BoardBlock::Visitors), visitors::visitors))
    }
}

/// On Audience: the sessions of each day, and those that agents made.
pub(crate) fn audience(home: &FromHome<WithAside>) -> Markup {
    html! {
        (home.show("Sessions per day", lacks(BoardBlock::Curves), |w| sessions(&w.home)))
        (home.show("Sessions by agents", lacks(BoardBlock::AgentVisitors), agent_visitors::agent_visitors))
    }
}

/// The sessions of each day, beside the period before.
fn sessions(b: &Board) -> Markup {
    let Some(c) = &b.curves else {
        return html! {};
    };
    let (now, before) = (c.current(), c.previous());
    let same_length = before.len() == now.len();
    let days: Vec<Day<'_>> = now
        .iter()
        .enumerate()
        .map(|(i, d)| Day {
            day: &d.day,
            value: Some(d.sessions as f64),
            before: before
                .get(i)
                .filter(|_| same_length)
                .map(|d| d.sessions as f64),
        })
        .collect();
    let earlier = format!("{} days before", days.len());
    html! {
        @if !days.is_empty() {
            section.card.pad.stack aria-labelledby="sess-h" {
                div.section-head {
                    h2 id="sess-h" { "Sessions per day" }
                    span.small.muted { (compact(b.sessions.count)) " " (period(b, "in the last 7 days")) }
                }
                (big_chart(&Chart {
                    name: "Sessions",
                    days: &days,
                    before: &earlier,
                    show: &|v| compact(v.round() as i64),
                    whole: true,
                    goal: None,
                    standing: Standing::None,
                    releases: &[],
                }))
            }
        }
    }
}

/// On Features: the declared features that nobody used, and the most done
/// tasks.
pub(crate) fn features(pid: &str, f: &Filters, home: &FromHome<Board>) -> Markup {
    home.show(
        "The most done tasks",
        |_| None,
        |b| {
            html! { (tasks::unused(pid, f, b)) (tasks::tasks(pid, f, b)) }
        },
    )
}

/// On Feedback: how people answer when the app asks how they feel. Nothing
/// for an app that never asked.
pub(crate) fn feedback(home: &FromHome<WithAside>) -> Markup {
    home.show("How people feel", lacks(BoardBlock::Mood), |w| {
        let period = period(&w.home, "last 7 days");
        html! {
            @if let Some(m) = &w.aside.mood {
                div.kpis { (kpi_tile(None, "How people feel", mood(m, &period))) }
            }
        }
    })
}

/// The net score of the mood check and its range (#1118, D-178, D-215), and
/// the difference with the period before, in points with its own range.
/// Neither is called good or bad.
fn mood(m: &MoodScore, period: &str) -> Kpi {
    let asked = m
        .answer_rate
        .map(|r| format!("{} of those asked answered", pct(r)));
    let Some(n) = m.net else {
        return Kpi {
            value: html! { "—" },
            sub: format!("No answer, {period}"),
            moved: None,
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
        let change = Delta {
            glyph,
            text: format!("{} pts", signed(d.score, 0)),
        };
        let was = format!(
            "was {}; the difference is {} to {}",
            show(before.score),
            show(d.low),
            show(d.high)
        );
        (change, was)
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
        more: asked,
    }
}

/// On Revenue: the moves between plans. Nothing when the feature map
/// declares none.
pub(crate) fn plans(w: &WithAside) -> Markup {
    let tile = |name: &str, now: i64, before: i64| {
        let moved = delta(now as f64, before as f64).map(|d| (d, "vs the 30 days before".into()));
        let k = Kpi {
            value: html! { (compact(now)) },
            sub: "last 30 days".to_owned(),
            moved,
            more: None,
        };
        kpi_tile(None, name, k)
    };
    html! {
        (states::unread(&w.home, BoardBlock::Plans))
        @if let Some(p) = &w.aside.plans {
            div.kpis {
                (tile("Upgrades", p.upgrades, p.prev_upgrades))
                (tile("Downgrades", p.downgrades, p.prev_downgrades))
            }
        }
    }
}

/// On the *Install* tab: how much of the app OpenLens sees, page by page.
/// `b` is the board that Home counted last: nothing is counted for this tab.
pub(crate) fn install(pid: &str, b: Option<&Board>) -> Markup {
    html! {
        section.card.wide aria-labelledby="seen-h" {
            h2 id="seen-h" { "What OpenLens sees" }
            @match b.filter(|b| b.capture_coverage.is_some()) {
                Some(b) => (seen::seen(b)),
                None => p.muted.small {
                    "Not counted yet. " a href={ "/p/" (url_enc(pid)) } { "Home" } " counts it when it opens."
                },
            }
        }
    }
}
