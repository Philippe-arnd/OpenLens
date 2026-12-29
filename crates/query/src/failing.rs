//! Queries that fail on purpose (#1206), for the tests of what a page does
//! when one of its blocks cannot be read. The server never makes such an
//! engine.

use std::sync::Arc;

use crate::{QueryEngine, QueryError};

/// Pieces of SQL: a query that contains one of them fails.
pub(crate) type Failing = Arc<[String]>;

impl QueryEngine {
    /// This engine, whose queries that contain one of `parts` run out of
    /// memory, the second attempt included.
    #[must_use]
    pub fn failing_for_tests(&self, parts: &[&str]) -> Self {
        Self {
            failing: parts.iter().map(|p| (*p).to_owned()).collect(),
            ..self.clone()
        }
    }

    /// Fails for a query named by [`Self::failing_for_tests`].
    pub(crate) fn check_failing(&self, sql: &str) -> Result<(), QueryError> {
        if self.failing.iter().any(|p| sql.contains(p.as_str())) {
            return Err(QueryError::TooBig);
        }
        Ok(())
    }
}
