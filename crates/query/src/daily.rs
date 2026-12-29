//! Numbers of people over several days, for a project whose users may be
//! measured anonymously (#1234, D-322).
//!
//! Somebody signed in and anonymous has another id every UTC day, so nobody
//! can say how many people came in a week: only how many came each day. Once
//! a project received such an id, its numbers of people over several days are
//! the average of their days, for everybody: a person counts once a day
//! ([`ON_DAY`]), and the sum is divided by the days ([`PER_DAY`]). For any
//! other project both functions are replaced by their first argument when the
//! query is planned: its queries and its numbers stay what they were.

use std::sync::Arc;

use arrow::array::{Array, ArrayRef, AsArray, Int64Array, StringArray};
use arrow::datatypes::{DataType, Date32Type, Field, FieldRef, Int64Type};
use datafusion::error::{DataFusionError, Result};
use datafusion::logical_expr::simplify::{ExprSimplifyResult, SimplifyContext};
use datafusion::logical_expr::{
    ColumnarValue, Expr, ReturnFieldArgs, ScalarFunctionArgs, ScalarUDF, ScalarUDFImpl, Signature,
    Volatility,
};
use openlens_event::daily_id;

/// The SQL name of the key of one person on one day.
const ON_DAY: &str = "on_day";
/// The SQL name of the average of the days.
const PER_DAY: &str = "per_day";
/// Seconds of a day.
const DAY: i64 = 86_400;

/// How a project's people are counted over several days.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Daily {
    /// The first UTC day somebody could be counted, in days since 1970; none
    /// when each person has one id for all days.
    first: Option<i64>,
}

impl Daily {
    /// From when the first anonymous user came, and the first identified
    /// person outside the team, both in seconds since 1970.
    pub(crate) fn new(anonymous: Option<i64>, identified: Option<i64>) -> Self {
        let first = anonymous.map(|a| identified.map_or(a, |i| i.min(a)));
        Self {
            first: first.map(|t| t.div_euclid(DAY)),
        }
    }

    /// Are numbers of people over several days the average of their days?
    #[must_use]
    pub fn on(self) -> bool {
        self.first.is_some()
    }

    /// The days that a span from `start` to `end` seconds ago is an average
    /// of: its length in days, less those before the first user.
    #[must_use]
    pub fn days(self, start: i64, end: i64) -> i64 {
        self.days_at(chrono::Utc::now().timestamp(), start, end)
    }

    fn days_at(self, now: i64, start: i64, end: i64) -> i64 {
        let Some(first) = self.first else { return 1 };
        let day = |ago: i64| now.saturating_sub(ago).div_euclid(DAY);
        let whole = start
            .saturating_sub(end)
            .saturating_add(DAY - 1)
            .div_euclid(DAY);
        let used = day(end)
            .saturating_sub(day(start).max(first))
            .saturating_add(1);
        whole.min(used).max(1)
    }

    /// The number of people to show for `n`, counted once a day over the
    /// span: the average, to the nearest whole person, and at least 1 when
    /// somebody came. `n` itself when it already counts people once.
    #[must_use]
    pub fn mean(self, n: i64, start: i64, end: i64) -> i64 {
        if self.on() {
            average(n, self.days(start, end))
        } else {
            n
        }
    }
}

/// `n` over `days`, to the nearest, and at least 1 when `n` is.
fn average(n: i64, days: i64) -> i64 {
    if n <= 0 {
        return 0;
    }
    let days = days.max(1);
    n.saturating_mul(2)
        .saturating_add(days)
        .div_euclid(days.saturating_mul(2))
        .max(1)
}

/// `on_day(id, time)`: what to count people by over several days. `id`
/// itself in a project without anonymous users. Else the person on that UTC
/// day: a daily id is of one day already, and a visitor who signed in on
/// the day is one person, so both of their ids give the same key. It is a
/// key, not an id: never ask `is_user` about it.
pub(crate) fn on_day_udf(daily: Daily) -> ScalarUDF {
    ScalarUDF::new_from_impl(OnlyDaily::new(ON_DAY, 2, DataType::Utf8, daily))
}

/// `per_day(n, start, end)`: `n` people counted once a day from `start` to
/// `end` seconds ago, as [`Daily::mean`] shows them.
pub(crate) fn per_day_udf(daily: Daily) -> ScalarUDF {
    ScalarUDF::new_from_impl(OnlyDaily::new(PER_DAY, 3, DataType::Int64, daily))
}

/// A function that is its first argument, unless the project has anonymous
/// users.
#[derive(Debug, PartialEq, Eq, Hash)]
struct OnlyDaily {
    name: &'static str,
    signature: Signature,
    returns: DataType,
    daily: Daily,
}

impl OnlyDaily {
    fn new(name: &'static str, args: usize, returns: DataType, daily: Daily) -> Self {
        Self {
            name,
            signature: Signature::any(args, Volatility::Immutable),
            returns,
            daily,
        }
    }
}

impl ScalarUDFImpl for OnlyDaily {
    fn name(&self) -> &str {
        self.name
    }

    fn signature(&self) -> &Signature {
        &self.signature
    }

    fn return_type(&self, args: &[DataType]) -> Result<DataType> {
        if self.daily.on() {
            return Ok(self.returns.clone());
        }
        args.first().cloned().ok_or_else(|| missing(self.name))
    }

    /// The first argument's own field when the function is replaced by it:
    /// the plan keeps its types.
    fn return_field_from_args(&self, args: ReturnFieldArgs<'_>) -> Result<FieldRef> {
        let first = args.arg_fields.first().ok_or_else(|| missing(self.name))?;
        let returns = self.return_type(&[first.data_type().clone()])?;
        let nullable = self.daily.on() || first.is_nullable();
        Ok(Arc::new(Field::new(self.name, returns, nullable)))
    }

    fn simplify(&self, mut args: Vec<Expr>, _: &SimplifyContext) -> Result<ExprSimplifyResult> {
        if self.daily.on() || args.is_empty() {
            return Ok(ExprSimplifyResult::Original(args));
        }
        Ok(ExprSimplifyResult::Simplified(args.swap_remove(0)))
    }

    fn invoke_with_args(&self, args: ScalarFunctionArgs) -> Result<ColumnarValue> {
        let rows = args.number_rows;
        let mut arrays = Vec::with_capacity(args.args.len());
        for a in args.args {
            arrays.push(a.into_array(rows)?);
        }
        let out: ArrayRef = if !self.daily.on() {
            arrays.swap_remove(0)
        } else if self.name == ON_DAY {
            Arc::new(keys(&arrays)?)
        } else {
            Arc::new(means(&arrays, self.daily)?)
        };
        Ok(out.into())
    }
}

fn missing(name: &str) -> DataFusionError {
    DataFusionError::Plan(format!("{name}: arguments missing"))
}

/// Argument `i` as `to`.
fn arg(args: &[ArrayRef], i: usize, to: &DataType) -> Result<ArrayRef> {
    let a = args.get(i).ok_or_else(|| missing("function"))?;
    Ok(arrow::compute::cast(a, to)?)
}

fn keys(args: &[ArrayRef]) -> Result<StringArray> {
    let ids = arg(args, 0, &DataType::Utf8)?;
    let days = arg(args, 1, &DataType::Date32)?;
    let (ids, days) = (ids.as_string::<i32>(), days.as_primitive::<Date32Type>());
    let key = |(id, day): (Option<&str>, Option<i32>)| {
        let id = id?;
        let hash = daily_id::hash(id, daily_id::USER).or(daily_id::hash(id, daily_id::VISITOR));
        Some(match hash {
            Some(h) => h.to_owned(),
            None => format!("{id}\u{1f}{}", day.unwrap_or_default()),
        })
    };
    Ok(ids.iter().zip(days.iter()).map(key).collect())
}

fn means(args: &[ArrayRef], daily: Daily) -> Result<Int64Array> {
    let (n, start, end) = (
        arg(args, 0, &DataType::Int64)?,
        arg(args, 1, &DataType::Int64)?,
        arg(args, 2, &DataType::Int64)?,
    );
    let (n, start, end) = (
        n.as_primitive::<Int64Type>(),
        start.as_primitive::<Int64Type>(),
        end.as_primitive::<Int64Type>(),
    );
    let mean = |i: usize| {
        (n.is_valid(i) && start.is_valid(i) && end.is_valid(i))
            .then(|| daily.mean(n.value(i), start.value(i), end.value(i)))
    };
    Ok((0..n.len()).map(mean).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_average_is_a_whole_person_and_never_nobody_when_somebody_came() {
        for (n, days, mean) in [
            (0, 7, 0),
            (1, 30, 1),
            (70, 7, 10),
            (73, 7, 10),
            (74, 7, 11),
            (5, 0, 5),
        ] {
            assert_eq!(average(n, days), mean, "{n} over {days}");
        }
    }

    #[test]
    fn a_span_is_divided_by_its_days_since_the_first_user() {
        // 100 days after 1970, at noon.
        let now = 100 * DAY + DAY / 2;
        let from = |day: i64| Daily::new(Some(day * DAY + 5), None);
        assert_eq!(from(10).days_at(now, 7 * DAY, 0), 7);
        assert_eq!(from(10).days_at(now, 14 * DAY, 7 * DAY), 7);
        assert_eq!(from(10).days_at(now, DAY / 24, 0), 1, "never none");
        // The first anonymous user came the day before yesterday.
        assert_eq!(from(98).days_at(now, 7 * DAY, 0), 3);
        assert_eq!(from(98).days_at(now, 14 * DAY, 7 * DAY), 1);
        // People were identified before that.
        let both = Daily::new(Some(98 * DAY), Some(96 * DAY));
        assert_eq!(both.days_at(now, 7 * DAY, 0), 5);
        // A project without anonymous users counts each person once.
        let each = Daily::new(None, Some(0));
        assert!(!each.on());
        assert_eq!(each.mean(42, 7 * DAY, 0), 42);
    }
}
