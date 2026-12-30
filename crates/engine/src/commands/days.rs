//! The period of a list read with a number of days (#1391): one reading for
//! every command that takes one.

use super::{Error, Host};
use crate::{EngineError, Filters, PagePeriod, Window};

/// Days read when nothing else is asked.
pub(super) const DEFAULT_DAYS: i64 = 30;
/// The longest period asked in days: these lists read events, not only daily
/// tables.
pub(super) const MAX_DAYS: i64 = 90;

/// `f` and the period it reads: the last `days` × 24 hours when they are
/// given, else the period of `f`, else [`DEFAULT_DAYS`].
pub(super) async fn period<H: Host>(
    host: &H,
    project: &str,
    f: Filters,
    days: Option<i64>,
) -> Result<(Filters, PagePeriod), Error> {
    let fixed = days.unwrap_or(DEFAULT_DAYS);
    if !(1..=MAX_DAYS).contains(&fixed) {
        return Err(Error::Invalid(format!(
            "days must be between 1 and {MAX_DAYS}"
        )));
    }
    let f = match days {
        Some(_) => Filters {
            window: Window::Fixed,
            ..f
        },
        None => f,
    };
    let period = f
        .period(host.query(), project, fixed)
        .await
        .map_err(|e| match e {
            EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
            _ => Error::Unavailable(e.to_string()),
        })?;
    Ok((f, period))
}
