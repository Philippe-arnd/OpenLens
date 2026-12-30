//! Numbers of people over several days, for a project whose users may be
//! measured anonymously (#1234, D-322).
//!
//! Somebody signed in and anonymous has another id every UTC day, so nobody
//! can say how many people came in a week: only how many came each day. Once
//! a project received such an id, its numbers of people over several days are
//! the average of their days, for everybody: a person counts once a day
//! ([`ON_DAY`]), and the sum is divided by the days ([`PER_DAY`],
//! [`PER_DAY_BETWEEN`]). Visitors came before the first user did, so a number
//! of everybody is divided by more days ([`ALL_PER_DAY`],
//! [`ALL_PER_DAY_BETWEEN`]). For any other project these functions are taken out
//! of a query before it is planned ([`take_out`]): its queries and its
//! numbers stay what they were.

use std::ops::ControlFlow;
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, AsArray, Int64Array, StringArray};
use arrow::datatypes::{DataType, Date32Type, Int64Type};
use chrono::NaiveDate;
use datafusion::error::{DataFusionError, Result};
use datafusion::logical_expr::{
    ColumnarValue, ScalarFunctionArgs, ScalarUDF, ScalarUDFImpl, Signature, Volatility,
};
use datafusion::prelude::SessionContext;
use datafusion::sql::parser::Statement;
use datafusion::sql::sqlparser::ast::{
    Expr, FunctionArg, FunctionArgExpr, FunctionArguments, ObjectNamePart, Value,
    visit_expressions_mut,
};
use openlens_event::daily_id;

/// The SQL name of the key of one person on one day.
const ON_DAY: &str = "on_day";
/// The SQL name of the average of the days of a window.
const PER_DAY: &str = "per_day";
/// The SQL name of the average of the days from one time to another.
const PER_DAY_BETWEEN: &str = "per_day_between";
/// [`PER_DAY`] for everybody who came, users or not.
const ALL_PER_DAY: &str = "all_per_day";
/// [`PER_DAY_BETWEEN`] for everybody who came, users or not.
const ALL_PER_DAY_BETWEEN: &str = "all_per_day_between";
/// Seconds of a day.
const DAY: i64 = 86_400;
/// How long after its span was made a query may count the span's days, in
/// seconds. A span that ends this soon after midnight does not count that day.
const LATE: i64 = 300;

/// How a project's people are counted over several days.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Daily {
    /// The first UTC day somebody could be counted, in days since 1970; none
    /// when each person has one id for all days.
    first: Option<i64>,
    /// The same for anybody, a visitor too.
    first_of_all: Option<i64>,
}

impl Daily {
    /// From when the first anonymous user came, and the first identified
    /// person outside the team, both in seconds since 1970, and the first day
    /// the project has events of.
    pub(crate) fn new(
        anonymous: Option<i64>,
        identified: Option<i64>,
        began: Option<NaiveDate>,
    ) -> Self {
        let first = anonymous.map(|a| identified.map_or(a, |i| i.min(a)).div_euclid(DAY));
        let began = began.map(number);
        Self {
            first,
            first_of_all: first.map(|f| began.map_or(f, |b| b.min(f))),
        }
    }

    /// The same for a number of everybody who came, users or not: visitors
    /// came before the first user did, so its days start with them.
    #[must_use]
    pub fn of_all(self) -> Self {
        Self {
            first: self.first_of_all,
            ..self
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
        let day = |ago: i64| now.saturating_sub(ago).div_euclid(DAY);
        // The day that starts as the span ends is none of its days. The query
        // runs a little after its span was made.
        let last = if end > 0 {
            day(end.saturating_add(LATE))
        } else {
            day(end)
        };
        let whole = start
            .saturating_sub(end)
            .saturating_add(DAY - 1)
            .div_euclid(DAY);
        self.used(day(start), last).min(whole).max(1)
    }

    /// The whole UTC days from `from` to `to`, both included, that a period is
    /// an average of: all but those before the first user.
    #[must_use]
    pub fn days_between(self, from: NaiveDate, to: NaiveDate) -> i64 {
        self.used(number(from), number(to))
    }

    fn used(self, from: i64, to: i64) -> i64 {
        let Some(first) = self.first else { return 1 };
        to.saturating_sub(from.max(first)).saturating_add(1).max(1)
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

    /// [`Self::mean`] over every UTC day from the time `first` to the time
    /// `last`, both included and in seconds since 1970: what an error or a
    /// release was seen on, however late on the first day and early on the
    /// last.
    #[must_use]
    pub fn mean_between(self, n: i64, first: i64, last: i64) -> i64 {
        self.mean_of_days(n, first.div_euclid(DAY), last.div_euclid(DAY))
    }

    fn mean_of_days(self, n: i64, first: i64, last: i64) -> i64 {
        if self.on() {
            average(n, self.used(first, last))
        } else {
            n
        }
    }
}

/// The days from 1970 to `day`.
fn number(day: NaiveDate) -> i64 {
    (day - NaiveDate::default()).num_days()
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

/// The functions, for the queries of a project with anonymous users:
///
/// - `on_day(id, time)`: what to count people by over several days, the
///   person on that UTC day. A daily id is of one day already, and a visitor
///   who signed in on the day is one person, so both of their ids give the
///   same key. It is a key, not an id: never ask `is_user` about it.
/// - `per_day(n, start, end)`: `n` people counted once a day from `start` to
///   `end` seconds ago, as [`Daily::mean`] shows them.
/// - `per_day_between(n, first, last)`: the same from the time `first` to the
///   time `last`, as [`Daily::mean_between`] shows them.
/// - `all_per_day` and `all_per_day_between`: the same two for everybody who
///   came, users or not ([`Daily::of_all`]).
pub(crate) fn register(ctx: &SessionContext, daily: Daily) {
    let all = daily.of_all();
    for (name, args, returns, daily) in [
        (ON_DAY, 2, DataType::Utf8, daily),
        (PER_DAY, 3, DataType::Int64, daily),
        (PER_DAY_BETWEEN, 3, DataType::Int64, daily),
        (ALL_PER_DAY, 3, DataType::Int64, all),
        (ALL_PER_DAY_BETWEEN, 3, DataType::Int64, all),
    ] {
        ctx.register_udf(ScalarUDF::new_from_impl(OnlyDaily::new(
            name, args, returns, daily,
        )));
    }
}

/// Put the first argument of each of the functions in its place: the
/// query of a project where each person has one id for all days. Before it
/// is planned, so that the planner sees the query as it was without them: a
/// function that it replaces itself leaves another plan, which holds every
/// person of a count in memory.
pub(crate) fn take_out(statement: &mut Statement) {
    match statement {
        Statement::Statement(s) => {
            let _ = visit_expressions_mut(s.as_mut(), |e| {
                first_argument(e);
                ControlFlow::<()>::Continue(())
            });
        }
        Statement::Explain(e) => take_out(&mut e.statement),
        _ => {}
    }
}

fn first_argument(e: &mut Expr) {
    let Expr::Function(f) = e else { return };
    let [ObjectNamePart::Identifier(name)] = f.name.0.as_slice() else {
        return;
    };
    if ![
        ON_DAY,
        PER_DAY,
        PER_DAY_BETWEEN,
        ALL_PER_DAY,
        ALL_PER_DAY_BETWEEN,
    ]
    .iter()
    .any(|ours| name.value.eq_ignore_ascii_case(ours))
    {
        return;
    }
    let FunctionArguments::List(list) = &mut f.args else {
        return;
    };
    let Some(FunctionArg::Unnamed(FunctionArgExpr::Expr(first))) = list.args.first_mut() else {
        return;
    };
    let first = std::mem::replace(first, Expr::value(Value::Null));
    *e = first;
}

/// One of the functions.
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

    fn return_type(&self, _: &[DataType]) -> Result<DataType> {
        Ok(self.returns.clone())
    }

    fn invoke_with_args(&self, args: ScalarFunctionArgs) -> Result<ColumnarValue> {
        let rows = args.number_rows;
        let mut arrays = Vec::with_capacity(args.args.len());
        for a in args.args {
            arrays.push(a.into_array(rows)?);
        }
        let out: ArrayRef = match self.name {
            ON_DAY => Arc::new(keys(&arrays)?),
            PER_DAY_BETWEEN | ALL_PER_DAY_BETWEEN => Arc::new(means_between(&arrays, self.daily)?),
            _ => Arc::new(means(&arrays, self.daily)?),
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

fn means_between(args: &[ArrayRef], daily: Daily) -> Result<Int64Array> {
    let (n, first, last) = (
        arg(args, 0, &DataType::Int64)?,
        arg(args, 1, &DataType::Date32)?,
        arg(args, 2, &DataType::Date32)?,
    );
    let (n, first, last) = (
        n.as_primitive::<Int64Type>(),
        first.as_primitive::<Date32Type>(),
        last.as_primitive::<Date32Type>(),
    );
    let mean = |i: usize| {
        (n.is_valid(i) && first.is_valid(i) && last.is_valid(i)).then(|| {
            let (first, last) = (i64::from(first.value(i)), i64::from(last.value(i)));
            daily.mean_of_days(n.value(i), first, last)
        })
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
        let from = |day: i64| Daily::new(Some(day * DAY + 5), None, None);
        assert_eq!(from(10).days_at(now, 7 * DAY, 0), 7);
        assert_eq!(from(10).days_at(now, 14 * DAY, 7 * DAY), 7);
        assert_eq!(from(10).days_at(now, DAY / 24, 0), 1, "never none");
        // Whole days, the last one yesterday, a few seconds later.
        let midnight = 100 * DAY;
        let ago = now - midnight;
        assert_eq!(from(98).days_at(now + 5, 7 * DAY + ago, ago), 2);
        assert_eq!(from(10).days_at(now + 5, 7 * DAY + ago, ago), 7);
        // The first anonymous user came the day before yesterday.
        assert_eq!(from(98).days_at(now, 7 * DAY, 0), 3);
        assert_eq!(from(98).days_at(now, 14 * DAY, 7 * DAY), 1);
        // People were identified before that.
        let both = Daily::new(Some(98 * DAY), Some(96 * DAY), None);
        assert_eq!(both.days_at(now, 7 * DAY, 0), 5);
        // A project without anonymous users counts each person once.
        let each = Daily::new(None, Some(0), Some(NaiveDate::default()));
        assert!(!each.on());
        assert_eq!(each.mean(42, 7 * DAY, 0), 42);
        assert_eq!(each.of_all().mean(42, 7 * DAY, 0), 42);
    }

    /// The day after a period is none of its days.
    #[test]
    fn a_period_of_whole_days_ends_with_its_last_day() {
        let day = |n: i64| NaiveDate::default() + chrono::Duration::days(n);
        let from = |n: i64| Daily::new(Some(n * DAY), None, None);
        assert_eq!(from(10).days_between(day(93), day(99)), 7);
        assert_eq!(from(95).days_between(day(93), day(99)), 5);
        assert_eq!(from(99).days_between(day(93), day(99)), 1);
        assert_eq!(from(100).days_between(day(93), day(99)), 1, "never none");
        assert_eq!(Daily::default().days_between(day(93), day(99)), 1);
    }

    /// Visitors came for 20 days before the first user did: they are divided
    /// by the days they came, not by the days since that user.
    #[test]
    fn everybody_is_counted_since_the_first_events() {
        let now = 100 * DAY + DAY / 2;
        let began = NaiveDate::default() + chrono::Duration::days(80);
        let users = Daily::new(Some(100 * DAY), None, Some(began));
        assert_eq!(users.days_at(now, 7 * DAY, 0), 1);
        assert_eq!(users.of_all().days_at(now, 7 * DAY, 0), 7);
        assert_eq!(users.of_all().days_at(now, 14 * DAY, 7 * DAY), 7);
        assert_eq!(users.of_all().days_at(now, 30 * DAY, 0), 21);
        let (first, last) = (91 * DAY, 100 * DAY);
        assert_eq!(users.mean_between(30, first, last), 30);
        assert_eq!(users.of_all().mean_between(30, first, last), 3);
        // The first day is not known: as for the users.
        let unknown = Daily::new(Some(100 * DAY), None, None);
        assert_eq!(unknown.of_all().days_at(now, 7 * DAY, 0), 1);
    }

    #[test]
    fn every_day_between_two_times_counts_whole() {
        let from = |day: i64| Daily::new(Some(day * DAY), None, None);
        // Late on day 10 to early on day 12: 10 people on each of 3 days.
        let (first, last) = (10 * DAY + DAY - 60, 12 * DAY + 60);
        assert_eq!(from(5).mean_between(30, first, last), 10);
        assert_eq!(from(5).mean_between(30, first, first + 30), 30, "one day");
        // The first anonymous user came on day 11.
        assert_eq!(from(11).mean_between(30, first, last), 15);
        assert_eq!(Daily::default().mean_between(30, first, last), 30);
    }
}
