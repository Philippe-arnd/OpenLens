//! What a query that a caller wrote may hold ([`crate::QueryEngine::cold`]).
//!
//! Each operator of a chain, as in `a OR b OR c`, is one more level of the
//! tree that is walked to plan and run a query, and so is each `UNION` and each
//! table joined. A query is short enough to be refused before that.

use std::ops::ControlFlow::{self, Break, Continue};

use datafusion::sql::parser::{DFParser, Statement};
use datafusion::sql::sqlparser::ast::{Expr, Query, SetExpr, TableFactor, Visit, Visitor};
use datafusion::sql::sqlparser::dialect::GenericDialect;
use datafusion::sql::sqlparser::tokenizer::{Token, Tokenizer};

use crate::QueryError;

/// The most operators in one another.
const OPERATORS: usize = 200;
/// The most `UNION`s, and the most tables.
const PARTS: usize = 100;

type Seen = ControlFlow<&'static str>;

/// Refuse `sql` when it nests too deep, or is no query.
pub(crate) fn check(sql: &str) -> Result<(), QueryError> {
    let refused = |why: &str| Err(QueryError::Rejected(why.into()));
    // `a[1][1]` and `int[][]`: one level each, that no visit counts.
    let tokens = Tokenizer::new(&GenericDialect {}, sql).tokenize();
    let brackets = |all: Vec<Token>| all.iter().filter(|t| **t == Token::LBracket).count();
    if tokens.is_ok_and(|all| brackets(all) > OPERATORS) {
        return refused("the query has too many `[` (200 at most)");
    }
    let statements = DFParser::parse_sql(sql).map_err(|e| QueryError::Rejected(e.to_string()))?;
    for statement in &statements {
        let explained = match statement {
            Statement::Explain(e) => &*e.statement,
            other => other,
        };
        let Statement::Statement(query) = explained else {
            return refused("only a SELECT can be run");
        };
        if let Break(why) = query.visit(&mut Depth::default()) {
            return refused(why);
        }
    }
    Ok(())
}

fn at_most(most: usize, n: usize, why: &'static str) -> Seen {
    if n > most { Break(why) } else { Continue(()) }
}

/// What was met so far.
#[derive(Default)]
struct Depth {
    /// The expressions that hold the one being visited.
    operators: usize,
    unions: usize,
    tables: usize,
}

impl Visitor for Depth {
    type Break = &'static str;

    fn pre_visit_expr(&mut self, _: &Expr) -> Seen {
        self.operators += 1;
        at_most(
            OPERATORS,
            self.operators,
            "the query has too many operators in a row (200 at most): write `x IN ('a', 'b')` instead of `x = 'a' OR x = 'b'`",
        )
    }

    fn post_visit_expr(&mut self, _: &Expr) -> Seen {
        self.operators -= 1;
        Continue(())
    }

    fn pre_visit_query(&mut self, query: &Query) -> Seen {
        self.unions += query.pipe_operators.len();
        let mut parts = vec![&*query.body];
        while let Some(part) = parts.pop() {
            if let SetExpr::SetOperation { left, right, .. } = part {
                self.unions += 1;
                parts.extend([&**left, &**right]);
            }
        }
        at_most(
            PARTS,
            self.unions,
            "the query has too many UNIONs (100 at most): read all the rows in one SELECT, with `IN` or GROUP BY",
        )
    }

    fn pre_visit_table_factor(&mut self, _: &TableFactor) -> Seen {
        self.tables += 1;
        at_most(
            PARTS,
            self.tables,
            "the query has too many tables (100 at most, those of its subqueries included)",
        )
    }
}
