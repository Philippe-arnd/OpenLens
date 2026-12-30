//! Which blocks of a board are computed (#1227, D-311). A page reads them
//! all. The hourly pass over the goals reads those that its KPIs come from,
//! with the queries of the board, so both give the same numbers.
//!
//! A board made of some of its blocks looks like one with nothing in the
//! others. It is private to the crate, and its only reader answers the KPIs
//! it was asked for (`commands::goals::now`).

use std::collections::BTreeSet;
use std::future::Future;

/// A block of the whole board that a KPI is read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Block {
    /// [`crate::Board::sessions`].
    Sessions,
    /// [`crate::Board::users`].
    Users,
    /// [`crate::Board::vitals`].
    Vitals,
    /// [`crate::Board::features`], with their success events.
    Features,
    /// [`crate::Aside::lifecycle`].
    Lifecycle,
    /// [`crate::Aside::plans`].
    Plans,
    /// [`crate::Board::churn`], without its days.
    Churn,
    /// [`crate::Detail::releases`].
    Releases,
    /// [`crate::Detail::retention`].
    Retention,
}

impl Block {
    /// Whether it is among the parts computed on demand (D-263).
    pub(crate) fn on_demand(self) -> bool {
        self.aside() || matches!(self, Self::Releases | Self::Retention)
    }

    /// Whether it is one of [`crate::Aside`] (#1318).
    pub(crate) fn aside(self) -> bool {
        matches!(self, Self::Lifecycle | Self::Plans)
    }
}

/// The blocks to compute.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Blocks<'a> {
    /// The board of a page.
    Every,
    /// These, and none of those that no KPI is read from.
    Only(&'a BTreeSet<Block>),
}

impl Blocks<'_> {
    /// Whether `block` is computed.
    pub(crate) fn has(self, block: Block) -> bool {
        match self {
            Self::Every => true,
            Self::Only(these) => these.contains(&block),
        }
    }

    /// Whether the blocks that no KPI is read from are computed.
    pub(crate) fn every(self) -> bool {
        matches!(self, Self::Every)
    }
}

/// What `read` gives when it is `wanted`; else nothing, and nothing is read.
pub(crate) async fn only<T: Default, E>(
    wanted: bool,
    read: impl Future<Output = std::result::Result<T, E>>,
) -> std::result::Result<T, E> {
    if wanted { read.await } else { Ok(T::default()) }
}
