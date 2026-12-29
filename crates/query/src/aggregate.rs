//! Aggregate-only SQL, for callers that must not see people (Ask without
//! person-level detail, D-021).
//!
//! The query runs in its own context, where `events` is a view with no
//! person-level column: no ids, URLs, properties or account, and no
//! `persons` or `person_aliases` table. People are counted through
//! `user_key` (and sessions through `session_key`), a keyed hash that only
//! lives for this project. The plan must end in an aggregate and has no
//! window function and no subquery. Its aggregates are numbers or times,
//! the keys are only counted, and a row is dropped when its group, or what
//! one of its `FILTER`s keeps, is fewer than [`MIN_USERS`] people (D-292),
//! somebody with a daily id being one person over several days (D-369).
//! A condition inside a function is not held to that number.

use std::sync::Arc;

use arrow::array::{Array, ArrayRef, StringArray, StringBuilder};
use arrow::datatypes::DataType;
use datafusion::common::tree_node::{Transformed, TreeNode, TreeNodeRecursion};
use datafusion::error::DataFusionError;
use datafusion::functions_aggregate::count::count_udaf;
use datafusion::logical_expr::expr::AggregateFunction;
use datafusion::logical_expr::expr_rewriter::normalize_col;
use datafusion::logical_expr::{
    Aggregate, ColumnarValue, Expr, Filter, LogicalPlan, Projection, ScalarUDF, Volatility, col,
    create_udf, lit,
};
use hmac::{Hmac, Mac};
use openlens_event::daily_id;
use sha2::Sha256;

use crate::QueryError;

/// Groups with fewer distinct people than this are left out of the result.
pub const MIN_USERS: i64 = 5;

/// What a query that uses a key for anything else is told.
const KEYS_ARE_COUNTED: &str = "`user_key` and `session_key` can only be counted: \
     count(DISTINCT user_key), with conditions on the other columns in WHERE or FILTER";

/// What a query with a subquery is told.
const NO_SUBQUERY: &str = "subqueries are not allowed: aggregate directly over `events`";

/// What a query that failed on a row is told.
const FAILED_ON_A_ROW: &str = "the query failed on some of the rows: a conversion or a \
     calculation does not work for every value (use TRY_CAST, or leave those rows out in WHERE)";

/// The error of a query that was running, without the value of the row it
/// stopped at. What is about the plan, the memory or a file names no value,
/// and says whether a second attempt can work ([`crate::retry`]).
pub(crate) fn without_values(e: QueryError) -> QueryError {
    const NAMES_NO_VALUE: [&str; 4] = [
        "Error during planning: ",
        "This feature is not implemented: ",
        "Parquet error: ",
        "Object Store error: ",
    ];
    match e {
        QueryError::Rejected(m)
            if !m.contains("Resources exhausted")
                && !NAMES_NO_VALUE.iter().any(|a| m.starts_with(a)) =>
        {
            QueryError::Rejected(FAILED_ON_A_ROW.into())
        }
        e => e,
    }
}

/// Name of the hashing function, only registered where the view is built.
pub(crate) const PSEUDONYM_FN: &str = "openlens_pseudonym";

const USERS_COL: &str = "__openlens_users";

/// What the key of a daily id starts with. No other key does: they are hex.
const DAILY_KEY: &str = "~";

/// Columns of the aggregate view, besides `user_key` and `session_key`.
const VIEW_COLUMNS: &str =
    "event, timestamp, path, feature, role, plan, release, environment, flags, date";

/// `SELECT` that builds the aggregate view over `source` (`events`, or the
/// feature map's projection).
pub(crate) fn view_sql(source: &str) -> String {
    format!(
        "SELECT {VIEW_COLUMNS}, {PSEUDONYM_FN}(distinct_id) AS user_key, \
         {PSEUDONYM_FN}(session_id) AS session_key FROM {source}"
    )
}

/// Keyed hash of each string: 16 hex characters of HMAC-SHA256, after
/// [`DAILY_KEY`] for a daily id. A visitor and the user they sign in as the
/// same day have the same hash, so the same key.
pub(crate) fn pseudonym_udf(key: Vec<u8>) -> ScalarUDF {
    create_udf(
        PSEUDONYM_FN,
        vec![DataType::Utf8],
        DataType::Utf8,
        Volatility::Immutable,
        Arc::new(move |args: &[ColumnarValue]| {
            let arg = args
                .first()
                .ok_or_else(|| DataFusionError::Plan("one argument expected".into()))?;
            let arr = match arg {
                ColumnarValue::Array(a) => a.clone(),
                ColumnarValue::Scalar(s) => s.to_array()?,
            };
            let arr = arrow::compute::cast(&arr, &DataType::Utf8)?;
            let strings = arr
                .as_any()
                .downcast_ref::<StringArray>()
                .ok_or_else(|| DataFusionError::Plan("text expected".into()))?;
            let mut out = StringBuilder::with_capacity(strings.len(), strings.len() * 16);
            for v in strings.iter() {
                match v {
                    None => out.append_null(),
                    Some(v) => {
                        let daily = daily_id::hash(v, daily_id::VISITOR)
                            .or_else(|| daily_id::hash(v, daily_id::USER));
                        out.append_value(match daily {
                            Some(hash) => format!("{DAILY_KEY}{}", pseudonym(&key, hash)),
                            None => pseudonym(&key, v),
                        });
                    }
                }
            }
            Ok(ColumnarValue::Array(Arc::new(out.finish()) as ArrayRef))
        }),
    )
}

fn pseudonym(key: &[u8], value: &str) -> String {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key) else {
        return String::new();
    };
    mac.update(value.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn has_subquery(e: &Expr) -> bool {
    e.exists(|x| {
        Ok(matches!(
            x,
            Expr::ScalarSubquery(_)
                | Expr::Exists(_)
                | Expr::InSubquery(_)
                | Expr::SetComparison(_)
        ))
    })
    .unwrap_or(true)
}

fn is_pseudonym_column(e: &Expr) -> bool {
    matches!(e, Expr::Column(c) if c.name == "user_key" || c.name == "session_key")
}

/// Whether `e` reads `user_key` or `session_key`. Asking if there is one
/// (`IS NULL`, `IS NOT NULL`) does not: it says nothing of who it is.
fn reads_key(e: &Expr) -> bool {
    let mut read = false;
    let walked = e.apply(|x| {
        Ok(match x {
            Expr::IsNull(k) | Expr::IsNotNull(k) if is_pseudonym_column(k) => {
                TreeNodeRecursion::Jump
            }
            x if is_pseudonym_column(x) => {
                read = true;
                TreeNodeRecursion::Stop
            }
            _ => TreeNodeRecursion::Continue,
        })
    });
    walked.is_err() || read
}

/// `e` without the names given to it.
fn unaliased(e: &Expr) -> &Expr {
    match e {
        Expr::Alias(a) => unaliased(&a.expr),
        e => e,
    }
}

/// Is `e` exactly `openlens_pseudonym(<source>)` aliased `alias`, the shape
/// [`view_sql`] gives `user_key` and `session_key`?
fn is_real_pseudonym(e: &Expr, alias: &str, source: &str) -> bool {
    let Expr::Alias(a) = e else { return false };
    if a.name != alias {
        return false;
    }
    matches!(
        a.expr.as_ref(),
        Expr::ScalarFunction(f)
            if f.func.name() == PSEUDONYM_FN
                && matches!(f.args.as_slice(), [Expr::Column(c)] if c.name == source)
    )
}

/// NSEC-01: a column named `user_key` or `session_key` can only reach the
/// aggregate by being the real pseudonym the view computed, never a value
/// an attacker renamed in a sub-query under `FROM`. Below the aggregate we
/// therefore accept any number of filters and sub-query aliases (the
/// `events` view is itself one or more nested views), but the first
/// projection we meet going down must be the view's own: it must define
/// `user_key` as `openlens_pseudonym(distinct_id)` and `session_key` as
/// `openlens_pseudonym(session_id)`, nothing else. Whatever sits below that
/// projection is trusted, since an attacker's SQL text never reaches below
/// the point where the aggregate view was built.
fn check_input_shape(mut node: &LogicalPlan) -> Result<(), String> {
    loop {
        match node {
            LogicalPlan::Filter(f) => {
                if has_subquery(&f.predicate) {
                    return Err(NO_SUBQUERY.into());
                }
                if reads_key(&f.predicate) {
                    return Err(KEYS_ARE_COUNTED.into());
                }
                node = &f.input;
            }
            LogicalPlan::SubqueryAlias(s) => node = &s.input,
            LogicalPlan::Projection(p) => {
                let user_key = p
                    .expr
                    .iter()
                    .any(|e| is_real_pseudonym(e, "user_key", "distinct_id"));
                let session_key = p
                    .expr
                    .iter()
                    .any(|e| is_real_pseudonym(e, "session_key", "session_id"));
                return if user_key && session_key {
                    Ok(())
                } else {
                    Err(
                        "aggregate directly over `events`: no sub-query is allowed under FROM"
                            .into(),
                    )
                };
            }
            _ => {
                return Err(
                    "aggregate directly over `events`: no sub-query is allowed under FROM".into(),
                );
            }
        }
    }
}

/// What the aggregate itself may hold (NSEC-01, D-292), in every place where
/// it takes an expression (its groups, and the arguments, the `FILTER` and
/// the order of each function):
/// - no subquery;
/// - `user_key` and `session_key` only as `count(DISTINCT …)` of the bare
///   column, which is how the threshold itself counts people, or as a group
///   of their own, which holds one person and is dropped;
/// - functions that give a number or a time. A text or a list would be the
///   values of single events, which `GROUP BY` gives for enough people.
fn check_aggregate(a: &Aggregate) -> Result<(), String> {
    if a.group_expr.iter().chain(&a.aggr_expr).any(has_subquery) {
        return Err(NO_SUBQUERY.into());
    }
    let mut groups = a.group_expr.iter().flat_map(|e| match e {
        Expr::GroupingSet(sets) => sets.distinct_expr(),
        e => vec![e],
    });
    if groups.any(|e| !is_pseudonym_column(unaliased(e)) && reads_key(e)) {
        return Err(KEYS_ARE_COUNTED.into());
    }
    // The fields of the groups come first, then one per function.
    let fields = a.schema.fields();
    let functions = fields
        .iter()
        .skip(fields.len().saturating_sub(a.aggr_expr.len()));
    for (e, field) in a.aggr_expr.iter().zip(functions) {
        let Expr::AggregateFunction(f) = unaliased(e) else {
            return Err("aggregate the rows (GROUP BY, count, sum, avg)".into());
        };
        let (name, p) = (f.func.name(), &f.params);
        let counts_keys = name.eq_ignore_ascii_case("count")
            && p.distinct
            && matches!(p.args.as_slice(), [k] if is_pseudonym_column(k));
        if (!counts_keys && p.args.iter().any(reads_key))
            || p.filter.as_deref().is_some_and(reads_key)
            || p.order_by.iter().any(|by| reads_key(&by.expr))
        {
            return Err(KEYS_ARE_COUNTED.into());
        }
        // `date` is a text, and the first and last days are times.
        let a_day = matches!(name, "min" | "max")
            && matches!(p.args.as_slice(), [Expr::Column(c)] if c.name == "date");
        let kind = field.data_type();
        let measures = kind.is_numeric()
            || kind.is_temporal()
            || matches!(kind, DataType::Boolean | DataType::Null);
        if !measures && !a_day {
            return Err(format!(
                "{name}(…) must give a number or a time here: put the column in GROUP BY to read its values"
            ));
        }
    }
    Ok(())
}

/// Check that `plan` only returns aggregates, then add the group-size
/// threshold. The error is a message for the caller.
pub(crate) fn guard(plan: LogicalPlan) -> Result<LogicalPlan, String> {
    let mut window = false;
    plan.apply_with_subqueries(|n| {
        if matches!(n, LogicalPlan::Window(_)) {
            window = true;
            return Ok(TreeNodeRecursion::Stop);
        }
        Ok(TreeNodeRecursion::Continue)
    })
    .map_err(|e| e.to_string())?;
    if window {
        return Err("window functions (OVER) are not allowed: aggregate with GROUP BY".into());
    }
    let mut node = &plan;
    loop {
        match node {
            LogicalPlan::Aggregate(a) => {
                check_input_shape(&a.input)?;
                check_aggregate(a)?;
                break;
            }
            LogicalPlan::Projection(_)
            | LogicalPlan::Filter(_)
            | LogicalPlan::Sort(_)
            | LogicalPlan::Limit(_)
            | LogicalPlan::SubqueryAlias(_) => {
                if node.expressions().iter().any(has_subquery) {
                    return Err(NO_SUBQUERY.into());
                }
                let inputs = node.inputs();
                let [input] = inputs.as_slice() else {
                    return Err("aggregate the rows (GROUP BY, count, sum, avg)".into());
                };
                node = input;
            }
            _ => return Err("aggregate the rows (GROUP BY, count, sum, avg)".into()),
        }
    }
    plan.transform_down(|n| match n {
        LogicalPlan::Aggregate(a) => Ok(Transformed::new(
            threshold(a)?,
            true,
            TreeNodeRecursion::Stop,
        )),
        other => Ok(Transformed::no(other)),
    })
    .map(|t| t.data)
    .map_err(|e| {
        if e.to_string().contains("user_key") {
            "aggregate directly over `events` (its `user_key` must reach the GROUP BY)".into()
        } else {
            e.to_string()
        }
    })
}

/// The distinct `FILTER` conditions of the aggregate functions `exprs`.
fn filters_of(exprs: &[Expr]) -> Vec<&Expr> {
    let mut out: Vec<&Expr> = Vec::new();
    for e in exprs {
        if let Expr::AggregateFunction(f) = unaliased(e)
            && let Some(filter) = f.params.filter.as_deref()
            && !out.contains(&filter)
        {
            out.push(filter);
        }
    }
    out
}

/// The same aggregate, without the rows about fewer than [`MIN_USERS`]
/// people: those of the group, and those that each `FILTER` keeps in it,
/// unless it keeps nobody.
fn threshold(a: Aggregate) -> datafusion::error::Result<LogicalPlan> {
    let mut aggr = a.aggr_expr.clone();
    let everyone = People::count(&a, None, USERS_COL, &mut aggr)?;
    let mut keep = everyone.enough();
    for (i, filter) in filters_of(&a.aggr_expr).into_iter().enumerate() {
        let name = format!("{USERS_COL}_{i}");
        let kept = People::count(&a, Some(filter), &name, &mut aggr)?;
        keep = keep.and(kept.nobody().or(kept.enough()));
    }
    let wide = Aggregate::try_new(a.input.clone(), a.group_expr.clone(), aggr)?;
    let kept = Filter::try_new(keep, Arc::new(LogicalPlan::Aggregate(wide)))?;
    let columns = a.schema.columns().into_iter().map(Expr::Column).collect();
    Ok(LogicalPlan::Projection(Projection::try_new(
        columns,
        Arc::new(LogicalPlan::Filter(kept)),
    )?))
}

/// The columns that count the people of a group. A daily id is another one
/// every day, so those are counted apart, with the days they are of.
struct People {
    /// Keys that stay the same from one day to the next.
    lasting: Expr,
    /// Keys of one day.
    daily: Expr,
    /// Days that have a key of one day.
    days: Expr,
}

impl People {
    /// Add to `aggr` the counts of the rows of `a` that `filter` keeps, in
    /// columns named after `name`.
    fn count(
        a: &Aggregate,
        filter: Option<&Expr>,
        name: &str,
        aggr: &mut Vec<Expr>,
    ) -> datafusion::error::Result<Self> {
        let mut add = |what: &str, column: &str, rows: Expr| {
            let rows = match filter {
                Some(f) => f.clone().and(rows),
                None => rows,
            };
            let count = AggregateFunction::new_udf(
                count_udaf(),
                vec![col(column)],
                true,
                Some(Box::new(rows)),
                vec![],
                None,
            );
            let name = format!("{name}_{what}");
            let count = normalize_col(Expr::AggregateFunction(count), &a.input)?;
            aggr.push(count.alias(name.as_str()));
            Ok::<Expr, DataFusionError>(col(name.as_str()))
        };
        let of_a_day = || col("user_key").like(lit(format!("{DAILY_KEY}%")));
        let lasts = col("user_key").not_like(lit(format!("{DAILY_KEY}%")));
        Ok(Self {
            lasting: add("lasting", "user_key", lasts)?,
            daily: add("daily", "user_key", of_a_day())?,
            days: add("days", "date", of_a_day())?,
        })
    }

    /// Nobody at all.
    fn nobody(&self) -> Expr {
        let none = |count: &Expr| count.clone().eq(lit(0_i64));
        none(&self.lasting).and(none(&self.daily))
    }

    /// At least [`MIN_USERS`] people, when those with a daily id are as many
    /// as on an average day: `lasting + daily / days`, without a division.
    fn enough(&self) -> Expr {
        let missing = lit(MIN_USERS) - self.lasting.clone();
        let by_day = self.daily.clone().gt_eq(missing * self.days.clone());
        self.lasting
            .clone()
            .gt_eq(lit(MIN_USERS))
            .or(self.daily.clone().gt(lit(0_i64)).and(by_day))
    }
}
