//! MCP parity (#509, D-058): every engine command is an MCP tool, or is
//! listed below as not one yet. A new command without a tool, a new tool
//! without a command, or a stale entry in these lists fails the test, so
//! "anything you can do in the UI, an agent can do through MCP" (rule 10)
//! is checked rather than hoped for. It also checks the profiles (#716,
//! D-115): every tool is in exactly one of the product and operations
//! profiles, and `all` serves their union.

use openlens_engine::commands::REGISTRY;
use openlens_mcp::Tools;
use serde_json::json;

use crate::mcp::OpenLensTools;
use crate::mcp_profile::{EVERY_PROFILE, OPS_TOOLS, PRODUCT_TOOLS, Profile};

fn served(profile: Profile) -> Vec<&'static str> {
    let dir = tempfile::tempdir().unwrap();
    let client = crate::Offline;
    let tools = OpenLensTools::new(client, dir.path(), dir.path(), profile).unwrap();
    tools.list().iter().map(|t| t.name).collect()
}

/// The tool that runs each command (names differ: commands are
/// `area.verb`, tools are what an agent asks for). One tool may run
/// several commands.
const TOOL_OF: &[(&str, &str)] = &[
    ("goals.list", "goals"),
    ("goals.set", "set_goal"),
    ("goals.change", "update_goal"),
    ("releases.list", "releases"),
    ("releases.report", "release_report"),
    // `release_report` carries the release's notes (#574).
    ("releases.notes", "release_report"),
    ("releases.delivery", "delivery"),
    ("routes.list", "routes"),
    ("dependencies.list", "routes"),
    ("runtime.list", "runtime"),
    ("capacity.get", "capacity"),
    // The S3 destination (#1227).
    ("storage.get", "s3_storage"),
    ("storage.delete_leftovers", "delete_s3_leftovers"),
    ("audit.list", "audit_log"),
    ("storage.bring_back", "bring_back_cold_days"),
    // The portfolio across projects (#717).
    ("portfolio.get", "portfolio"),
    // Get started, for agents (#779).
    ("setup.status", "onboarding"),
    // What the agent did on a project, and its status lines (#805).
    ("setup.activity", "onboarding"),
    ("setup.note", "post_onboarding_note"),
    ("setup.arrivals", "arrivals"),
    ("tickets.list", "tickets"),
    ("tickets.draft", "ticket_draft"),
    // OpenLens files no issue (D-166): the agent records the one it filed.
    ("tickets.record", "record_ticket"),
    // Before and after, on request (#1146).
    ("tickets.measure", "measure_ticket"),
    // What someone heard, recorded by the agent (#1130).
    ("feedback.record", "record_feedback"),
    ("deploys.rotate_hook", "rotate_deploy_hook"),
    // #525: the tools of `mcp_commands.rs`, and the existing tools whose
    // REST route runs the command.
    ("goals.delete", "delete_goal"),
    ("goals.set_objective", "set_objective"),
    ("goals.delete_objective", "delete_objective"),
    ("alerts.status", "status"),
    ("alerts.uptime", "alerts"),
    ("alerts.settings", "alerts"),
    ("alerts.set", "set_alerts"),
    // Alert rules (#1139).
    ("rules.list", "alert_rules"),
    ("rules.history", "alert_rules"),
    ("rules.set", "set_alert_rule"),
    ("rules.pause", "set_alert_rule"),
    ("rules.remove", "set_alert_rule"),
    ("rules.restore", "set_alert_rule"),
    // Standing orders (#1090): read here, proposed with `request_approval`.
    ("orders.list", "standing_orders"),
    ("rules.drafts", "alert_rules"),
    ("rules.replay", "alert_rules"),
    ("rules.dismiss", "set_alert_rule"),
    // The owner wants no rule (#1142).
    ("rules.decline", "set_alert_rule"),
    // Product memory (#1092).
    ("learnings.list", "learnings"),
    ("alerts.test", "set_alerts"),
    // Alert channels (#800): listed by `alerts`, changed by `set_alerts`.
    ("alert_channels.list", "alerts"),
    ("alert_channels.add", "set_alerts"),
    ("alert_channels.update", "set_alerts"),
    ("alert_channels.remove", "set_alerts"),
    ("alert_channels.test", "set_alerts"),
    ("alert_channels.inherit", "set_alerts"),
    ("tickets.target", "set_ticket_target"),
    // Findings (#1144, D-209): `record_finding` with an id revises.
    ("findings.list", "findings"),
    ("findings.record", "record_finding"),
    ("findings.revise", "record_finding"),
    ("findings.close", "close_finding"),
    // Next actions (#715, D-114).
    ("actions.next", "next_actions"),
    ("actions.curve", "next_actions"),
    ("actions.history", "action_history"),
    ("actions.propose", "propose_action"),
    ("flags.list", "flags"),
    ("flags.update", "update_flag"),
    ("flags.effects", "flag_effects"),
    ("events.summary", "events_summary"),
    ("surveys.list", "surveys"),
    ("explore.person", "user_timeline"),
    ("explore.breakdown", "kpi_report"),
    // The trimmed reads the agent tools return (#690).
    ("featuremap.overview", "map_overview"),
    ("featuremap.suggestions", "suggest_map_changes"),
    ("featuremap.relations", "feature_relations"),
    ("board.insights", "insights"),
    ("board.kpi_report", "kpi_report"),
    ("explore.acquisition", "acquisition"),
    ("explore.lifecycle", "lifecycle"),
    ("explore.forms", "forms"),
    ("explore.churn", "churn"),
    ("explore.flag_audiences", "churn"),
    ("explore.make_audience", "create_winback_flag"),
    ("explore.vitals", "vitals"),
    ("explore.audience", "audience"),
    // The sessions browsing agents made (#1094).
    ("visitors.agents", "agent_visitors"),
    ("explore.flows", "flows"),
    ("explore.live", "live"),
    // `GET /api/projects/{id}/board` runs it for a date range or a past
    // release before reading the board.
    ("board.estimate", "board"),
    ("releases.record", "record_release"),
    // Uptime history (#559).
    ("uptime.days", "uptime_days"),
    ("uptime.incidents", "incidents"),
    // Availability windows and the SLO (#560).
    ("uptime.report", "availability"),
    ("uptime.set_target", "set_availability_target"),
    // Planned maintenance (#563).
    ("maintenance.list", "maintenance"),
    ("maintenance.schedule", "set_maintenance"),
    ("maintenance.extend", "set_maintenance"),
    ("maintenance.end_now", "set_maintenance"),
    ("maintenance.cancel", "set_maintenance"),
    // Status announcements (#562).
    ("announcements.list", "announcements"),
    ("announcements.create", "announce"),
    ("announcements.add_update", "post_announcement_note"),
    ("announcements.update", "edit_announcement"),
    ("announcements.close", "close_announcement"),
    ("announcements.delete", "delete_announcement"),
    ("announcements.send", "set_announcement_sending"),
    // The mood check (#1083, D-177): read here; `mood.set` is filed with
    // `request_approval` (below).
    ("mood.get", "mood"),
    // The public status page (#561).
    ("status_page.get", "status_page"),
    ("status_page.set", "set_status_page"),
    ("status_page.public", "status_page"),
    // The instance status page (#803).
    ("instance_status_page.get", "instance_status_page"),
    ("instance_status_page.set", "set_instance_status_page"),
    ("instance_status_page.public", "instance_status_page"),
    // Job check-ins (#609).
    ("jobs.list", "jobs"),
    ("jobs.check_in", "check_in"),
    ("jobs.remove", "set_jobs"),
    ("jobs.set_availability", "set_jobs"),
    // What users say (#718).
    ("feedback.list", "feedback"),
    // Searches with no result and help asked for (#1104).
    ("searches.list", "searches"),
    // What becomes of the AI features' answers (#1101).
    ("ai.outcomes", "ai_outcomes"),
    // Account health (#719).
    ("accounts.list", "accounts"),
    ("errors.list", "errors"),
    // Recurring revenue (#1102).
    ("subscriptions.report", "recurring_revenue"),
    // API tokens and their owners (#807, D-127).
    ("tokens.list", "tokens"),
    ("tokens.create", "create_token"),
    ("tokens.assign", "set_token_owner"),
    ("tokens.revoke", "revoke_token"),
    // Approval requests (#804, D-130).
    ("approvals.request", "request_approval"),
    ("approvals.list", "list_approvals"),
    // Pages and their heatmap (#961).
    ("pages.list", "pages"),
    ("pages.click_map", "pages"),
    // The recorded sessions with their moments (#1388).
    ("replays.list", "replays"),
    // One recorded session as moments (#961).
    ("replays.digest", "session_digest"),
    // Frictions across recorded sessions (#961).
    ("frictions.list", "frictions"),
    // A feature's health in words (#1062).
    ("features.health", "feature_health"),
    // A feature day by day (#1362).
    ("features.trend", "feature_trend"),
    // The product handbook (#1081).
    ("features.handbook", "handbook"),
    // The subtraction review (#1082).
    ("features.subtraction", "subtraction_review"),
    // The change brief (#1088).
    ("features.brief", "change_brief"),
    // One value of the map (D-420).
    ("features.set_churn_window", "set_churn_window"),
    // What the data allow to say (#1095).
    ("evidence.compare", "evidence_compare"),
    ("evidence.chart", "evidence_chart"),
    ("evidence.budget", "evidence_budget"),
    // The app's rhythm (#1098).
    ("use.rhythm", "rhythm"),
    // The shape of use (#1105).
    ("use.shape", "use_shape"),
    // The people of a period.
    ("people.list", "people"),
    // The impact of a change (#1089).
    ("releases.impact", "change_impact"),
    ("releases.arm", "arm_release"),
    // The weekly digest by email, for the token's person (#1446).
    ("digest.subscribe", "set_digest_email"),
    ("digest.unsubscribe", "set_digest_email"),
    // The journeys people really take (#1093).
    ("journeys.export", "real_journeys"),
];

/// Commands deliberately without an MCP tool, each with its reason.
const PENDING: &[&str] = &[
    // Run by the deploy hook (`/hooks/deploy/<secret>`), which a platform
    // calls, not an agent.
    "deploys.record",
    // Revenue is written by the app's own server, from its billing
    // webhooks with its own token (#1102, D-251): an agent wires that call
    // (docs/agents/wire.md), it does not write amounts itself.
    "subscriptions.record",
    // Ask's own lookups, in Ask's fixed filters (D-057). Agents get the same
    // data from `board`/`insights`, `feature_context`, `errors`, `vitals`,
    // `goals` and `sql`, whose routes run other code; the clicks of a page
    // from `pages` and `frictions`, the feedback from `feedback`.
    "ask.board",
    "ask.feature",
    "ask.errors",
    "ask.vitals",
    "ask.goals",
    "ask.sql",
    "ask.trend",
    "ask.page",
    "ask.feedback",
    // The SQL page's query. The `sql` tool runs the same query through
    // `POST /api/projects/{id}/sql`, which answers a busy engine with a 503
    // and `Retry-After` where the command only has an error text.
    "explore.sql",
    // The sidebar's Go to… field (#541): navigation for people in the
    // dashboard. Agents name features and people by key in every tool.
    "goto.lookup",
    // A person's decisions on a next action (#715, D-114): an agent
    // proposes (`propose_action`), an admin approves or dismisses it on
    // the Next actions page.
    "actions.approve",
    // Asked on the same page (#1091): the agent reads it in `next_actions`
    // and answers with `propose_action`.
    "actions.ask_more",
    "actions.dismiss",
    // The person takes back their own decision (D-382): no agent does.
    "actions.undo",
    // The prediction of a person (#1325): an agent gives its own with
    // `propose_action` and `record_ticket`.
    "actions.predict",
    // A person approves or declines a request on the project's Setup
    // progress page (#804, D-130): no agent decides.
    "approvals.decide",
    // The repair of an admin of every project (#1227, D-327): the first
    // gives stored contents as they are, the second empties a document.
    // The API does it with their token; no agent decides.
    "documents.unreadable",
    "documents.reset",
    // The mood check changes what the app's users see (#1083, D-177): an
    // agent files it with `request_approval`, a person approves it.
    "mood.set",
    // What OpenLens may do alone (#1090, D-234): only an admin signed in
    // to the dashboard switches an order on, stops it or undoes a run.
    "orders.set",
    "orders.revoke",
    "orders.undo",
    // Erases what a project collected, with no undo (#1412, D-424): a person
    // does it with the API or the command line. No agent does.
    "projects.erase_data",
];

/// Tools that are not engine commands yet: their logic still sits behind
/// the REST API (or in the CLI, for the files an agent reads). `sql` is
/// the raw read-only SQL, an escape hatch rather than an action.
const NOT_COMMANDS: &[&str] = &[
    "guide",
    "projects",
    "init",
    "lint_feature_map",
    "push_feature_map",
    "map_health",
    "feature_context",
    "manage_environments",
    "verify",
    "digest",
    "run_board_job",
    "sql",
    "set_flag",
    "set_survey",
    "create_login_link",
    // The agent kit (#524, D-069): map health's findings as entries, one
    // entry pushed through the feature-map route, flags judged from the
    // flags route and SQL.
    "suggested_features",
    "set_feature",
    "stale_flags",
];

#[test]
fn every_command_is_a_tool_or_pending_and_every_tool_is_accounted_for() {
    let commands: Vec<&str> = REGISTRY.iter().map(|s| s.name).collect();
    let tools = served(Profile::All);
    for c in &commands {
        let mapped = TOOL_OF.iter().any(|(m, _)| m == c);
        let pending = PENDING.contains(c);
        assert!(
            mapped != pending,
            "command `{c}`: give it an MCP tool and add it to TOOL_OF, or list it in PENDING (not both)"
        );
    }
    for (c, t) in TOOL_OF {
        assert!(
            commands.contains(c),
            "TOOL_OF names `{c}`, which is not a command"
        );
        assert!(
            tools.contains(t),
            "TOOL_OF maps `{c}` to `{t}`, which is not a tool"
        );
    }
    for c in PENDING {
        assert!(
            commands.contains(c),
            "PENDING names `{c}`, which is not a command"
        );
    }
    for t in &tools {
        let runs = TOOL_OF.iter().any(|(_, m)| m == t);
        let not_command = NOT_COMMANDS.contains(t);
        assert!(
            runs != not_command,
            "tool `{t}`: map the command it runs in TOOL_OF, or list it in NOT_COMMANDS (not both)"
        );
    }
    for t in NOT_COMMANDS {
        assert!(
            tools.contains(t),
            "NOT_COMMANDS names `{t}`, which is not a tool"
        );
    }
}

#[test]
fn every_tool_is_in_exactly_one_profile_and_all_serves_both() {
    let all = served(Profile::All);
    let product = served(Profile::Product);
    let ops = served(Profile::Ops);
    for t in &all {
        let in_product = PRODUCT_TOOLS.contains(t);
        let in_ops = OPS_TOOLS.contains(t);
        if EVERY_PROFILE.contains(t) {
            // The entry point (#779): in no list, served by every profile.
            assert!(
                !in_product && !in_ops && product.contains(t) && ops.contains(t),
                "tool `{t}` is served by every profile: keep it out of PRODUCT_TOOLS and OPS_TOOLS"
            );
            continue;
        }
        assert!(
            in_product != in_ops,
            "tool `{t}`: list it in exactly one of PRODUCT_TOOLS and OPS_TOOLS (mcp_profile.rs)"
        );
        assert!(
            product.contains(t) != ops.contains(t),
            "tool `{t}` must be served by exactly one of the product and ops profiles"
        );
    }
    for t in PRODUCT_TOOLS.iter().chain(OPS_TOOLS).chain(EVERY_PROFILE) {
        assert!(
            all.contains(t),
            "the profiles name `{t}`, which is not a tool"
        );
    }
    assert!(
        product.len() + ops.len() - EVERY_PROFILE.len() == all.len(),
        "`all` serves the union of the two profiles and nothing else"
    );
    // The commands an agent reaches over MCP are each in one profile.
    for (c, t) in TOOL_OF {
        assert!(
            product.contains(t) || ops.contains(t),
            "command `{c}` runs through `{t}`, which no profile serves"
        );
    }
}

#[test]
fn a_tool_of_another_profile_is_refused_with_the_profile_that_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let client = crate::Offline;
    let product = OpenLensTools::new(client, dir.path(), dir.path(), Profile::Product).unwrap();
    let (Some(ops_tool), Some(product_tool)) = (OPS_TOOLS.first(), PRODUCT_TOOLS.first()) else {
        panic!("both profiles hold tools");
    };
    let req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": ops_tool, "arguments": {}}});
    let reply = openlens_mcp::handle(&product, "openlens", "0", &req).unwrap();
    let message = reply["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("--profile ops"),
        "the refusal names the ops profile: {message}"
    );
    // The same tool called directly is refused too, before any request.
    let err = product.call(ops_tool, &json!({})).unwrap_err();
    assert!(err.contains("--profile ops"), "{err}");
    // An unknown tool stays unknown.
    let req = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "no_such_tool", "arguments": {}}});
    let reply = openlens_mcp::handle(&product, "openlens", "0", &req).unwrap();
    let message = reply["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("unknown tool"), "{message}");
    assert!(
        !served(Profile::Ops).contains(product_tool),
        "the ops profile does not serve product tools"
    );
}

/// D-208: a tool renamed or removed must not leave its reading note
/// behind, which would then be sent with nothing.
#[test]
fn every_reading_note_belongs_to_a_tool() {
    let tools = served(Profile::All);
    for (name, _) in crate::mcp_reading::NOTES {
        assert!(tools.contains(name), "`{name}` has a note but is no tool");
        // Only the first note of a tool is sent.
        let notes = crate::mcp_reading::NOTES.iter().filter(|(n, _)| n == name);
        assert_eq!(notes.count(), 1, "`{name}` has two notes");
    }
}

/// D-322: an agent that counts people in SQL counts them as the tools do.
#[test]
fn a_count_of_people_in_sql_comes_with_the_ids_that_last_a_day() {
    let note = crate::mcp_reading::note("sql").unwrap();
    assert!(note.contains("`cku_`") && note.contains("per `date`"));
}

/// `tools/list` as an agent reads it.
fn listed_tools() -> Vec<serde_json::Value> {
    let dir = tempfile::tempdir().unwrap();
    let client = crate::Offline;
    let tools = OpenLensTools::new(client, dir.path(), dir.path(), Profile::All).unwrap();
    let req = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let reply = openlens_mcp::handle(&tools, "t", "0", &req).unwrap();
    reply["result"]["tools"].as_array().cloned().unwrap()
}

/// #688: a client can ask before a tool that changes or removes something,
/// and an agent knows what each parameter takes.
#[test]
fn every_tool_says_what_it_changes_and_describes_every_parameter() {
    let tools = listed_tools();
    assert!(!tools.is_empty());
    for t in &tools {
        let name = t["name"].as_str().unwrap_or("?");
        let hints = &t["annotations"];
        assert!(
            hints["readOnlyHint"].is_boolean() && hints["destructiveHint"].is_boolean(),
            "tool `{name}`: give it an effect, sent as readOnlyHint and destructiveHint"
        );
        let props = t["inputSchema"]["properties"].as_object().unwrap();
        for (param, schema) in props {
            let text = schema["description"].as_str().unwrap_or("");
            assert!(
                !text.trim().is_empty(),
                "tool `{name}`: describe its parameter `{param}` (shared ones in `mcp_schema::with`)"
            );
        }
    }
}

/// Commands open to a `read` token that store something all the same: an
/// agent that only reads may propose, and its proposal is kept (#715); and a
/// viewer chooses to get the digest by email (#1446).
const STORES: &[&str] = &["actions.propose", "digest.subscribe", "digest.unsubscribe"];

/// A tool that runs a command needing write access is not read-only, and
/// one whose commands all only read (or are public) is read-only, unless
/// one of them [`STORES`]. Admin commands (instance-wide reads and writes
/// alike) prove nothing.
#[test]
fn a_tool_is_read_only_exactly_when_the_commands_it_runs_only_read() {
    use openlens_engine::commands::Access;
    for t in listed_tools() {
        let name = t["name"].as_str().unwrap_or("?");
        let access: Vec<Access> = TOOL_OF
            .iter()
            .filter(|(_, tool)| *tool == name)
            .filter_map(|(c, _)| REGISTRY.iter().find(|s| s.name == *c).map(|s| s.access))
            .collect();
        if access.is_empty() {
            continue;
        }
        let read_only = t["annotations"]["readOnlyHint"] == true;
        let stores = TOOL_OF
            .iter()
            .any(|(c, tool)| *tool == name && STORES.contains(c));
        if stores || access.contains(&Access::Write) {
            assert!(
                !read_only,
                "tool `{name}` runs a write command: it is not read-only"
            );
        }
        if !stores
            && access
                .iter()
                .all(|a| matches!(a, Access::Read | Access::Public))
        {
            assert!(
                read_only,
                "tool `{name}` only runs reads: mark it read-only"
            );
        }
    }
}

/// A client may run a read-only tool without asking its user. These
/// store something: test events, a proposal, a choice.
#[test]
fn a_tool_that_stores_something_is_not_announced_as_read_only() {
    let tools = listed_tools();
    for name in ["verify", "propose_action", "set_digest_email"] {
        let t = tools.iter().find(|t| t["name"] == name).unwrap();
        assert_eq!(t["annotations"]["readOnlyHint"], false, "{name}");
        assert_eq!(t["annotations"]["destructiveHint"], false, "{name}");
        let text = t["description"].as_str().unwrap();
        assert!(text.contains("only when your user asks"), "{name}: {text}");
    }
}

/// The verbs a tool that changes something starts with (#689).
const VERBS: &[&str] = &[
    "announce", "arm", "bring", "check", "close", "create", "delete", "edit", "init", "list",
    "lint", "manage", "post", "propose", "push", "record", "request", "revoke", "rotate", "run",
    "set", "suggest", "update", "verify",
];

/// #689: one naming style in `tools/list`. A tool that changes something
/// starts with its verb (`set_flag`), and no tool name ends with one
/// (`flag_set`), so a read is named by what it returns.
#[test]
fn tool_names_put_the_verb_first() {
    for t in listed_tools() {
        let name = t["name"].as_str().unwrap_or("?");
        let words: Vec<&str> = name.split('_').collect();
        if t["annotations"]["readOnlyHint"] == false {
            assert!(
                VERBS.contains(&words[0]),
                "tool `{name}` changes something: name it verb first (verb_noun)"
            );
        }
        if words.len() > 1 {
            assert!(
                !VERBS.contains(&words[words.len() - 1]),
                "tool `{name}` ends with a verb: put the verb first"
            );
        }
    }
}

/// Tool names removed in 0.13.0 (#947): the names before #689 and
/// `set_timezone` (#858, D-137); and `create_ticket` (D-166: OpenLens files
/// no issue, `ticket_draft` and `record_ticket` replace it). Each is an
/// unknown tool in every profile, with the usual error, and no description
/// still points to it.
const REMOVED: &[&str] = &[
    "alert_set",
    "announcement_close",
    "announcement_delete",
    "announcement_edit",
    "announcement_send",
    "announcement_update",
    "approval_list",
    "approval_request",
    "availability_target",
    "board_job",
    "create_ticket",
    "deploy_hook",
    "environments",
    "feature_map_lint",
    "feature_map_push",
    "flag_set",
    "flag_update",
    "instance_status_page_set",
    "job_set",
    "login_link",
    "maintenance_set",
    "onboarding_note",
    "status_page_set",
    "survey_set",
    "ticket_target",
    "token_create",
    "token_owner",
    "token_revoke",
    "winback_flag",
    "set_timezone",
];

#[test]
fn a_removed_tool_name_is_an_unknown_tool() {
    let listed = listed_tools();
    let dir = tempfile::tempdir().unwrap();
    for profile in [Profile::All, Profile::Product, Profile::Ops] {
        let tools = OpenLensTools::new(crate::Offline, dir.path(), dir.path(), profile).unwrap();
        for old in REMOVED {
            let req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": old, "arguments": {}}});
            let reply = openlens_mcp::handle(&tools, "openlens", "0", &req).unwrap();
            let message = reply["error"]["message"].as_str().unwrap_or_default();
            assert!(
                message.contains("unknown tool"),
                "`{old}` was removed: {reply}"
            );
        }
    }
    for t in &listed {
        let text = t["description"].as_str().unwrap_or_default();
        for old in REMOVED {
            assert!(
                !text.contains(&format!("`{old}`")),
                "`{}` still names the removed `{old}`: {text}",
                t["name"]
            );
        }
    }
}
