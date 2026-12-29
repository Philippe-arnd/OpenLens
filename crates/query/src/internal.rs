//! Whether an id is one of the team's own people, without a join (#444).
//!
//! Board filters left out internal people with `distinct_id NOT IN (SELECT
//! person FROM persons WHERE internal)`. DataFusion planned it as an anti
//! join that built its hash table on the events, then emitted every kept
//! event at once, as one batch: at 1 M events the board snapshot was a
//! single 966,000-row batch, every board query ran on one thread over
//! million-row arrays, and the board took three times longer and twice the
//! memory once the identity join (#445) stopped hiding it. The internal
//! people are already in memory (`persons`, a few rows), so each id is
//! looked up instead.

use std::collections::HashSet;
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, BooleanBuilder, StringArray};
use arrow::datatypes::DataType;
use datafusion::error::DataFusionError;
use datafusion::logical_expr::{ColumnarValue, ScalarUDF, Volatility, create_udf};

/// The SQL name of the team test.
pub(crate) const IS_INTERNAL: &str = "is_internal";
/// The SQL name of the user test (#1163, D-191).
pub(crate) const IS_USER: &str = "is_user";

/// Ids marked internal.
pub(crate) type Internal = Arc<HashSet<String>>;

/// `is_internal(id)`: true for an internal person, false otherwise (NULL
/// for a NULL id, as `NOT IN` would leave it).
pub(crate) fn is_internal_udf(internal: Internal) -> ScalarUDF {
    id_test(IS_INTERNAL, move |id| {
        !internal.is_empty() && internal.contains(id)
    })
}

/// Who counts as a user (#1163, D-150, D-191): the one place with the rule.
#[derive(Debug, Clone, Default)]
pub(crate) struct Users {
    /// Every identified person, the team included.
    identified: HashSet<String>,
    /// The app identified somebody who is not on the team.
    anyone: bool,
}

impl Users {
    /// From `(id, internal)` of every identified person.
    pub(crate) fn new<'a>(persons: impl Iterator<Item = (&'a str, bool)>) -> Self {
        let mut users = Self::default();
        for (id, internal) in persons {
            users.identified.insert(id.to_owned());
            users.anyone |= !internal;
        }
        users
    }

    /// Whether `id` is a user: a person passed to `identify`. When nobody
    /// but the team was ever identified, every visitor counts. The
    /// `$server` pseudo user is never one. A team member is one here: the
    /// board's filter leaves the team out, unless it is asked for.
    fn contains(&self, id: &str) -> bool {
        id != openlens_event::names::SERVER_ID && (!self.anyone || self.identified.contains(id))
    }
}

/// `is_user(id)`: true for a user, false otherwise (NULL for a NULL id).
/// A function, not `IN (SELECT person FROM persons)`: that form is a join
/// and cannot sit in an aggregate, so a query that counted people beside
/// events had to leave the rule out.
pub(crate) fn is_user_udf(users: Arc<Users>) -> ScalarUDF {
    id_test(IS_USER, move |id| users.contains(id))
}

/// A function `name(id)` answering `test` for each id, NULL for a NULL one.
pub(crate) fn id_test(
    name: &str,
    test: impl Fn(&str) -> bool + Send + Sync + 'static,
) -> ScalarUDF {
    create_udf(
        name,
        vec![DataType::Utf8],
        DataType::Boolean,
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
            let ids = arr
                .as_any()
                .downcast_ref::<StringArray>()
                .ok_or_else(|| DataFusionError::Plan("text expected".into()))?;
            let mut out = BooleanBuilder::with_capacity(ids.len());
            for v in ids.iter() {
                out.append_option(v.map(&test));
            }
            Ok(ColumnarValue::Array(Arc::new(out.finish()) as ArrayRef))
        }),
    )
}
