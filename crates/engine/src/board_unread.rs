//! The blocks of a board that could not be read (#1206, D-269). One that
//! fails leaves the others on the board, which names it and says why: it
//! never looks empty.
//!
//! Only the blocks of [`BoardBlock`] can be missing. The people, the
//! sessions, the features, the roles and the window's comparison are the
//! board: when one of them fails, there is none.
//!
//! What decides something from a board refuses one that lacks a block
//! ([`Board::all_read`]): [`crate::commands::Host`] gives no other.

use serde::Serializer;

use super::*;

/// A block that a board can lack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardBlock {
    /// [`Board::vitals`].
    Vitals,
    /// [`Board::performance`].
    Performance,
    /// [`Board::curves`], those of the features included.
    Curves,
    /// [`Board::movement`].
    Movement,
    /// [`Board::feature_moves`], and the period before of every feature.
    FeatureMoves,
    /// [`Board::top_errors`].
    TopErrors,
    /// [`Aside::lifecycle`].
    Lifecycle,
    /// [`Aside::visitors`].
    Visitors,
    /// [`Aside::mood`], and [`Board::mood_7d`].
    Mood,
    /// [`Aside::plans`].
    Plans,
    /// [`Board::server`].
    Server,
    /// [`Board::capture_coverage`].
    CaptureCoverage,
    /// [`Board::churn`].
    Churn,
    /// [`Aside::flag_cohorts`].
    FlagCohorts,
    /// [`Aside::agent_visitors`].
    AgentVisitors,
    /// [`Detail`]: every part computed on demand (D-276).
    Detail,
}

impl BoardBlock {
    /// Its key in the board's JSON.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Vitals => "vitals",
            Self::Performance => "performance",
            Self::Curves => "curves",
            Self::Movement => "movement",
            Self::FeatureMoves => "feature_moves",
            Self::TopErrors => "top_errors",
            Self::Lifecycle => "lifecycle",
            Self::Visitors => "visitors",
            Self::Mood => "mood",
            Self::Plans => "plans",
            Self::Server => "server",
            Self::CaptureCoverage => "capture_coverage",
            Self::Churn => "churn",
            Self::FlagCohorts => "flag_cohorts",
            Self::AgentVisitors => "agent_visitors",
            Self::Detail => "detail",
        }
    }
}

impl Serialize for BoardBlock {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}

/// Why a block, or a whole board, could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnreadReason {
    /// A query ran longer than it may.
    TimeLimit,
    /// A query needs more memory than the server gives one, even alone.
    Memory,
    /// Anything else: the server's log has it.
    Error,
}

impl UnreadReason {
    /// Why `err` came instead of numbers.
    #[must_use]
    pub fn of(err: &EngineError) -> Self {
        match err {
            EngineError::Query(QueryError::Timeout(_)) => Self::TimeLimit,
            EngineError::Query(QueryError::TooBig) => Self::Memory,
            _ => Self::Error,
        }
    }

    /// It in words, after the name of a block.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::TimeLimit => "it took too long",
            Self::Memory => "it needs more memory than the server gives a query",
            Self::Error => "the server log says why",
        }
    }
}

/// A block that could not be read, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnreadBlock {
    /// Which one.
    pub block: BoardBlock,
    /// Why.
    pub reason: UnreadReason,
    /// The error itself, for the server's log.
    #[serde(skip)]
    pub error: String,
}

/// What is read beside a board and could not be: the place of its tile says
/// so (D-281). Apart from [`Board::unread`], since nothing that decides
/// something from a board reads them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnreadBeside {
    /// The revenue of the same filters.
    pub revenue: bool,
}

/// The blocks of one board that failed so far.
#[derive(Default)]
pub(crate) struct Unread(Vec<UnreadBlock>);

impl Unread {
    /// What was read for `block`; none, and noted, when it failed.
    ///
    /// # Errors
    /// A filter that is not acceptable: it is wrong for every block.
    pub(crate) fn take<T, E: Into<EngineError>>(
        &mut self,
        block: BoardBlock,
        read: std::result::Result<T, E>,
    ) -> Result<Option<T>> {
        let err = match read {
            Ok(v) => return Ok(Some(v)),
            Err(e) => e.into(),
        };
        if matches!(err, EngineError::InvalidFilter(_)) {
            return Err(err);
        }
        if !self.0.iter().any(|u| u.block == block) {
            self.0.push(UnreadBlock::of(block, &err));
        }
        Ok(None)
    }

    /// The blocks that failed, for [`Board::unread`].
    pub(crate) fn blocks(self) -> Vec<UnreadBlock> {
        self.0
    }
}

impl UnreadBlock {
    /// `block`, which `err` kept from being read.
    pub(crate) fn of(block: BoardBlock, err: &EngineError) -> Self {
        Self {
            block,
            reason: UnreadReason::of(err),
            error: err.to_string(),
        }
    }
}

impl Board {
    /// Whether `block` could not be read: its place says so, instead of
    /// that there is nothing.
    #[must_use]
    pub fn is_unread(&self, block: BoardBlock) -> bool {
        self.unread.iter().any(|u| u.block == block)
    }

    /// Whether every block was read, for what decides something from a board.
    ///
    /// # Errors
    /// [`EngineError::Unread`], which names the missing blocks.
    pub fn all_read(&self) -> Result<()> {
        all_read(&self.unread)
    }
}

/// Refuse when one of `unread` is missing.
pub(crate) fn all_read(unread: &[UnreadBlock]) -> Result<()> {
    if unread.is_empty() {
        return Ok(());
    }
    let named: Vec<String> = unread
        .iter()
        .map(|u| format!("{} ({})", u.block.key(), u.reason.words()))
        .collect();
    Err(EngineError::Unread(named.join(", ")))
}

impl FullBoard {
    /// The board `home` and its blocks `aside`, when `err` kept its
    /// [`Detail`] from being computed: it is named as a block that could not
    /// be read, so nothing is decided from it either.
    #[must_use]
    pub fn without_parts(home: Board, aside: Aside, err: &EngineError) -> Self {
        let WithAside { mut home, aside } = WithAside::of(home, aside);
        home.unread.push(UnreadBlock::of(BoardBlock::Detail, err));
        Self {
            home,
            aside,
            detail: Detail::default(),
        }
    }

    /// As JSON, without the keys of the blocks that could not be read:
    /// `unread` names them, and none is given as empty.
    #[must_use]
    pub fn json(&self) -> Value {
        let mut out = serde_json::to_value(self).unwrap_or_default();
        if let Value::Object(keys) = &mut out {
            for u in &self.home.unread {
                keys.remove(u.block.key());
                if u.block == BoardBlock::Vitals {
                    // It explains the vitals.
                    keys.remove("vitals_why");
                }
                // Several keys, and not one of that name.
                if u.block == BoardBlock::Detail
                    && let Ok(Value::Object(parts)) = serde_json::to_value(&self.detail)
                {
                    keys.retain(|key, _| !parts.contains_key(key));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_block_is_noted_once_with_its_reason() {
        let failed = |e: QueryError| std::result::Result::<i64, _>::Err(e);
        let mut u = Unread::default();
        let slow = std::time::Duration::from_secs(120);
        assert_eq!(
            u.take(BoardBlock::Mood, Ok::<_, QueryError>(3)).unwrap(),
            Some(3)
        );
        for (block, e) in [
            (BoardBlock::Churn, QueryError::Timeout(slow)),
            (BoardBlock::Curves, QueryError::TooBig),
            (BoardBlock::Curves, QueryError::Busy),
            (BoardBlock::Vitals, QueryError::Storage("x".into())),
        ] {
            assert_eq!(u.take(block, failed(e)).unwrap(), None);
        }
        let b = Board {
            unread: u.blocks(),
            ..Board::default()
        };
        let noted: Vec<_> = b.unread.iter().map(|u| (u.block, u.reason)).collect();
        assert_eq!(
            noted,
            [
                (BoardBlock::Churn, UnreadReason::TimeLimit),
                (BoardBlock::Curves, UnreadReason::Memory),
                (BoardBlock::Vitals, UnreadReason::Error),
            ]
        );
        assert!(b.is_unread(BoardBlock::Vitals) && !b.is_unread(BoardBlock::Mood));
        let refused = b.all_read().unwrap_err().to_string();
        assert!(refused.contains("churn (it took too long)"), "{refused}");
        Board::default().all_read().unwrap();
    }

    /// A filter nobody can read is the caller's mistake, not a missing block.
    #[test]
    fn a_wrong_filter_still_refuses_the_board() {
        let wrong = std::result::Result::<(), _>::Err(EngineError::InvalidFilter("value"));
        assert!(Unread::default().take(BoardBlock::Mood, wrong).is_err());
    }

    /// Rule 11: a missing block has no key at all, and the board names it.
    #[test]
    fn the_json_names_a_missing_block_and_gives_no_empty_one() {
        let whole = FullBoard::default().json();
        assert!(whole.get("unread").is_none());
        assert!(whole["vitals"].is_array() && whole["flag_cohorts"].is_array());
        let missing = |block| UnreadBlock {
            block,
            reason: UnreadReason::Memory,
            error: "query 12 of /srv/data".into(),
        };
        let home = Board {
            unread: [BoardBlock::Vitals, BoardBlock::FlagCohorts]
                .map(missing)
                .to_vec(),
            ..Board::default()
        };
        let json = FullBoard::of(home, Aside::default(), Detail::default()).json();
        for key in ["vitals", "vitals_why", "flag_cohorts"] {
            assert!(json.get(key).is_none(), "{key} looks read, and empty");
        }
        assert_eq!(
            json["unread"],
            serde_json::json!([
                { "block": "vitals", "reason": "memory" },
                { "block": "flag_cohorts", "reason": "memory" },
            ])
        );
        assert!(json["users"].is_object());
    }

    /// The parts on demand are missing together: none of their keys is
    /// there, and those of the home page are (D-276).
    #[test]
    fn the_json_of_a_board_without_its_parts_names_them_and_keeps_the_rest() {
        let keys = |v: Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
        let parts = keys(serde_json::to_value(Detail::default()).unwrap());
        let home = keys(serde_json::to_value(Board::default()).unwrap());
        assert!(parts.len() > 5 && home.len() > 5);

        let slow = QueryError::Timeout(std::time::Duration::from_secs(120));
        let b = FullBoard::without_parts(Board::default(), Aside::default(), &slow.into());
        let json = b.json();
        for key in &parts {
            assert!(json.get(key).is_none(), "{key} looks read, and empty");
        }
        for key in &home {
            assert!(json.get(key).is_some(), "{key} was read");
        }
        assert!(json["users"].get("resurrected").is_none());
        assert_eq!(
            json["unread"],
            serde_json::json!([{ "block": "detail", "reason": "time_limit" }])
        );
        assert!(b.all_read().is_err(), "nothing is decided from it");
    }
}
