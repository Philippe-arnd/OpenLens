//! What a query that a caller wrote may hold ([`crate::QueryEngine::cold`]).
//!
//! Each operator of a chain, as in `a OR b OR c`, is one more level of the
//! tree that is walked to plan and run a query, and so is each `UNION` and each
//! table joined. A part named by `WITH` is planned again each time it is read,
//! and a column again for each time an outer query uses it, so both are counted
//! as many times. A query is short enough to be refused before that.

use std::collections::HashMap;
use std::ops::ControlFlow::{self, Break, Continue};

use datafusion::sql::parser::{DFParser, Statement};
use datafusion::sql::sqlparser::ast::{
    Expr, Ident, ObjectName, Query, SelectItem, SetExpr, TableFactor, Visit, Visitor,
    visit_expressions,
};
use datafusion::sql::sqlparser::dialect::GenericDialect;
use datafusion::sql::sqlparser::keywords::Keyword;
use datafusion::sql::sqlparser::tokenizer::{Token, Tokenizer};

use crate::QueryError;

/// The most operators in one another.
const OPERATORS: usize = 200;
/// The most `UNION`s, the most tables, and the most `*`.
const PARTS: usize = 100;

/// The most tables and `UNION`s once each part named by `WITH` is put where it
/// is read.
const READS: usize = 300;
/// The most columns, values and calls in one expression, once each column of an
/// inner query is replaced by what it is made of.
const COLUMNS: usize = 100_000;
/// The most calls with a syntax of their own in one another.
const SPECIAL: usize = 10;

type Seen = ControlFlow<&'static str>;

/// Refuse `sql` when it nests too deep, or is no query.
pub(crate) fn check(sql: &str) -> Result<(), QueryError> {
    let refused = |why: &str| Err(QueryError::Rejected(why.into()));
    // `a[1][1]` and `int[][]`: one level each, that no visit counts.
    let tokens = Tokenizer::new(&GenericDialect {}, sql).tokenize();
    let brackets = |all: Vec<Token>| all.iter().filter(|t| **t == Token::LBracket).count();
    if let Ok(all) = tokens {
        if special(&all) > SPECIAL {
            return refused(
                "the query has too many calls such as CAST, FLOOR or EXTRACT in one another, or of INTERVAL without a quoted value (10 at most)",
            );
        }
        if brackets(all) > OPERATORS {
            return refused("the query has too many `[` (200 at most)");
        }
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

/// The calls that the parser has a syntax of their own for, in one another, and
/// each `INTERVAL` whose value is no text or number, as `INTERVAL '7 days'` has.
fn special(tokens: &[Token]) -> usize {
    let mut tokens = tokens
        .iter()
        .filter(|t| !matches!(t, Token::Whitespace(_)))
        .peekable();
    // Whether each bracket that is open is one of these calls.
    let mut open = Vec::new();
    let (mut depth, mut deepest, mut intervals) = (0_usize, 0, 0);
    let (mut call, mut kind) = (false, false);
    while let Some(token) = tokens.next() {
        match token {
            Token::LParen | Token::LBracket => {
                open.push(call);
                depth += usize::from(call);
                deepest = deepest.max(depth);
            }
            Token::RParen | Token::RBracket => {
                depth -= usize::from(open.pop().unwrap_or(false));
            }
            // After `AS` or `::`, it is the type.
            Token::Word(w) if w.keyword == Keyword::INTERVAL && !kind => {
                let plain = matches!(
                    tokens.peek(),
                    Some(
                        Token::SingleQuotedString(_)
                            | Token::Number(..)
                            | Token::Comma
                            | Token::RParen
                    ) | None
                );
                intervals += usize::from(!plain);
            }
            _ => {}
        }
        kind = match token {
            Token::DoubleColon => true,
            Token::Word(w) => w.keyword == Keyword::AS,
            _ => false,
        };
        call = matches!(token, Token::Word(w) if matches!(
            w.keyword,
            Keyword::ARRAY
                | Keyword::CAST
                | Keyword::CEIL
                | Keyword::CONVERT
                | Keyword::EXTRACT
                | Keyword::FLOOR
                | Keyword::OVERLAY
                | Keyword::POSITION
                | Keyword::SAFE_CAST
                | Keyword::SUBSTR
                | Keyword::SUBSTRING
                | Keyword::TRY_CAST
                | Keyword::TRY_CONVERT
        ));
    }
    deepest + intervals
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
    /// Each `*` of a `SELECT` is written out as all the columns it stands for.
    stars: usize,
    /// The queries that hold the part being visited, the innermost last.
    queries: Vec<Part>,
}

/// What a query is made of, once its parts are put in place.
#[derive(Clone, Default)]
struct Size {
    /// Its tables and its `UNION`s.
    reads: usize,
    /// How many columns each of its own is made of, by name.
    columns: HashMap<String, usize>,
    /// The same for one whose name is not known: at least this, for all.
    others: usize,
    /// The same for its conditions and its order, which are no columns, with
    /// those of the parts that it reads: they end up side by side.
    conditions: usize,
}

impl Size {
    fn one_table() -> Self {
        Self {
            reads: 1,
            ..Self::default()
        }
    }

    fn column(&self, name: &str) -> usize {
        let known = self.columns.get(name).copied().unwrap_or(1);
        known.max(self.others)
    }

    fn longest(&self) -> usize {
        let named = self.columns.values().copied().max();
        named.unwrap_or(1).max(self.others)
    }

    fn set(&mut self, name: String, made_of: usize) {
        let column = self.columns.entry(name).or_default();
        *column = made_of.max(*column);
    }

    /// The columns of `other` too.
    fn add_columns(&mut self, other: &Self) {
        for (name, made_of) in &other.columns {
            self.set(name.clone(), *made_of);
        }
        self.others = self.others.max(other.others);
    }

    /// How many columns, values and calls `part` of a query that reads these is
    /// made of.
    fn made_of(&self, part: &impl Visit) -> usize {
        let mut n = 0_usize;
        let _ = visit_expressions(part, |e| {
            let name = match e {
                Expr::Identifier(name) => Some(name),
                Expr::CompoundIdentifier(path) => path.last(),
                _ => None,
            };
            n = n.saturating_add(name.map_or(1, |name| self.column(&named(name))));
            ControlFlow::<()>::Continue(())
        });
        n
    }

    /// The columns of `query`, which reads these.
    fn of(&self, query: &Query) -> Self {
        let mut out = Self {
            reads: self.reads.max(1),
            conditions: self.conditions,
            ..Self::default()
        };
        let mut parts = vec![&*query.body];
        while let Some(part) = parts.pop() {
            let select = match part {
                SetExpr::Select(select) => select,
                SetExpr::SetOperation { left, right, .. } => {
                    parts.extend([&**left, &**right]);
                    continue;
                }
                _ => {
                    out.add_columns(self);
                    continue;
                }
            };
            for item in &select.projection {
                // A value counts too: what is made of it grows as fast.
                let made_of = self.made_of(item).max(1);
                match item {
                    SelectItem::ExprWithAlias { alias, .. } => out.set(named(alias), made_of),
                    SelectItem::UnnamedExpr(Expr::Identifier(name)) => {
                        out.set(named(name), made_of);
                    }
                    SelectItem::UnnamedExpr(Expr::CompoundIdentifier(path)) => {
                        if let Some(name) = path.last() {
                            out.set(named(name), made_of);
                        }
                    }
                    SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(..) => {
                        out.add_columns(self);
                        // Those of a `REPLACE`.
                        out.others = out.others.max(made_of);
                    }
                    _ => out.others = out.others.max(made_of),
                }
            }
            // These may use the names that this part gives, too.
            let mut all = self.clone();
            for (name, made_of) in &out.columns {
                all.set(name.clone(), *made_of);
            }
            let conditions = [
                self.made_of(&select.selection),
                all.made_of(&select.group_by),
                all.made_of(&select.having),
                all.made_of(&select.qualify),
                all.made_of(&query.order_by),
            ];
            let joins = select.from.iter().flat_map(|from| &from.joins);
            out.conditions = joins
                .map(|join| self.made_of(&join.join_operator))
                .chain(conditions)
                .fold(out.conditions, usize::saturating_add);
        }
        // The columns of a `UNION` have the names of its first part.
        if matches!(&*query.body, SetExpr::SetOperation { .. }) {
            out.others = out.longest();
        }
        out
    }
}

/// A query being visited.
struct Part {
    /// The names its `WITH` has still to define, the next one last, and whether
    /// each names its columns too. They come before the rest.
    names: Vec<(String, bool)>,
    /// Those defined.
    with: HashMap<String, Size>,
    /// What it reads so far.
    size: Size,
}

/// A name as the planner reads it.
fn named(ident: &Ident) -> String {
    match ident.quote_style {
        Some(_) => ident.value.clone(),
        None => ident.value.to_lowercase(),
    }
}

impl Depth {
    /// The size of the table `name`, or of the part of the query it names.
    fn size_of(&self, name: &ObjectName) -> Size {
        let only = match &name.0[..] {
            [only] => only.as_ident().map(named),
            _ => None,
        };
        let mut around = self.queries.iter().rev();
        only.and_then(|name| around.find_map(|q| q.with.get(&name)))
            .cloned()
            .unwrap_or_else(Size::one_table)
    }

    /// Count what the innermost query reads.
    fn read(&mut self, size: &Size) -> Seen {
        let Some(query) = self.queries.last_mut() else {
            return Continue(());
        };
        let all = &mut query.size;
        all.reads = all.reads.saturating_add(size.reads);
        all.conditions = all.conditions.saturating_add(size.conditions);
        all.add_columns(size);
        at_most(
            READS,
            all.reads,
            "the query reads too many tables, once each part named by WITH is counted as many times as it is read (300 at most)",
        )
    }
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
        let mut unions = 0;
        let mut parts = vec![&*query.body];
        while let Some(part) = parts.pop() {
            match part {
                SetExpr::SetOperation { left, right, .. } => {
                    unions += 1;
                    parts.extend([&**left, &**right]);
                }
                SetExpr::Select(select) => {
                    let star = |item: &&SelectItem| {
                        matches!(
                            item,
                            SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(..)
                        )
                    };
                    self.stars += select.projection.iter().filter(star).count();
                }
                _ => {}
            }
        }
        at_most(
            PARTS,
            self.stars,
            "the query has too many `*` (100 at most): name the columns",
        )?;
        self.unions += unions;
        let with = query.with.iter().flat_map(|with| &with.cte_tables);
        self.queries.push(Part {
            names: with
                .rev()
                .map(|cte| (named(&cte.alias.name), !cte.alias.columns.is_empty()))
                .collect(),
            with: HashMap::new(),
            size: Size {
                reads: unions,
                ..Size::default()
            },
        });
        at_most(
            PARTS,
            self.unions,
            "the query has too many UNIONs (100 at most): read all the rows in one SELECT, with `IN` or GROUP BY",
        )
    }

    fn post_visit_query(&mut self, query: &Query) -> Seen {
        let Some(done) = self.queries.pop() else {
            return Continue(());
        };
        let mut size = done.size.of(query);
        at_most(
            COLUMNS,
            size.longest().max(size.conditions),
            "the columns of the query are made of too many others, from one inner query to the next: use each one fewer times",
        )?;
        if let Some(outer) = self.queries.last_mut()
            && let Some((name, renames)) = outer.names.pop()
        {
            if renames {
                size.others = size.longest();
            }
            outer.with.insert(name, size);
            return Continue(());
        }
        self.read(&size)
    }

    /// `AS t(a, b)` gives other names to the columns.
    fn post_visit_table_factor(&mut self, table: &TableFactor) -> Seen {
        if let TableFactor::Table { alias, .. } | TableFactor::Derived { alias, .. } = table
            && alias.as_ref().is_some_and(|a| !a.columns.is_empty())
            && let Some(query) = self.queries.last_mut()
        {
            query.size.others = query.size.longest();
        }
        Continue(())
    }

    fn pre_visit_table_factor(&mut self, table: &TableFactor) -> Seen {
        self.tables += 1;
        match table {
            TableFactor::Table { name, .. } => {
                let size = self.size_of(name);
                self.read(&size)?;
            }
            // Their own tables are counted.
            TableFactor::Derived { .. } | TableFactor::NestedJoin { .. } => {}
            _ => self.read(&Size::one_table())?,
        }
        at_most(
            PARTS,
            self.tables,
            "the query has too many tables (100 at most, those of its subqueries included)",
        )
    }
}
