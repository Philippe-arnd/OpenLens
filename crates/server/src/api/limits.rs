//! The limits a caller sets on a list of candidates (#1149, D-218): read
//! from the query of `insights`, of the feature relations and of the
//! frictions. A value that is not one is refused, never ignored.

use openlens_engine::commands::frictions::ListInput;
use openlens_engine::{candidates, relations};
use serde::Deserialize;

/// Every limit those lists take, as sent. Each list reads its own.
#[derive(Deserialize, Default)]
pub(crate) struct LimitsQuery {
    kind: Option<String>,
    min_size: Option<String>,
    min_together: Option<String>,
    min_sessions: Option<String>,
    min_share: Option<String>,
    min_difference: Option<String>,
    sort: Option<String>,
    limit: Option<String>,
}

/// What `raw` says, without the blanks; none when empty.
fn text(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|v| !v.is_empty())
}

/// The number in `raw`, if one was sent.
fn number<T: std::str::FromStr>(raw: Option<&str>, name: &str) -> Result<Option<T>, String> {
    text(raw)
        .map(|v| {
            v.parse()
                .map_err(|_| format!("{name} must be a number of 0 or more"))
        })
        .transpose()
}

/// The order named in `raw`, by `parse`; the usual one when absent.
fn order<S: Default>(
    raw: Option<&str>,
    parse: fn(&str) -> Option<S>,
    names: &[&str],
) -> Result<S, String> {
    match text(raw) {
        None => Ok(S::default()),
        Some(v) => parse(v).ok_or_else(|| format!("sort must be one of {}", names.join(", "))),
    }
}

impl LimitsQuery {
    /// The limits of `board.insights`; the command checks their range.
    pub(crate) fn candidates(&self) -> Result<candidates::Pick, String> {
        Ok(candidates::Pick {
            kind: text(self.kind.as_deref()).map(str::to_owned),
            min_size: number(self.min_size.as_deref(), "min_size")?,
            min_difference: number(self.min_difference.as_deref(), "min_difference")?,
            sort: order(
                self.sort.as_deref(),
                candidates::Sort::parse,
                &candidates::Sort::NAMES,
            )?,
            limit: number(self.limit.as_deref(), "limit")?,
        })
    }

    /// The limits of `featuremap.relations`.
    pub(crate) fn relations(&self) -> Result<relations::Pick, String> {
        Ok(relations::Pick {
            min_together: number(self.min_together.as_deref(), "min_together")?,
            min_difference: number(self.min_difference.as_deref(), "min_difference")?,
            sort: order(
                self.sort.as_deref(),
                relations::Sort::parse,
                &relations::Sort::NAMES,
            )?,
            limit: number(self.limit.as_deref(), "limit")?,
        })
    }

    /// `input` with the limits of `frictions.list`.
    pub(crate) fn frictions(self, input: ListInput) -> Result<ListInput, String> {
        Ok(ListInput {
            min_sessions: number(self.min_sessions.as_deref(), "min_sessions")?,
            min_share: number(self.min_share.as_deref(), "min_share")?,
            min_difference: number(self.min_difference.as_deref(), "min_difference")?,
            limit: number(self.limit.as_deref(), "limit")?,
            kind: self.kind,
            sort: self.sort,
            ..input
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn of(q: &str) -> LimitsQuery {
        serde_urlencoded::from_str(q).unwrap()
    }

    #[test]
    fn limits_are_read_and_what_is_not_one_is_refused() {
        let p = of("kind=vital&min_size=50&min_difference=0.1&sort=size&limit=5")
            .candidates()
            .unwrap();
        assert_eq!(p.kind.as_deref(), Some("vital"));
        assert_eq!((p.min_size, p.limit), (Some(50), Some(5)));
        assert_eq!(p.min_difference, Some(0.1));
        assert_eq!(p.sort, candidates::Sort::Size);
        // An empty value is a value not given.
        assert!(of("limit=&sort=").candidates().unwrap().limit.is_none());
        for bad in ["min_size=many", "limit=-1", "sort=best", "min_difference=x"] {
            assert!(of(bad).candidates().is_err(), "{bad}");
        }
        assert!(of("min_together=x").relations().is_err());
        assert_eq!(
            of("min_together=5").relations().unwrap().min_together,
            Some(5)
        );
    }
}
