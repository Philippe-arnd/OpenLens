//! What a part of Home says when it has no number (#1316): it is being
//! counted, it is too early, it could not be read, or nobody was there. It
//! says so in its own place; the other parts stay.

use crate::*;
use openlens_engine::BoardBlock;
use openlens_engine::churn::State as ChurnState;

/// What a tile has to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum State {
    /// A number, and the one before when the data go back that far.
    Value {
        /// As written.
        now: String,
        /// As written.
        before: Option<String>,
    },
    /// The server counts it in the background.
    BeingCounted,
    /// It needs more days than there are: known from `from`
    /// (`YYYY-MM-DD`), `after` days after the first ones.
    TooEarly {
        /// The first day that can have a number.
        from: String,
        /// How many days it needs.
        after: i64,
    },
    /// It could not be read, and why; no reason behind a share link.
    Unread(Option<&'static str>),
    /// There is nothing to count, in a few words.
    Nobody(&'static str),
}

impl State {
    /// The words a tile has in the place of its number; none when it has one.
    pub(super) fn says(&self) -> Option<String> {
        Some(match self {
            Self::Value { .. } => return None,
            Self::BeingCounted => "Being counted".to_owned(),
            Self::TooEarly { from, .. } => format!("From {}", day(from)),
            Self::Unread(_) => "Could not be read".to_owned(),
            Self::Nobody(words) => (*words).to_owned(),
        })
    }

    /// The same as a sentence, in the panel of the measure; none when there
    /// is a number or nothing more to say.
    pub(super) fn line(&self) -> Option<String> {
        match self {
            Self::Value { .. } | Self::Nobody(_) => None,
            Self::BeingCounted => Some(
                "The server counts it in the background. It shows here once it is done.".to_owned(),
            ),
            Self::TooEarly { from, after } => Some(format!(
                "Known from {}: it needs {after} days after the first visits.",
                day(from)
            )),
            Self::Unread(why) => Some(unread_line(*why)),
        }
    }
}

/// A day (`YYYY-MM-DD`) as people say it: "7 January".
pub(super) fn day(d: &str) -> String {
    crate::page_head::days_read(d, d)
}

/// "Could not be read: it took too long."
fn unread_line(why: Option<&'static str>) -> String {
    why.map_or_else(
        || "Could not be read now.".to_owned(),
        |w| format!("Could not be read now: {w}."),
    )
}

/// Why `block` could not be read; the reason is for the project's people.
/// None when it was read.
fn why_unread(b: &Board, block: BoardBlock) -> Option<Option<&'static str>> {
    let u = b.unread.iter().find(|u| u.block == block)?;
    Some((!shared()).then(|| u.reason.words()))
}

/// The note in the place of a part of `block` that could not be read;
/// nothing when it was read.
pub(super) fn unread(b: &Board, block: BoardBlock) -> Markup {
    html! {
        @if let Some(why) = why_unread(b, block) {
            p.muted role="status" { (icon("alert")) " " (unread_line(why)) }
        }
    }
}

/// `value`, else why `block` has none: not read, or `nobody` there.
pub(super) fn of(
    b: &Board,
    block: BoardBlock,
    value: Option<(String, Option<String>)>,
    nobody: &'static str,
) -> State {
    match (value, why_unread(b, block)) {
        (Some((now, before)), _) => State::Value { now, before },
        (None, Some(why)) => State::Unread(why),
        (None, None) => State::Nobody(nobody),
    }
}

/// The churn: the rate of the last day that is over, and the one 28 days
/// before.
pub(super) fn churn(b: &Board) -> State {
    let nobody = "Nobody to count yet";
    let Some(c) = &b.churn else {
        return of(b, BoardBlock::Churn, None, nobody);
    };
    // Without the numbers of each day, the rate as of now.
    let now = || c.rate().map(|r| (pct(r), None));
    let Some(d) = &c.daily else {
        return of(b, BoardBlock::Churn, now(), nobody);
    };
    let last =
        |days: &[openlens_engine::churn::ChurnDay]| days.last().and_then(|d| d.churn_rate).map(pct);
    match d.state {
        ChurnState::Counted => of(
            b,
            BoardBlock::Churn,
            last(&d.days).map(|r| (r, last(&d.before))),
            nobody,
        ),
        ChurnState::BeingCounted => State::BeingCounted,
        // Without a first visit, no day is known yet either.
        ChurnState::TooYoung => match &d.first_day {
            Some(from) => State::TooEarly {
                from: from.clone(),
                after: 2 * c.window,
            },
            None => State::Nobody(nobody),
        },
        ChurnState::WindowTooLong => of(b, BoardBlock::Churn, now(), nobody),
    }
}
