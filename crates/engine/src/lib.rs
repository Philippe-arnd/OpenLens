//! Commands shared by the dashboard, the CLI and the MCP server.
//!
//! Every user-visible number is computed here, once, from the KPI
//! definitions in `docs/kpis.md`. Front ends only render what these
//! commands return.
//!
//! Layer: L3 (see `docs/architecture.md`).

use chrono::{Duration, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::{QueryEngine, QueryError};
use serde::Serialize;
use serde_json::{Map, Value};

/// Account health, when the app sends `account` (#719, D-117).
pub mod accounts;
mod acquisition;
/// A flag's difference less what people already did before (#1100, D-245).
pub mod adjust;
/// The sessions browsing agents made, apart from people (#1094, D-233).
pub mod agent_visitors;
/// What becomes of the AI features' answers (#1101, D-221).
pub mod ai_outcomes;
/// The findings as pages show them (#1148, D-212).
pub mod analysed;
/// Comparisons that may be read at any time (#1095, D-243).
pub mod anytime;
mod app_text;
/// Who uses a project: solo (2 identified users at most) or normal (#1002, D-160).
pub mod audience;
mod board;
mod board_aside;
/// The board's server side: key actions and the 5xx share (#623).
pub mod board_backend;
mod board_blocks;
pub mod board_cost;
pub mod board_curves;
mod board_detail;
mod board_errors;
mod board_features;
mod board_filters;
mod board_kept;
mod board_movement;
mod board_people;
mod board_range;
mod board_rows;
mod board_sessions;
mod board_success;
mod board_types;
mod board_unread;
/// The board's newest release, compared (#614, #615, #1145).
pub mod board_verdict;
/// *Since your visit* on the board (#1060, D-168).
pub mod board_visit;
mod board_window;
/// The change brief: what a coding agent reads before it touches a
/// feature or a set of files (#1088, D-188).
pub mod brief;
pub mod candidates;
/// Capacity follows the host: one disk budget drives recordings a day (#606, D-088).
pub mod capacity;
/// The share of the pages served that a browser reported (#1099, D-241).
pub mod capture_coverage;
pub mod card_curves;
pub mod churn;
/// How much a share varies between people (#1095, D-243).
pub mod clusters;
/// The people a follow-up question asks: a cohort chosen by behaviour
/// (#1131, D-186).
pub mod cohorts;
pub mod commands;
/// Control charts for small and uneven samples (#1096, D-244).
pub mod control_chart;
pub mod delivery;
/// Outgoing dependencies per external host (#608, D-090).
pub mod dependencies;
pub mod deploys;
mod digest;
pub mod digest_week;
mod drift;
pub mod environments;
pub mod errors;
mod event_source;
mod events;
pub mod events_summary;
/// What the data allow to say, for an agent that concludes itself (#1095,
/// D-243).
pub mod evidence;
mod explore;
/// A feature's health in words (#1062, D-169).
pub mod feature_health;
mod feature_paths;
mod feature_signals;
/// One feature over a period, day by day (#1362).
pub mod feature_trend;
/// What users say: `$feedback` per rating and feature (#718, D-116).
pub mod feedback;
/// How each feedback theme's people behave against the feature's other
/// users (#1128, D-185).
pub mod feedback_behaviour;
/// Feedback themes: what the configured model grouped each feature's
/// texts into, while a project admin has it on (#1127, D-184).
pub mod feedback_themes;
mod filters;
/// Findings: the conclusions the agent and the owner record (#1144, D-209).
pub mod findings;
pub mod first_success;
pub mod flows;
pub mod forms;
/// The session digest's friction moments grouped across recorded
/// sessions (#961, D-155).
pub mod frictions;
pub mod goals;
pub mod handbook;
/// The impact of a change before its merge, and the guardrails its release
/// lists first (#1089, D-247).
pub mod impact;
pub mod inforce;
mod insights;
mod keylist;
mod latest_release;
/// The lifecycle: visitor → account → activated → paid → retained (#708, D-111).
pub mod lifecycle;
mod long;
/// Planned maintenance windows (#563, D-076).
pub mod maintenance;
mod mapdays;
pub mod maphealth;
pub mod mapsessions;
pub mod mapshape;
/// How people feel: the mood check's net score with its range (#1118, D-178).
pub mod mood_score;
/// The share of *Not great* answers as a KPI, a goal and a ticket measure
/// (#1124, D-187).
pub mod not_great;
pub mod outcomes;
pub mod owners;
mod page_period;
pub mod page_speed;
mod pages;
mod people;
pub mod people_list;
pub mod performance;
mod period;
mod person_days;
pub mod person_period;
pub mod person_story;
pub mod plans;
/// Whom a number of people counts, with anonymous users (#1234, D-322).
pub mod population;
/// The 95% range of a rate or a change, and careful rankings (#1097, D-240).
pub mod ranges;
pub mod reach;
pub mod reads;
/// The journeys people really take, as a spec for end-to-end tests
/// (#1093, D-248).
pub mod real_journeys;
pub mod recorded_page;
/// Recurring revenue from the app's subscriptions (#1102, D-251).
pub mod recurring;
pub mod relations;
/// The features each release touched, from its changed files and the map's
/// code paths (#576).
pub mod release_changes;
pub mod release_features;
/// The git host link, read side: commits, pull requests and notes per
/// release (#574, D-093).
pub mod release_git;
pub mod release_write;
pub mod releases;
pub mod replay_rate;
mod revenue;
/// The app's rhythm, learnt from the days people use it (#1098, D-226).
pub mod rhythm;
pub mod rollups;
pub mod routes;
pub mod rules;
/// Runtime health per release (#610, D-087).
pub mod runtime;
/// Searches with no result and help asked for (#1104, D-220).
pub mod searches;
/// One recorded session as a short list of moments (#961, D-154).
pub mod session_digest;
mod session_over;
pub mod shares;
mod sim;
pub mod slo;
mod spans;
pub mod stats;
/// What each feature costs against what it gives (#1082, D-176).
pub mod subtraction;
pub mod surveys;
mod task_value;
mod tasks;
pub mod teams;
pub mod tracking;
pub mod trend;
pub mod ttfb;
mod unavailable;
pub mod unhappy;
/// The shape of use: active days and growth accounting (#1105, D-227).
pub mod use_shape;
mod variants;
pub mod verdict;
/// The backend of a release's comparison, ready to show (#623).
pub mod verdict_backend;
mod verdict_read;
/// The board's Visitors block (#709, D-111).
pub mod visitors;
pub mod vital_parts;
pub mod vitals;
mod weeks;
mod whole;
pub use acquisition::{
    AcquisitionName, AcquisitionReport, AcquisitionRow, AcquisitionSteps,
    MAX_PAGES as MAX_LANDING_PAGES, SIGNED_IN_ANONYMOUSLY, Touch, acquisition, acquisition_report,
    never_linked,
};
pub use board::{board, board_reusing};
pub use board_aside::{Aside, WithAside, board_aside};
pub use board_cost::{Estimate, estimate};
pub use board_curves::{CurveDay, Curves, FeatureCurve};
pub use board_detail::{
    Detail, FullBoard, ReadAt, board_detail, paths_to_success, retention_cohorts,
};
pub use board_errors::{ErrorFact, TopError, TopErrors};
pub use board_features::{FeatureBefore, FeatureMoves, ShareChange};
pub use board_filters::filter_options;
pub use board_kept::PeriodBlocks;
pub use board_movement::Movement;
pub use board_types::*;
pub use board_unread::{BoardBlock, UnreadBeside, UnreadBlock, UnreadReason};
pub use board_window::{BoardWindow, Period, ReleaseMarker};
pub use churn::{ChurnLine, ChurnReport, QuietUser, churn, churned_sessions};
pub use digest::{
    Delta, Digest, DigestSection, MapChange, MapStatus, Measure, OpenAlert, PeopleDelta, Quote,
    RELEASE_LINES, Rollout, WEEKS_BACK, Week, digest, digest_markdown, digests_markdown,
    mark_map_changes, older_findings, quotes as digest_quotes, release_lines, release_week, short,
};
pub use errors::{
    ErrorGroup, FailedRequests, LINKED_MAX, LinkedSession, Origin, ReachSplit, error_groups,
    error_groups_of, failed_requests, mark_replays,
};
pub use event_source::*;
pub use events::*;
pub use explore::*;
pub use feature_paths::{FeaturePaths, RoleMatrix, feature_paths, feature_task_time, role_matrix};
pub use feature_signals::{FeatureRow, Signal};
pub use filters::*;
pub use flows::{Flow, FlowLink, FlowQuery, flows};
pub use inforce::{History, MapAt};
pub use insights::{CohortStats, FlagCohort, Funnel, FunnelStep, Journey, Readiness};
pub use latest_release::LatestRelease;
pub use long::{Long, new_release};
pub use mapdays::feature_relations;
pub use maphealth::{FeatureContext, MapHealth, feature_context, map_health, map_health_in};
pub use page_period::PagePeriod;
pub use pages::{
    At, ClickMap, DESKTOP_FROM, Element, Hotspot, MAP_CELLS, MAP_COLUMNS, MAP_ROW,
    MAX_PAGES as MAX_LISTED_PAGES, PageSort, PageStats, Reached, TABLET_FROM, Viewport,
    ViewportClicks, click_map, page_elements, pages, sessions_on_path,
};
pub use people::*;
pub use period::{Today, Window};
pub use reads::MapLive;
pub use relations::Relation;
pub use replay_rate::{ReplayRate, replay_rate};
pub use revenue::{Money, Revenue, revenue};
pub use task_value::TaskValue;
pub use tasks::{RetentionRow, RetentionTrend, TaskTime, Trend, retention_trend};
pub use variants::*;
pub use vital_parts::{Culprit, DeviceVital};
pub use vitals::{PageVital, VitalGuide, VitalReport, vitals, vitals_guide};

/// Engine errors.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// Query failed.
    #[error(transparent)]
    Query(#[from] QueryError),
    /// A filter value is not acceptable.
    #[error("invalid filter: {0}")]
    InvalidFilter(&'static str),
    /// Blocks of a board that something had to be decided from (#1206).
    #[error("part of the numbers could not be read now: {0}")]
    Unread(String),
}

/// Result alias.
pub type Result<T> = std::result::Result<T, EngineError>;

fn int(row: &Map<String, Value>, k: &str) -> i64 {
    row.get(k).and_then(Value::as_i64).unwrap_or(0)
}
fn float(row: &Map<String, Value>, k: &str) -> f64 {
    row.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}
fn text(row: &Map<String, Value>, k: &str) -> Option<String> {
    row.get(k).and_then(Value::as_str).map(str::to_owned)
}
/// `s`, the body of a JSON string cut out of `properties`, with its escapes
/// undone; as it is when it is not one.
fn unescaped(s: String) -> String {
    serde_json::from_str(&format!("\"{s}\"")).unwrap_or(s)
}

use vitals::rating;
