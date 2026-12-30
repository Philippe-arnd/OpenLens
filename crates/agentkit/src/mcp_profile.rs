//! MCP profiles (#716, D-115): which tools `openlens-cli mcp` serves.
//!
//! The product profile (the default) holds the method's tools: wiring,
//! the feature map, the KPIs, releases and their findings. The operations
//! profile holds running the app: uptime, the status page,
//! announcements, maintenance, job check-ins, availability, capacity and
//! the API tokens (#807).
//! `all` serves both. Every tool is in exactly one of the two lists below,
//! or in `EVERY_PROFILE` (the entry point, served by all three, #779),
//! which the parity test (`mcp_parity.rs`) checks; a tool in none is
//! served by no profile.

/// The set of tools one MCP server serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Profile {
    /// The product tools: wiring, map, KPIs, releases and their findings.
    Product,
    /// The operations tools: uptime, status page, announcements,
    /// maintenance, jobs, availability, capacity, API tokens.
    Ops,
    /// Every tool.
    All,
}

/// The product profile's tools. The release comparison and its inputs
/// (`release_report`, `releases`, `routes`, `runtime`, `delivery`,
/// `record_release`, `rotate_deploy_hook`) are the method's Control step.
pub(crate) const PRODUCT_TOOLS: &[&str] = &[
    "accounts",
    "acquisition",
    // The agent that wires an app also sets its rules (D-201).
    "alert_rules",
    "set_alert_rule",
    "standing_orders",
    "list_approvals",
    "request_approval",
    "agent_visitors",
    "arrivals",
    "audience",
    "board",
    "run_board_job",
    "arm_release",
    "change_brief",
    "change_impact",
    "churn",
    "set_churn_window",
    "delete_goal",
    "delete_objective",
    "delivery",
    "rotate_deploy_hook",
    "digest",
    "set_digest_email",
    "manage_environments",
    "errors",
    "evidence_compare",
    "evidence_chart",
    "evidence_budget",
    "feature_context",
    "feature_health",
    "feature_trend",
    "findings",
    "record_finding",
    "close_finding",
    "handbook",
    "lint_feature_map",
    "push_feature_map",
    "feature_relations",
    "feedback",
    "searches",
    "ai_outcomes",
    "set_flag",
    "update_flag",
    "flags",
    "flows",
    "forms",
    "frictions",
    "goals",
    "update_goal",
    "guide",
    "init",
    "insights",
    "kpi_report",
    "learnings",
    "action_history",
    "lifecycle",
    "live",
    "create_login_link",
    "map_health",
    "measure_ticket",
    "map_overview",
    "next_actions",
    "pages",
    "portfolio",
    "projects",
    "propose_action",
    "real_journeys",
    "record_feedback",
    "record_release",
    "record_ticket",
    "recurring_revenue",
    "release_report",
    "releases",
    "rhythm",
    "routes",
    "runtime",
    "replays",
    "flag_effects",
    "events_summary",
    "session_digest",
    "set_feature",
    "set_goal",
    "set_objective",
    "sql",
    "stale_flags",
    "subtraction_review",
    "mood",
    "suggest_map_changes",
    "suggested_features",
    "set_survey",
    "surveys",
    "set_ticket_target",
    "ticket_draft",
    "tickets",
    "use_shape",
    "people",
    "user_timeline",
    "verify",
    "vitals",
    "create_winback_flag",
];

/// Tools every profile serves: the entry point (#779) and the agent's
/// status line on Setup progress (#805).
pub(crate) const EVERY_PROFILE: &[&str] = &["onboarding", "post_onboarding_note"];

/// The operations profile's tools. Their scope is frozen (fixes only)
/// until the product batches land (D-115).
pub(crate) const OPS_TOOLS: &[&str] = &[
    "set_alerts",
    "alerts",
    "announce",
    "close_announcement",
    "delete_announcement",
    "edit_announcement",
    "set_announcement_sending",
    "post_announcement_note",
    "announcements",
    "availability",
    "set_availability_target",
    "capacity",
    "audit_log",
    "s3_storage",
    "delete_s3_leftovers",
    "bring_back_cold_days",
    "check_in",
    "incidents",
    "instance_status_page",
    "set_instance_status_page",
    "set_jobs",
    "jobs",
    "maintenance",
    "set_maintenance",
    "status",
    "status_page",
    "set_status_page",
    "create_token",
    "set_token_owner",
    "revoke_token",
    "tokens",
    "uptime_days",
];

impl Profile {
    /// The name given to `--profile`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Product => "product",
            Self::Ops => "ops",
            Self::All => "all",
        }
    }

    /// Whether this profile serves `tool`.
    pub(crate) fn serves(self, tool: &str) -> bool {
        EVERY_PROFILE.contains(&tool)
            || match self {
                Self::Product => PRODUCT_TOOLS.contains(&tool),
                Self::Ops => OPS_TOOLS.contains(&tool),
                Self::All => PRODUCT_TOOLS.contains(&tool) || OPS_TOOLS.contains(&tool),
            }
    }

    /// Why this profile refuses `tool`, naming the profile that has it, or
    /// `None` when no profile has it (an unknown tool).
    pub(crate) fn refusal(self, tool: &str) -> Option<String> {
        let home = [Self::Product, Self::Ops]
            .into_iter()
            .find(|p| p.serves(tool))?;
        Some(format!(
            "`{tool}` is in the {home} profile, and this server runs the {this} profile: \
             start `openlens-cli mcp --profile {home}` (or `--profile all`) to use it",
            home = home.name(),
            this = self.name(),
        ))
    }
}
