//! MCP profiles (#716, D-115): which tools `openlens-cli mcp` serves.
//!
//! The product profile (the default) holds the method's tools: wiring,
//! the feature map, the KPIs, releases and their verdict. The operations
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
    /// The product tools: wiring, map, KPIs, releases and their verdict.
    Product,
    /// The operations tools: uptime, status page, announcements,
    /// maintenance, jobs, availability, capacity, API tokens.
    Ops,
    /// Every tool.
    All,
}

/// The product profile's tools. The release verdict and its inputs
/// (`release_report`, `releases`, `routes`, `runtime`, `delivery`,
/// `record_release`, `rotate_deploy_hook`) are the method's Control step.
pub(crate) const PRODUCT_TOOLS: &[&str] = &[
    "accounts",
    "acquisition",
    "list_approvals",
    "request_approval",
    "audience",
    "board",
    "run_board_job",
    "churn",
    "create_ticket",
    "delete_goal",
    "delete_objective",
    "delivery",
    "rotate_deploy_hook",
    "digest",
    "manage_environments",
    "errors",
    "feature_context",
    "lint_feature_map",
    "push_feature_map",
    "feature_relations",
    "feedback",
    "set_flag",
    "update_flag",
    "flags",
    "flows",
    "forms",
    "goals",
    "guide",
    "init",
    "insights",
    "kpi_report",
    "lifecycle",
    "live",
    "create_login_link",
    "map_health",
    "map_overview",
    "next_actions",
    "portfolio",
    "projects",
    "propose_action",
    "record_release",
    "release_report",
    "releases",
    "routes",
    "runtime",
    "set_feature",
    "set_goal",
    "set_objective",
    "set_timezone",
    "sql",
    "stale_flags",
    "suggest_map_changes",
    "suggested_features",
    "set_survey",
    "surveys",
    "set_ticket_target",
    "tickets",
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
    "post_announcement_update",
    "announcements",
    "availability",
    "set_availability_target",
    "capacity",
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

/// Tool names before #689, with the tool's name now. Every tool that
/// changes something is named verb first (`set_flag`, not `flag_set`);
/// a tool that only reads is named by what it returns (`flags`). A former
/// name still runs its tool, and `tools/list` shows only the new name,
/// its description saying the old one is deprecated. Removed in
/// [`RENAMED_UNTIL`].
pub(crate) const RENAMED: &[(&str, &str)] = &[
    ("alert_set", "set_alerts"),
    ("announcement_close", "close_announcement"),
    ("announcement_delete", "delete_announcement"),
    ("announcement_edit", "edit_announcement"),
    ("announcement_send", "set_announcement_sending"),
    ("announcement_update", "post_announcement_update"),
    ("approval_list", "list_approvals"),
    ("approval_request", "request_approval"),
    ("availability_target", "set_availability_target"),
    ("board_job", "run_board_job"),
    ("deploy_hook", "rotate_deploy_hook"),
    ("environments", "manage_environments"),
    ("feature_map_lint", "lint_feature_map"),
    ("feature_map_push", "push_feature_map"),
    ("flag_set", "set_flag"),
    ("flag_update", "update_flag"),
    ("instance_status_page_set", "set_instance_status_page"),
    ("job_set", "set_jobs"),
    ("login_link", "create_login_link"),
    ("maintenance_set", "set_maintenance"),
    ("onboarding_note", "post_onboarding_note"),
    ("status_page_set", "set_status_page"),
    ("survey_set", "set_survey"),
    ("ticket_target", "set_ticket_target"),
    ("token_create", "create_token"),
    ("token_owner", "set_token_owner"),
    ("token_revoke", "revoke_token"),
    ("winback_flag", "create_winback_flag"),
];

/// The version that drops the names of [`RENAMED`], one minor version
/// after they were renamed.
pub(crate) const RENAMED_UNTIL: &str = "0.13.0";

/// The tool a former name became, when `name` is one.
pub(crate) fn current(name: &str) -> Option<&'static str> {
    RENAMED
        .iter()
        .find(|(old, _)| *old == name)
        .map(|(_, new)| *new)
}

/// What `tools/list` adds to `tool`'s description when it has a former
/// name.
pub(crate) fn former_name(tool: &str) -> Option<String> {
    let (old, _) = RENAMED.iter().find(|(_, new)| *new == tool)?;
    Some(format!(
        "Formerly `{old}`: that name still works until {RENAMED_UNTIL} but is deprecated."
    ))
}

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
