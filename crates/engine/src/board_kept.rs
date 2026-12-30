//! The period blocks of a board over closed days, kept by the caller and
//! handed back so the board does not read them again (#516, D-064).
//!
//! A date range that ends before today reads its period blocks (sessions,
//! the daily active series and curves, features with their success events, roles,
//! the window and its comparison, the server's requests and the capture
//! coverage) from days that are over: they change only
//! when something is written to one of those days. The other blocks (DAU,
//! WAU, MAU, known users, Web Vitals…) keep their windows before now and are
//! computed on every board.

use super::*;
use crate::board_backend::ServerLine;
use crate::capture_coverage::CaptureCoverage;

/// What a board read from its window's days, and only that.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PeriodBlocks {
    /// The blocks that count people; none in what one role's board takes
    /// from the board of everyone ([`PeriodBlocks::for_any_role`]).
    people: Option<PeopleBlocks>,
    /// The server's requests and what the browsers reported of them: no
    /// person is in them, so they are the same for every role (D-480).
    server: Option<ServerLine>,
    capture_coverage: Option<CaptureCoverage>,
}

/// The period blocks that count people, which a role changes.
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct PeopleBlocks {
    sessions: Sessions,
    dau_series: Vec<(String, i64)>,
    curves: Option<Curves>,
    movement: Option<Movement>,
    performance: Option<performance::Performance>,
    features: Vec<FeatureUse>,
    roles: Vec<RoleUsers>,
    role_gaps: Vec<(String, i64)>,
    window: Option<BoardWindow>,
}

impl PeriodBlocks {
    /// The period blocks of a computed board.
    #[must_use]
    pub fn of(b: &Board) -> Self {
        Self {
            people: Some(PeopleBlocks {
                sessions: b.sessions.clone(),
                dau_series: b.dau_series.clone(),
                curves: b.curves.clone(),
                movement: b.movement.clone(),
                performance: b.performance.clone(),
                features: b.features.clone(),
                roles: b.roles.clone(),
                role_gaps: b.role_gaps.clone(),
                window: b.window.clone(),
            }),
            server: b.server.clone(),
            capture_coverage: b.capture_coverage.clone(),
        }
    }

    /// The blocks that do not depend on the role: what the board of one
    /// role can take from the board of everyone, whose other filters are
    /// the same.
    #[must_use]
    pub fn for_any_role(&self) -> Self {
        Self {
            people: None,
            ..self.clone()
        }
    }

    /// The blocks that count people, when these have them.
    pub(crate) fn people(&self) -> Option<&PeopleBlocks> {
        self.people.as_ref()
    }

    /// The kept server line, or else what `read` finds.
    pub(crate) async fn server_or(
        kept: Option<&Self>,
        read: impl Future<Output = Result<ServerLine>>,
    ) -> Result<ServerLine> {
        match kept.and_then(|k| k.server.clone()) {
            Some(s) => Ok(s),
            None => read.await,
        }
    }

    /// The kept capture coverage, or else what `read` finds.
    pub(crate) async fn coverage_or(
        kept: Option<&Self>,
        read: impl Future<Output = Result<CaptureCoverage>>,
    ) -> Result<CaptureCoverage> {
        match kept.and_then(|k| k.capture_coverage.clone()) {
            Some(c) => Ok(c),
            None => read.await,
        }
    }
}

impl PeopleBlocks {
    /// Put these blocks in `b`, in place of what it computed for them.
    pub(crate) fn put_into(&self, b: &mut Board) {
        b.sessions = self.sessions.clone();
        b.dau_series = self.dau_series.clone();
        b.curves = self.curves.clone();
        b.movement = self.movement.clone();
        b.performance = self.performance.clone();
        b.features = self.features.clone();
        b.roles = self.roles.clone();
        b.role_gaps = self.role_gaps.clone();
        b.window = self.window.clone();
    }
}

/// `sql`, or nothing read when its block is `kept` from an earlier board.
pub(crate) async fn unless_kept(
    q: &QueryEngine,
    project: &str,
    sql: &str,
    kept: bool,
) -> std::result::Result<openlens_query::QueryResult, QueryError> {
    if kept {
        return Ok(openlens_query::QueryResult {
            columns: Vec::new(),
            rows: Vec::new(),
            truncated: false,
        });
    }
    q.sql(project, sql).await
}
