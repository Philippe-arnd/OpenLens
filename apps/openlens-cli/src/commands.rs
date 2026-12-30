//! The subcommands and their arguments. Moved out of main.rs as is (#307).

use super::*;

pub(crate) mod signals;

#[derive(Subcommand)]
pub(super) enum TokensCmd {
    /// Every scoped API token (never their values), with its owner and
    /// last use.
    List {
        /// Only this owner's: a member's id or email, `owner`, or `none`
        /// for the tokens without owner.
        #[arg(long)]
        owner: Option<String>,
    },
    /// Make a token for a team member, within their rights; it is printed
    /// once: hand it to them through a private channel.
    Create {
        /// Who it belongs to: a member's id or email, or `owner` (the
        /// default: whoever holds the token this command runs with).
        #[arg(long)]
        owner: Option<String>,
        /// read, write or admin. A `write` token with no `--project` is
        /// enough for a coding agent to wire an app, `init` included. Or
        /// erase: it only erases people, in the one `--project` named, for
        /// the server of an app that erases whoever leaves it.
        #[arg(long)]
        scope: String,
        /// Limit it to this project (repeat for several); without it,
        /// every project.
        #[arg(long = "project")]
        projects: Vec<String>,
        /// What it is for.
        #[arg(long, default_value = "")]
        label: String,
    },
    /// Give a token to a team member (one made before tokens had owners,
    /// or one changing hands), within their rights.
    Assign {
        /// The token's id (from `tokens list`).
        id: String,
        /// Its new owner: a member's id or email, or `owner`.
        #[arg(long)]
        owner: String,
    },
    /// Revoke a token (id from `tokens list`).
    Revoke { id: String },
}

#[derive(Subcommand)]
pub(super) enum EnvCmd {
    /// Hosts per environment (last 30 days), the host rules, and the
    /// hosts no rule classifies yet (stored as `unknown`).
    List {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Say which environment a host is: `app.example.com production`,
    /// `*.preview.example.com preview`, or `ignore` to drop its events.
    /// Applies to the next events, with no change to the app, and moves
    /// the host's events of the last 30 days to it (`--no-relabel` only
    /// saves the rule).
    Rule {
        /// Exact host or `*.suffix`.
        host: String,
        /// Environment name, or `ignore`.
        env: String,
        /// Save the rule without re-labelling the host's past events.
        #[arg(long)]
        no_relabel: bool,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Move a host's past events (exact or `*.suffix`) to the environment
    /// the rules give now, after a rule changed. `--dry-run` only counts
    /// the moves per old and new environment.
    Relabel {
        /// Exact host or `*.suffix`.
        host: String,
        /// Days back, today included (1 to 90).
        #[arg(long, default_value_t = 30)]
        days: i64,
        /// Count what would move, write nothing.
        #[arg(long)]
        dry_run: bool,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Accept events only from these hosts (exact or `*.suffix`; none
    /// turns it off). Shows what the list would have dropped over the last
    /// 24 hours; `--confirm` saves it. It drops nothing until a listed host
    /// has sent events in the last 7 days, and never drops events without
    /// a page address.
    Allow {
        /// Exact hosts or `*.suffix`, at most 50.
        hosts: Vec<String>,
        /// Save the list (without it, only the preview is shown).
        #[arg(long)]
        confirm: bool,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Remove the rule for a host.
    Unrule {
        /// The host of the rule.
        host: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Store an environment the app sends under another name:
    /// `live-eu production`, or `sandbox ignore` to drop its events.
    Alias {
        /// The name the app sends.
        from: String,
        /// The environment to store it as, or `ignore`.
        to: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Remove an alias.
    Unalias {
        /// The name the alias renames.
        from: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Hide an environment from the selector (its events are kept and
    /// still readable by name).
    Hide {
        /// The environment.
        env: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Show a hidden environment again.
    Show {
        /// The environment.
        env: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Check a non-production environment at its own address every
    /// minute (and its certificate), with its own alert level.
    Monitor {
        /// The environment (not production: its address is the app
        /// address).
        env: String,
        /// `https://staging.example.com`.
        url: String,
        /// `log` (recorded on Uptime only) or `notify` (announced).
        #[arg(long, default_value = "log")]
        level: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Stop checking an environment.
    Unmonitor {
        /// The environment.
        env: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
}

#[derive(Subcommand)]
pub(super) enum UsersCmd {
    /// Every user, with role, projects, time zone and last sign-in.
    List,
    /// Change a user's name, email, role, projects or time zone.
    Update {
        /// User id (from `users list`).
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        email: Option<String>,
        /// viewer, maintainer (App maintainer, with --projects) or admin.
        #[arg(long)]
        role: Option<String>,
        /// Comma-separated project ids, or `all`.
        #[arg(long)]
        projects: Option<String>,
        /// IANA zone they read times in when their browser gives none
        /// (empty: UTC).
        #[arg(long)]
        timezone: Option<String>,
    },
    /// Refuse sign-in (their sessions end at once).
    Disable { id: String },
    /// Allow sign-in again.
    Enable { id: String },
    /// Forget the single sign-on account linked to a user (their sessions
    /// end): the next one that signs in with their email is linked.
    Unlink { id: String },
    /// Remove a user (never the last admin).
    Delete { id: String },
}

#[derive(Subcommand)]
pub(super) enum Command {
    /// Create a project; prints its capture key, the snippet to add and
    /// the steps that keep it running (deploy hook URL, release step,
    /// rules).
    Init {
        /// Project name (usually the app's name).
        #[arg(long)]
        name: String,
    },
    /// Delete a project and all its data (events, replays, people, flags,
    /// surveys, feature map). Irreversible: repeat the id with --confirm.
    DeleteProject {
        /// Project id.
        id: String,
        /// The same id again.
        #[arg(long)]
        confirm: String,
    },
    /// Erase what a project collected (events, recordings, people, uptime…)
    /// and keep the project, its key and its settings. There is no undo.
    /// Backups made before still hold the data. Needs a token with the
    /// `admin` scope.
    EraseData {
        /// Project id.
        id: String,
        /// The project's name. Asked for when it is not given.
        #[arg(long)]
        confirm: Option<String>,
    },
    /// Feature map commands.
    Features {
        #[command(subcommand)]
        action: FeaturesCmd,
    },
    /// Check the wiring: events arrive, roles resolve, features fire, an
    /// anonymous visit is linked to the person once identified (it sends
    /// two test events and waits up to 45 s); and list the release layers
    /// that are active.
    Verify {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Backfill history from the app's own data (JSONL: persons and past
    /// events). Exits non-zero when every line was refused or unreadable.
    Import {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// JSONL file. Person lines: {"type":"person","id","role","account","plan","created_at","last_seen_at"}.
        /// Event lines: {"event","distinct_id","timestamp","properties"}, or a file of `export`.
        /// Times are RFC 3339: a line whose time cannot be read is refused.
        #[arg(long)]
        file: PathBuf,
        /// Another tool's per-event export: `csv` or `jsonl` with its own
        /// column names (see --map). Its times may be ISO 8601 (UTC without
        /// an offset) or Unix. Without it, the file is OpenLens JSONL.
        #[arg(long)]
        format: Option<String>,
        /// Columns of the export: `event=…,distinct_id=…,timestamp=…`, and
        /// optionally `url=…,referrer=…,session_id=…`. Other columns become
        /// properties.
        #[arg(long, default_value = "")]
        map: String,
    },
    /// Export raw events as JSONL, day by day, for deep analysis.
    Export {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// First day, YYYY-MM-DD.
        #[arg(long)]
        from: String,
        /// Last day, YYYY-MM-DD (inclusive).
        #[arg(long)]
        to: String,
        /// Output file (JSONL), written once the export is complete.
        #[arg(long)]
        out: PathBuf,
    },
    /// Micro-surveys: list (with results), set (create or update) and delete.
    Surveys {
        #[command(subcommand)]
        action: SurveysCmd,
    },
    /// Feature flags: list, set (create or update) and delete.
    Flags {
        #[command(subcommand)]
        action: FlagsCmd,
    },
    /// Add a note to the timeline (for example right after a deploy);
    /// without --note, list the timeline.
    Annotate {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// The note (1–500 characters).
        #[arg(long)]
        note: Option<String>,
        /// Its day (YYYY-MM-DD, default today).
        #[arg(long)]
        day: Option<String>,
    },
    /// Goals on KPIs: each with its target, current value, trend at the
    /// deadline and status, plus a suggested target per KPI.
    Goals {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Change a goal that runs: its target, deadline, owner or guardrails.
    /// It stays the same goal; what you leave out keeps its value.
    UpdateGoal(crate::goals::UpdateGoal),
    /// The candidates: every comparison made, with its numbers and no
    /// verdict; paths to value, readiness and role gaps (JSON).
    Insights(crate::views::InsightsArgs),
    /// Where people look and click (#961), last 30 days (JSON): the most
    /// viewed pages with scroll depth and hotspots; with --path, that
    /// page's click map and most clicked elements.
    Pages(crate::pages::PagesArgs),
    /// One recorded session as a short timeline of moments (#961, JSON):
    /// pages, clicks, dead and rage clicks, fields, idle, errors, the end.
    SessionDigest(crate::session_digest::SessionDigestArgs),
    /// How many events match (#1402, JSON): in all, on each day and since the
    /// latest release.
    EventsSummary(crate::events_summary::EventsSummaryArgs),
    /// What changes with each feature flag (#1395, JSON): finished tasks and
    /// errors with it and without it, with the range. No verdict.
    FlagEffects(crate::flag_effects::FlagEffectsArgs),
    /// The recorded sessions of the last days (#1388, JSON), each with its
    /// person, browser, moments, features used and how they ended.
    Replays(crate::replays::ReplaysArgs),
    /// Where people struggle across recorded sessions (#961, JSON): dead
    /// and rage clicks, U-turns, corrected fields, idle, errors and failed
    /// requests grouped by page and element, with example sessions.
    Frictions(crate::frictions::FrictionsArgs),
    /// A feature's health in numbers (#1062, JSON): who uses it, its
    /// targets met or missed, its signals with their samples, its pages'
    /// speed and where people struggle on it. No verdict.
    FeatureHealth(crate::frictions::FeatureHealthArgs),
    /// One feature day by day (#1362, JSON): its users, their share, who
    /// finishes and its sessions with an error, with as many days before.
    FeatureTrend(crate::frictions::FeatureTrendArgs),
    /// The product handbook (#1081, JSON; --markdown for its Markdown):
    /// every feature of the map by area, with its purpose, owner, outcomes,
    /// targets, health, the releases that touched it and its tickets.
    Handbook(crate::handbook::HandbookArgs),
    /// The subtraction review (#1082, JSON): what each feature costs (the
    /// releases that changed its code) against what it gives (use,
    /// success, accounts, revenue, who stayed) and what was concluded of
    /// it. No verdict.
    Subtraction(crate::subtraction::SubtractionArgs),
    #[command(flatten)]
    Signals(signals::SignalsCmd),
    /// The change brief (#1088, JSON), to read before changing a feature or
    /// a set of files: who uses it, its health and frictions, what was
    /// tried, and what a release report will compare.
    Brief(crate::brief::BriefArgs),
    /// What the data allow to say (JSON): a comparison you may read at any
    /// time (#1095), a control chart (#1096), and what the traffic can teach
    /// before a change ships (#1100). Numbers, never a verdict.
    Evidence {
        #[command(subcommand)]
        action: crate::evidence::EvidenceCmd,
    },
    /// The errors of a period (JSON): 20 groups at most, when each was first
    /// seen, whether it came back since the newest release, and the share of
    /// the sessions with an error against the period before.
    Errors(crate::errors::ErrorsArgs),
    /// How often people come back to the app and to each feature (#1098,
    /// JSON): daily, weekly, monthly or not known, with the range, the
    /// sample and the windows that fit. It changes nothing by itself.
    Rhythm(crate::usage::RhythmArgs),
    /// The shape of use (#1105, JSON): how many people were active on 1, 2
    /// … N days of the last period, and per period how many are new, back,
    /// stayed or left.
    UseShape(crate::usage::ShapeArgs),
    /// The people of a period (JSON), 50 per page: the days each was active,
    /// their role and account, and who is new, back or left.
    People(crate::people::PeopleArgs),
    /// The sessions browsing agents made (#1094, JSON), apart from people,
    /// with their task success, and the clicked controls with no
    /// accessible name.
    AgentVisitors(crate::agent_visitors::AgentVisitorsArgs),
    /// The impact of a change before its merge (#1089, JSON; --markdown
    /// for the pull request): the features the files changed since --base
    /// touch, who uses them, and the measures to read first once it ships.
    Impact(crate::impact::ImpactArgs),
    /// The journeys people really take to each success event (#1093,
    /// JSON): the most frequent paths, page by page, with their clicks, as
    /// a spec to write the app's end-to-end tests from.
    Journeys(crate::journeys::JourneysArgs),
    /// The board's KPIs trimmed for an agent: users, sessions, vitals, the
    /// top features, roles and releases, plans when the map declares
    /// them, and with --by a breakdown (JSON).
    KpiReport {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Environment (default production).
        #[arg(long)]
        env: Option<String>,
        /// Only this role.
        #[arg(long)]
        role: Option<String>,
        /// Only this release.
        #[arg(long)]
        release: Option<String>,
        /// Break down by role, plan, account, environment, release, page
        /// or feature.
        #[arg(long)]
        by: Option<String>,
    },
    /// Where this server's setup stands (#779): the Get started steps, each
    /// project's wiring, the next step and what to propose to the user.
    Onboarding,
    /// What to work on next (#715): the findings that call for an action,
    /// by the priority their author gave, each with its id and state (new,
    /// proposed, needs_evidence, approved, shipped, learned), and when the
    /// app was last analysed.
    NextActions {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Only the actions in this state.
        #[arg(long, value_parser = ["new", "proposed", "needs_evidence", "approved", "shipped", "learned", "dismissed"])]
        state: Option<String>,
        /// The daily curve of the action with this id, instead of the list.
        #[arg(long, conflicts_with = "state")]
        curve: Option<String>,
    },
    /// What was decided on the next actions (#1324, JSON): the value before,
    /// the one expected and the one since the release, newest first.
    ActionHistory {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Only the decisions in this state.
        #[arg(long, value_parser = ["all", "under_way", "shipped", "dismissed", "dropped"])]
        state: Option<String>,
        /// The page, 50 decisions each.
        #[arg(long, default_value_t = 1)]
        page: usize,
    },
    /// What the agents and the owner concluded (#1144): list the findings,
    /// record or revise one, close one.
    Findings {
        #[command(subcommand)]
        action: crate::findings::FindingsCmd,
    },
    /// Status announcements and incident updates (#562): list, post,
    /// update, edit, close, delete, and whether they go to the alert
    /// channels.
    Announce {
        #[command(subcommand)]
        action: AnnounceCmd,
    },
    /// The public status page (#561): show or change its settings (on or
    /// off, the address, the components and their public names), or read
    /// the page as anyone sees it; `instance-show`, `instance-set` and
    /// `instance-public` do the same for the instance status page (#803).
    StatusPage {
        #[command(subcommand)]
        action: crate::status_page::StatusPageCmd,
    },
    /// The S3 destination (#1227, admin token): what it holds that no
    /// project reads and its deletion, and the way back to the disk for the
    /// days that are there only.
    Storage {
        #[command(subcommand)]
        action: crate::storage::StorageCmd,
    },
    /// Who changed what on this instance, newest first (JSON, admin token).
    Audit(crate::audit::AuditArgs),
    /// What arrived in the last 24 hours, by kind, with the last time of
    /// each (JSON).
    Arrivals {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Is the app up? (`up`, `down`, `maintenance`, `unknown`, `off`, with
    /// open incidents and maintenance windows.) Exits non-zero when down:
    /// handy right after a deploy.
    Status {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Uptime history, one row per UTC day (default: the last 90 days of
    /// production): state, availability, seconds up and measured, checks,
    /// incidents and response times.
    Uptime {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// First day, YYYY-MM-DD (at most 400 days before --to).
        #[arg(long)]
        from: Option<String>,
        /// Last day, YYYY-MM-DD (default: today).
        #[arg(long)]
        to: Option<String>,
        /// Environment (default: production).
        #[arg(long)]
        env: Option<String>,
    },
    /// Availability over 24 hours, 7, 30, 90 and 365 days, this month and
    /// the last (#560): time not measured and planned maintenance left
    /// out, incidents, p95; and the error budget when a target is set.
    /// With --target (a share, 0.999 for 99.9%) or --clear, sets or
    /// removes the environment's target over a rolling 30 days.
    Availability {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Environment (default: production).
        #[arg(long)]
        env: Option<String>,
        /// Set the target: a share from 0.5 to 0.99999.
        #[arg(long, conflicts_with = "clear")]
        target: Option<f64>,
        /// Remove the target.
        #[arg(long)]
        clear: bool,
    },
    /// Every incident, newest first, page by page: pass the `next` it
    /// prints as --before for the next page.
    Incidents {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Only incidents older than this id (the previous page's `next`).
        #[arg(long)]
        before: Option<i64>,
        /// Page size, 1 to 100.
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Alert rules (#1139): what to be warned about, in values you chose.
    /// Every change keeps its author, its reason and the value before.
    AlertRules {
        #[command(subcommand)]
        action: crate::alert_rules::AlertRulesCmd,
    },
    /// What the project learned (#1092, JSON): the changes tried with
    /// their conclusion, the ideas dismissed and why, the decisions taken,
    /// the features retired. Read it before proposing an idea.
    Learnings {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Only what is about this feature.
        #[arg(long)]
        feature: Option<String>,
        /// Only what is about the features serving this app outcome.
        #[arg(long)]
        outcome: Option<String>,
        /// Only what holds this text.
        #[arg(long)]
        search: Option<String>,
    },
    /// The standing orders (#1090, JSON): what an admin allowed OpenLens
    /// to switch off by itself when an alert rule fires, and each run.
    Orders {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Planned maintenance windows (#563): incidents during one are not
    /// announced and its time is not counted against availability.
    Maintenance {
        #[command(subcommand)]
        action: crate::maintenance::MaintenanceCmd,
    },
    /// What users said (#718): feedback per rating and feature over
    /// --days (1 to 90, default 30), with the latest texts and who sent
    /// them. Texts older than 90 days are gone; the ratings stay.
    Feedback {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// One feature key of the map.
        #[arg(long)]
        feature: Option<String>,
        /// Days of the period, 1 to 90.
        #[arg(long)]
        days: Option<i64>,
        /// One theme of the feature, by its id: only its texts.
        #[arg(long)]
        theme: Option<String>,
        /// `next` of the answer before, for the texts after it.
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Account health (#719), when the app sends `account`: per account
    /// its users, active users and their share, weekly return, churned
    /// users, plan, change against the 30 days before and last activity.
    /// Accounts with fewer than 3 users are counted together. With
    /// invitations or `seats`, how each team grows (#1103).
    Accounts {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Column to sort by: users (default), active, change, churned,
        /// last_active or name.
        #[arg(long)]
        sort: Option<String>,
        /// Only the accounts without activity for this many days or more.
        #[arg(long)]
        idle_days: Option<u32>,
        /// Only those whose share of active users fell by this many
        /// points or more (0 to 100).
        #[arg(long)]
        min_drop: Option<f64>,
        /// Accounts listed, 1 to 500 (default 50).
        #[arg(long)]
        limit: Option<u32>,
    },
    /// Email me this project's weekly digest every Monday, or stop: for
    /// the person your token belongs to, and nobody else (#1446).
    DigestEmail(crate::digest_email::DigestEmailArgs),
    /// Recurring revenue (#1102, JSON), when the app's server records its
    /// subscriptions: per month what was new, resurrected, expanded,
    /// contracted and churned, the quick ratio, net and gross retention,
    /// and what each account pays.
    RecurringRevenue(crate::recurring::RecurringArgs),
    /// The lifecycle of the last 30 days: visitor → account → invited →
    /// activated → paid → retained, the stages with data only (#708).
    Lifecycle {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Split by `channel`, `role`, `plan` or `release`.
        #[arg(long)]
        by: Option<String>,
        /// Environment (default production).
        #[arg(long)]
        env: Option<String>,
    },
    /// How sessions move between features (Sankey data) and start, over the
    /// last 28 whole days, and what people did in the day before they first
    /// finished a feature, over 90 days.
    Flows {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Start at this feature.
        #[arg(long)]
        from: Option<String>,
        /// Only sessions that reached a success event.
        #[arg(long)]
        to_success: bool,
        /// 7d (whole days) or rolling (the last 7 x 24 hours) instead of the
        /// last 28 whole days.
        #[arg(long)]
        window: Option<String>,
    },
    /// Comments pinned to moments of a replay: list them, or add one with
    /// --at and --add.
    Comments {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Session id.
        session: String,
        /// Seconds into the recording (with --add).
        #[arg(long, default_value_t = 0.0)]
        at: f64,
        /// Add this comment.
        #[arg(long)]
        add: Option<String>,
    },
    /// Scoped API tokens: `read` for an MCP client, `write` for an agent
    /// that wires one app, `admin` for the install, `erase` for an app that
    /// erases the people who leave it. Needs the admin token.
    Tokens {
        #[command(subcommand)]
        action: TokensCmd,
    },
    /// The environments of a project: host rules, aliases, hidden
    /// environments and per-environment checks (D-034).
    Env {
        #[command(subcommand)]
        action: EnvCmd,
    },
    /// The team: list, update, disable, enable or remove users (invite
    /// with `login-link --email`).
    Users {
        #[command(subcommand)]
        action: UsersCmd,
    },
    /// Upload the source maps of a build, so error stacks show original
    /// files and lines. Run it in the deploy step, with the same release
    /// the SDK sends.
    Sourcemaps {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Release of this build (as in `init({ release })` / data-release).
        #[arg(long)]
        release: String,
        /// Build output directory; every `*.map` file under it is uploaded.
        dir: PathBuf,
    },
    /// Record a release from the deploy step, after the deploy: its
    /// commit range (from `--from`, else the environment's previous
    /// deployed commit, to `--commit`), its source maps with
    /// `--sourcemaps`, and with `--wait` the finding on it (polled for 30
    /// minutes). The release shows on the Releases page like a succeeded
    /// deploy.
    Release {
        /// Release name, the same the SDK sends.
        name: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// The commit deployed (7 to 64 hex digits).
        #[arg(long)]
        commit: Option<String>,
        /// The commit the range starts after.
        #[arg(long)]
        from: Option<String>,
        /// Environment deployed to.
        #[arg(long, default_value = "production")]
        env: String,
        /// Build output directory; every `*.map` file under it is
        /// uploaded for this release.
        #[arg(long)]
        sourcemaps: Option<PathBuf>,
        /// Wait for the finding a person or an agent records on the
        /// release; exits non-zero when it says regressed, or when none
        /// could be read in time.
        #[arg(long)]
        wait: bool,
    },
    /// Print the block to add to the app's AGENTS.md / CLAUDE.md so its
    /// agents keep the feature map current and every release measured.
    Rules,
    /// Create a one-time login link for the PM (valid 24 hours; invites: 7 days).
    LoginLink {
        /// Invite this person (else: an owner link, full access).
        #[arg(long)]
        email: Option<String>,
        /// With `--email`: their role, viewer (look), maintainer (wire their
        /// projects) or admin (change flags, invite). Default: viewer, or
        /// the role they already have.
        #[arg(long, requires = "email")]
        role: Option<String>,
        /// With `--email`: comma-separated project ids they may see.
        /// Default: all, or those they already have.
        #[arg(long, requires = "email")]
        projects: Option<String>,
    },
    /// Run read-only SQL on a project's `events` table. The server stops
    /// at 10,000 rows: `truncated` then says that there are more.
    Sql {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// The query.
        query: String,
    },
    /// Print the agent wiring guide served by the server.
    Guide,
    /// Run the MCP server for agents. Both roots are required: the server
    /// refuses any file access outside them.
    Mcp {
        /// Directory agents may read from.
        #[arg(long, required = true)]
        automation_read_root: PathBuf,
        /// Directory agents may write to.
        #[arg(long, required = true)]
        automation_write_root: PathBuf,
        /// Which tools to serve (D-115): `product` (the default: wiring,
        /// map, KPIs, releases), `ops` (uptime, status page,
        /// announcements, maintenance, jobs) or `all`.
        #[arg(long, value_enum, default_value_t = openlens_agentkit::Profile::Product)]
        profile: openlens_agentkit::Profile,
    },
}

#[derive(Subcommand)]
pub(super) enum SurveysCmd {
    /// List the project's surveys and their results.
    List {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// The last days of answers read, 1 to 90 (default 30).
        #[arg(long)]
        days: Option<u32>,
    },
    /// Create a survey, or change the given settings of an existing one:
    /// those left out keep their value.
    Set {
        /// Survey key.
        key: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// The question (at most 200 characters). A new survey needs it.
        #[arg(long)]
        question: Option<String>,
        /// rating (1-5), yes_no, choice or text. A new survey needs it.
        #[arg(long)]
        kind: Option<String>,
        /// Options for kind=choice (comma-separated, 2-6).
        #[arg(long, value_delimiter = ',')]
        choices: Option<Vec<String>>,
        /// Event after which it is shown, e.g. entry_saved. A new survey
        /// needs it.
        #[arg(long)]
        trigger: Option<String>,
        /// Share of eligible users asked, 0-100 (new survey: 10).
        #[arg(long)]
        sample: Option<u8>,
        /// Only these canonical roles (comma-separated; "" for every role).
        #[arg(long, value_delimiter = ',')]
        roles: Option<Vec<String>>,
        /// Switch it on (a new survey is on).
        #[arg(long, conflicts_with = "off")]
        on: bool,
        /// Switch it off, or create it switched off.
        #[arg(long)]
        off: bool,
    },
    /// Delete a survey.
    Delete {
        /// Survey key.
        key: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
}

#[derive(Subcommand)]
pub(super) enum FlagsCmd {
    /// List the project's flags.
    List {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Create a flag, or change the given settings of an existing one:
    /// those left out keep their value.
    Set {
        /// Flag key, as used in code: openlens.isEnabled("<key>").
        key: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Share of eligible users, 0-100 (new flag: 0).
        #[arg(long)]
        rollout: Option<u8>,
        /// Switch it on (a new flag is on).
        #[arg(long, conflicts_with = "off")]
        on: bool,
        /// Switch it off, or create it switched off.
        #[arg(long)]
        off: bool,
        /// Only these canonical roles (comma-separated; "" for every role).
        #[arg(long, value_delimiter = ',')]
        roles: Option<Vec<String>>,
        /// Always on for these accounts (comma-separated; "" for none).
        #[arg(long, value_delimiter = ',')]
        accounts: Option<Vec<String>>,
        /// What the flag is for.
        #[arg(long)]
        description: Option<String>,
        /// A property rule, repeatable, all must match: `plan in pro,team`,
        /// `country not in FR`. Values with a comma go in a JSON list after a
        /// colon: `account in: ["Acme, Inc"]`. A user who did not send the
        /// property is out.
        /// The rules given replace those of the flag ("" for none).
        #[arg(long = "rule")]
        rules: Vec<String>,
        /// The `mark` of the flag you read with `flags list`: when somebody
        /// changed it since, nothing is saved. Without it, the flag is
        /// changed as it is now.
        #[arg(long)]
        seen: Option<String>,
    },
    /// Delete a flag.
    Delete {
        /// Flag key.
        key: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
}

#[derive(Subcommand)]
pub(super) enum FeaturesCmd {
    /// Validate the map offline and check it against the app's code.
    Lint {
        /// Path to the map.
        #[arg(long, default_value = "openlens.features.yaml")]
        file: PathBuf,
        /// App source root to scan for data-feature attributes and routes.
        #[arg(long, default_value = ".")]
        src: PathBuf,
        /// Also measure the pushed map on real usage (coverage, findings
        /// with their numbers and fixes, areas, adoption ladder): needs the server.
        #[arg(long)]
        live: bool,
        /// Project id (with --live).
        #[arg(long, default_value = "default")]
        project: String,
        /// With --live: fail (exit 1) when features claim less than this
        /// percentage of pages and clicks (0-100).
        #[arg(long)]
        min_coverage: Option<u8>,
        /// With --live: fail (exit 1) with more warnings than this.
        #[arg(long)]
        max_warnings: Option<u64>,
    },
    /// Validate and upload the map (new version on the server).
    Push {
        /// Path to the map.
        #[arg(long, default_value = "openlens.features.yaml")]
        file: PathBuf,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Why this version (kept in the map's history).
        #[arg(long, short)]
        message: Option<String>,
    },
    /// Change one value of the pushed map: the days without use after which
    /// a person counts as gone. Write the same value in the file, or its
    /// next push puts the old one back.
    ChurnWindow {
        /// Days, 1 to 365.
        days: u32,
        /// The version you read: refused when there is a newer one.
        #[arg(long)]
        seen: Option<i64>,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// One feature in depth: definition, health, numbers by role, top
    /// pages, adoption ladder (JSON).
    Context {
        /// Feature key (a former key works too).
        key: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Map health without its findings: coverage, warnings, features, areas,
    /// adoption ladder (JSON).
    Overview {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// The map changes map health suggests, each with its evidence and
    /// patch (JSON).
    Suggestions {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Suggestions listed, 1 to 50 (default 10).
        #[arg(long)]
        limit: Option<u64>,
    },
    /// Relations inferred between features from 30 days of sessions
    /// (JSON).
    Relations(crate::views::RelationsArgs),
}
