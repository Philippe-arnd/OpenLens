//! What the first page of a feature shows (#1365): each part read on its
//! own, so that one that fails says so and leaves the others.

use axum::http::HeaderMap;
use openlens_engine::commands::{Command, actions, features};
use openlens_engine::feature_health::FeatureHealth;
use openlens_engine::feature_trend::{MAX_DAYS, Trend};
use openlens_engine::{Board, Filters};
use openlens_featuremap::FeatureMap;
use openlens_ui::{FeatureMeasure, FeatureOverview};

use crate::AppState;

/// The parts read; none for one that could not be.
pub(crate) struct First {
    bar: Board,
    trend: Option<Trend>,
    compared: bool,
    at_most: Option<i64>,
    health: Option<FeatureHealth>,
    waiting: Option<usize>,
}

/// The parts of the feature `key` of `project`, for the period of `f`.
pub(crate) async fn read(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    map: &FeatureMap,
    f: &Filters,
    key: &str,
) -> First {
    let caller = &crate::commands::caller(state, headers);
    let bar = async {
        crate::explore::filter_bar(state, project, f, Some(map))
            .await
            .unwrap_or_else(|err| {
                tracing::warn!(project, %err, "the lists of a filter bar were not read");
                Board::default()
            })
    };
    // The four numbers over the days of the period, at most what they read.
    let numbers = async {
        let days = openlens_engine::feature_trend::DAYS;
        let period = f
            .period(&state.query, project, days)
            .await
            .inspect_err(
                |err| tracing::warn!(project, %err, "the period of a feature was not read"),
            )
            .ok()?
            .at_most(MAX_DAYS);
        let input = features::TrendInput {
            project: project.to_owned(),
            key: key.to_owned(),
            environment: Some(f.environment.clone()),
            role: f.role.clone(),
            release: f.release.clone(),
            from: Some(period.from.clone()),
            to: Some(period.to.clone()),
        };
        let caller = openlens_engine::commands::Caller {
            tz: Some(f.tz.clone()),
            ..caller.clone()
        };
        let trend = features::Trend::run(state, &caller, input)
            .await
            .inspect_err(
                |err| tracing::warn!(project, %err, "the numbers of a feature were not read"),
            )
            .ok()?;
        Some((trend, period.compared(), period.at_most))
    };
    let health = async {
        let input = features::HealthInput {
            project: project.to_owned(),
            key: key.to_owned(),
            environment: Some(f.environment.clone()),
        };
        features::Health::run(state, caller, input)
            .await
            .inspect_err(
                |err| tracing::warn!(project, %err, "the health of a feature was not read"),
            )
            .ok()
    };
    let (bar, numbers, health) = tokio::join!(bar, numbers, health);
    let waiting = actions::waiting_on_features(&state.meta, project, map)
        .inspect_err(
            |err| tracing::warn!(project, %err, "the decisions on a feature were not read"),
        )
        .ok()
        .map(|all| all.get(key).copied().unwrap_or(0));
    let (trend, compared, at_most) = match numbers {
        Some((trend, compared, at_most)) => (Some(trend), compared, at_most),
        None => (None, false, None),
    };
    First {
        bar,
        trend,
        compared,
        at_most,
        health,
        waiting,
    }
}

impl First {
    /// The parts, with the chart of `shown` open.
    pub(crate) fn shown(&self, shown: FeatureMeasure) -> FeatureOverview<'_> {
        FeatureOverview {
            bar: &self.bar,
            shown,
            trend: self.trend.as_ref(),
            compared: self.compared,
            at_most: self.at_most,
            health: self.health.as_ref(),
            waiting: self.waiting,
        }
    }
}
