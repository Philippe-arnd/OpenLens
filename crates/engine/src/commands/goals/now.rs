//! The value now of a few KPIs, read from the only blocks they need (#1227,
//! D-311): the hourly pass has a handful of goals to follow, not a page to
//! draw.
//!
//! The blocks are the board's own, read with its queries, and the weeks are
//! read for the KPIs that these leave without a value, as `evaluate` falls
//! back to them. So a KPI has the value that the Goals page shows. What was
//! read stays in this file: a block that was not looks like one without
//! data, so [`Now`] answers the KPIs it was asked for and no other.

use std::collections::{BTreeMap, BTreeSet};

use openlens_featuremap::FeatureMap;

use super::{Error, Host};
use crate::board::board_of;
use crate::board_aside::aside_of;
use crate::board_blocks::{Block, Blocks};
use crate::board_detail::releases_table;
use crate::commands::subscriptions;
use crate::goals::{self, Behind, Weekly, WeeklyPart};
use crate::ranges::Range;
use crate::{Aside, Board, Detail, EngineError, Filters, FullBoard, Long, retention_cohorts};

/// The KPIs asked for, and what they are read from.
pub(super) struct Now {
    board: FullBoard,
    weekly: Weekly,
    kpis: BTreeSet<String>,
    /// Why the weeks could not be read, when one of the KPIs needs them.
    pub(super) unread: Option<String>,
}

impl Now {
    /// The value of `kpi` now; none for a KPI without a value, or one that
    /// was not asked for.
    pub(super) fn value(&self, kpi: &str) -> Option<f64> {
        if !self.kpis.contains(kpi) {
            return None;
        }
        goals::kpi_values_with(&self.board, &self.weekly, kpi).0
    }

    /// What that value is made from; nothing known for the same ones.
    pub(super) fn behind(&self, kpi: &str) -> Behind {
        if !self.kpis.contains(kpi) {
            return Behind::default();
        }
        goals::behind(&self.board, &self.weekly, kpi)
    }

    /// The error rate of each release, oldest first: what a target on it is
    /// suggested from. Empty unless [`read`] was told to.
    pub(super) fn error_rates(&self) -> Vec<(String, f64)> {
        goals::kpi_values(&self.board, SUGGESTED).1
    }
}

/// The KPI of the target that the home page suggests to a project without a
/// goal: the first one, which every board has.
pub(super) const SUGGESTED: &str = "error_rate";

/// The block that `kpi` is read from; none for one read by week only.
fn block_of(kpi: &str) -> Option<Block> {
    Some(match kpi {
        "error_rate" | "bounce_rate" | "avg_secs" | "task_completion" => Block::Sessions,
        "tasks_per_session" => Block::Releases,
        "dau" | "mau" | "stickiness" => Block::Users,
        "lcp_p75" | "inp_p75" | "cls_p75" => Block::Vitals,
        "signup_rate" => Block::Lifecycle,
        "paid_conversion" => Block::Plans,
        "weekly_retention" => Block::Retention,
        "churn" => Block::Churn,
        k if k.starts_with("success:") => Block::Features,
        _ => return None,
    })
}

/// The weeks that `kpi` is read from when its block gives no value.
fn part_of(kpi: &str) -> Option<WeeklyPart> {
    Some(match kpi {
        "lcp_p75" | "inp_p75" | "cls_p75" => WeeklyPart::Vitals,
        "revenue" => WeeklyPart::Revenue,
        "performance" => WeeklyPart::Performance,
        "active_people" => WeeklyPart::Active,
        k if k.starts_with("success:") => WeeklyPart::Success,
        k if k.starts_with("feature_adoption:") => WeeklyPart::Adoption,
        k if crate::not_great::is_kpi(k) => WeeklyPart::NotGreat,
        _ => return None,
    })
}

/// The value now of each of `kpis`, with its 95% range when it has one, for
/// what is shipped (D-386).
///
/// # Errors
/// [`Error::Unavailable`] when a number that one of them needs cannot be
/// read.
pub(crate) async fn values<H: Host>(
    host: &H,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    kpis: BTreeSet<String>,
) -> Result<BTreeMap<String, (Option<f64>, Option<Range>)>, Error> {
    let now = read(host, project, map, kpis, false).await?;
    if let Some(why) = &now.unread {
        return Err(Error::Unavailable(why.clone()));
    }
    let of = |k: &String| (now.value(k), now.behind(k).spread.range());
    Ok(now.kpis.iter().map(|k| (k.clone(), of(k))).collect())
}

/// Read `kpis` for `project`, over production and the days of UTC. With
/// `suggest`, the error rate of the releases too.
///
/// # Errors
/// [`Error::Unavailable`] when a block that one of them needs cannot be
/// read: then nothing is decided from the others either (D-269).
pub(super) async fn read<H: Host>(
    host: &H,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    mut kpis: BTreeSet<String>,
    suggest: bool,
) -> Result<Now, Error> {
    let unavailable = |e: EngineError| Error::Unavailable(e.to_string());
    if suggest {
        kpis.insert(SUGGESTED.to_owned());
    }
    let mut blocks: BTreeSet<Block> = kpis.iter().filter_map(|k| block_of(k)).collect();
    if suggest {
        blocks.insert(Block::Releases);
    }
    let f = Filters::default();
    // As patient as the board that the pages read (D-267).
    let q = host.query().patient();
    let long = Long::of(&q, project, &f, map.map(|(_, v)| v)).await;
    let only = Blocks::Only(&blocks);
    let home = if blocks.iter().any(|b| !b.on_demand()) {
        let read = Box::pin(board_of(&q, project, &f, map, None, &long, only)).await;
        read.and_then(|b| b.all_read().map(|()| b))
            .map_err(unavailable)?
    } else {
        Board::default()
    };
    let aside = if blocks.iter().any(|b| b.aside()) {
        let read = Box::pin(aside_of(&q, project, &f, map, &home, &long, only)).await;
        read.and_then(|a| a.all_read().map(|()| a))
            .map_err(unavailable)?
    } else {
        Aside::default()
    };
    let mut detail = Detail::default();
    if blocks.contains(&Block::Releases) {
        detail.releases = Box::pin(releases_table(&q, project, &f, map))
            .await
            .map_err(unavailable)?;
    }
    if blocks.contains(&Block::Retention) {
        detail.retention = Box::pin(retention_cohorts(&q, project, &f, map))
            .await
            .map_err(unavailable)?;
    }
    let board = FullBoard {
        home,
        aside,
        detail,
    };
    let parts: BTreeSet<WeeklyPart> = kpis
        .iter()
        .filter(|k| goals::kpi_values(&board, k).0.is_none())
        .filter_map(|k| part_of(k))
        .collect();
    let (m, mut weekly, mut unread) = (map.map(|(m, _)| m), Weekly::default(), None);
    if !parts.is_empty() {
        let parts: Vec<WeeklyPart> = parts.into_iter().collect();
        match Box::pin(goals::weekly_of(&q, project, m, &f, &parts)).await {
            Ok(w) => weekly = w,
            Err(e) => unread = Some(e.to_string()),
        }
    }
    // Recorded by the app's server, not read from the events (#1102).
    if kpis.contains("recurring_revenue") {
        weekly = subscriptions::with_recurring(host, project, m, &f, weekly);
    }
    Ok(Now {
        board,
        weekly,
        kpis,
        unread,
    })
}
