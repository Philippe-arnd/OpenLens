//! SQL functions written in Rust by higher layers (#446).
//!
//! The engine turns a feature map into functions (`feature_of_<hash>`,
//! `role_of_<hash>`) instead of a `CASE` evaluated with regular
//! expressions on every row. The name carries a hash of the rules, so one
//! name always means the same rules, and the SQL text that uses it can be
//! built anywhere without a handle on the engine. Every query context
//! registers the functions defined so far.
//!
//! A long list of a map's keys or events is a function too ([`define_set`]),
//! since a query's text is bounded and a list of values is not.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use arrow::array::{Array, ArrayRef, StringArray, StringBuilder};
use arrow::datatypes::DataType;
use datafusion::error::DataFusionError;
use datafusion::logical_expr::{ColumnarValue, ScalarUDF, Volatility, create_udf};
use datafusion::prelude::SessionContext;

/// A function of text arguments: writes its result into the buffer and
/// returns `true`, or returns `false` for NULL.
pub type TextFn = Arc<dyn Fn(&[Option<&str>], &mut String) -> bool + Send + Sync>;

/// Functions kept at once. Each map version in use defines two; beyond
/// this, those asked for the longest ago go (a plan that already holds one
/// keeps it).
const KEEP: usize = 64;

/// Functions by name, the last one asked for at the end.
type Defined = Mutex<VecDeque<(String, ScalarUDF)>>;

static DEFINED: Defined = Mutex::new(VecDeque::new());
/// Those of [`define_set`], apart: many lists never push a map's rules out.
static SETS: Defined = Mutex::new(VecDeque::new());

/// Whether `name` is defined. Whoever asks is about to use it, so it goes
/// after all the others: the maps read meanwhile do not push it out.
pub fn is_defined(name: &str) -> bool {
    DEFINED.lock().is_ok_and(|mut d| used(&mut d, name))
}

/// Put `name` last; false when it is not there.
fn used(defined: &mut VecDeque<(String, ScalarUDF)>, name: &str) -> bool {
    let found = defined.iter().position(|(n, _)| n == name);
    let Some(it) = found.and_then(|i| defined.remove(i)) else {
        return false;
    };
    defined.push_back(it);
    true
}

/// Keep `make()` under `name` in `defined`, unless the name is there.
fn add(defined: &Defined, name: &str, make: impl FnOnce() -> ScalarUDF) {
    let Ok(mut d) = defined.lock() else {
        return;
    };
    if used(&mut d, name) {
        return;
    }
    if d.len() >= KEEP {
        d.pop_front();
    }
    d.push_back((name.to_owned(), make()));
}

/// Define `name(arg1, …)` over `arity` text arguments, for every query
/// context made from now on. Defining a name again keeps the first one.
pub fn define(name: &str, arity: usize, f: TextFn) {
    add(&DEFINED, name, || udf(name, arity, f));
}

/// Define `name(value)`, whether `value` is one of `values`: true, false,
/// or NULL for a NULL value, as `value IN (…)` answers. For every query
/// context made from now on; defining a name again keeps the first one.
pub fn define_set<'a>(name: &str, values: impl IntoIterator<Item = &'a str>) {
    add(&SETS, name, || {
        let values: HashSet<String> = values.into_iter().map(str::to_owned).collect();
        crate::internal::id_test(name, move |v| values.contains(v))
    });
}

/// Add every defined function to `ctx`.
pub(crate) fn register(ctx: &SessionContext) {
    for defined in [&DEFINED, &SETS] {
        let Ok(d) = defined.lock() else {
            continue;
        };
        for (_, f) in d.iter() {
            ctx.register_udf(f.clone());
        }
    }
}

/// `name(arg1, …)` over `arity` text arguments, as a DataFusion function.
pub(crate) fn udf(name: &str, arity: usize, f: TextFn) -> ScalarUDF {
    create_udf(
        name,
        vec![DataType::Utf8; arity],
        DataType::Utf8,
        Volatility::Immutable,
        Arc::new(move |args: &[ColumnarValue]| {
            if args.len() != arity {
                return Err(DataFusionError::Plan(format!("{arity} arguments expected")));
            }
            let rows = args
                .iter()
                .find_map(|a| match a {
                    ColumnarValue::Array(a) => Some(a.len()),
                    ColumnarValue::Scalar(_) => None,
                })
                .unwrap_or(1);
            let mut cols: Vec<ArrayRef> = Vec::with_capacity(arity);
            for a in args {
                let a = match a {
                    ColumnarValue::Array(a) => a.clone(),
                    ColumnarValue::Scalar(s) => s.to_array_of_size(rows)?,
                };
                cols.push(arrow::compute::cast(&a, &DataType::Utf8)?);
            }
            let cols: Vec<&StringArray> = cols
                .iter()
                .map(|c| {
                    c.as_any()
                        .downcast_ref::<StringArray>()
                        .ok_or_else(|| DataFusionError::Plan("text expected".into()))
                })
                .collect::<Result<_, _>>()?;
            let mut out = StringBuilder::with_capacity(rows, rows * 8);
            let mut buf = String::new();
            let mut row: Vec<Option<&str>> = vec![None; arity];
            for i in 0..rows {
                for (slot, c) in row.iter_mut().zip(&cols) {
                    *slot = (!c.is_null(i)).then(|| c.value(i));
                }
                buf.clear();
                if f(&row, &mut buf) {
                    out.append_value(&buf);
                } else {
                    out.append_null();
                }
            }
            Ok(ColumnarValue::Array(Arc::new(out.finish()) as ArrayRef))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A board asks for its functions, then runs for minutes. However many
    /// maps are read meanwhile, they push out those nobody asked for.
    #[test]
    fn a_function_in_use_outlives_those_nobody_asks_for() {
        let defined = Defined::default();
        let define = |name: &str| add(&defined, name, || udf(name, 1, Arc::new(|_, _| false)));
        define("in_use");
        define("left");
        for i in 0..KEEP {
            assert!(used(&mut defined.lock().unwrap(), "in_use"), "after {i}");
            define(&format!("other_{i}"));
        }
        assert!(!used(&mut defined.lock().unwrap(), "left"));
        assert_eq!(defined.lock().unwrap().len(), KEEP);
    }
}
