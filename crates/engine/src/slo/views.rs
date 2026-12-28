//! The uptime views of the status pages and the Uptime page (D-199),
//! computed once here, with the definitions of D-145: a check stands for
//! [`PROBE_SECS`], down time is the measured part of a *down* incident,
//! and planned maintenance is neither up nor down.

use chrono::{DateTime, Utc};
use openlens_meta::Meta;
use openlens_meta::uptime_history::PROBE_SECS;
use serde::Serialize;

use super::{DAY, Data, Span, clip, total};
use crate::commands::Error;

/// Slots of [`last_day`].
pub const SLOTS: i64 = 96;
/// Length of a slot, in seconds (15 minutes).
pub const SLOT_SECS: i64 = DAY / SLOTS;
/// Time without a check that is only a late or missed probe. Beyond it
/// the time counts as not measured, and nothing is drawn over it.
const LATE_SECS: i64 = 2 * PROBE_SECS;

/// One slot of the last 24 hours.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Slot {
    /// Start (Unix seconds); it lasts [`SLOT_SECS`].
    pub at: i64,
    /// `down` (any down time), else `maintenance` (any planned
    /// maintenance), else `up`, or `none` (not measured).
    pub state: &'static str,
    /// Seconds down.
    pub down_seconds: i64,
    /// Seconds with no check, planned maintenance left out.
    pub unmeasured_seconds: i64,
}

/// The last 24 hours of `env` in [`SLOTS`] slots, oldest first. They cover
/// the window of the 24-hour availability to the second: the down time of
/// the slots adds up to its down time.
///
/// # Errors
/// An odd environment name, or the store.
pub fn last_day(
    meta: &Meta,
    project: &str,
    env: &str,
    now: DateTime<Utc>,
) -> Result<Vec<Slot>, Error> {
    crate::commands::uptime::valid_env(env)?;
    let to = now.timestamp();
    let from = to - DAY;
    let (measured, down, maintenance) =
        Data::load(meta, project, env, from, to)?.raw_spans(from, to);
    Ok((0..SLOTS)
        .map(|k| {
            let at = from + k * SLOT_SECS;
            let part = |v: &[Span]| total(&clip(v, at, at + SLOT_SECS));
            let (down_seconds, planned) = (part(&down), part(&maintenance));
            let unmeasured_seconds = SLOT_SECS - planned - part(&measured);
            Slot {
                at,
                state: if down_seconds > 0 {
                    "down"
                } else if planned > 0 {
                    "maintenance"
                } else if unmeasured_seconds <= LATE_SECS {
                    "up"
                } else {
                    "none"
                },
                down_seconds,
                unmeasured_seconds,
            }
        })
        .collect())
}
