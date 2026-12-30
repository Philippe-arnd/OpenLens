//! Engine commands (#308, D-042): every action the dashboard, the REST API,
//! Ask and MCP offer is a command here, with a name, a serialisable input
//! and output, and the access level it needs. Front ends are adapters: they
//! check the level (the server's typed extractors, #294), build the input,
//! call [`Command::run`] and render the output.
//!
//! [`REGISTRY`] lists every command, so a test can compare it with the MCP
//! tools.

use std::future::Future;

use openlens_featuremap::FeatureMap;
use openlens_meta::{Meta, Project};
use openlens_query::QueryEngine;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Board, Filters, FullBoard};

pub mod accounts;
pub mod actions;
pub mod agent_visitors;
pub mod ai_outcomes;
pub mod alert_channels;
pub mod alerts;
pub mod announcements;
pub mod approvals;
pub mod ask;
pub mod audit;
pub mod board;
pub mod capacity;
mod days;
pub mod delivery;
pub mod dependencies;
pub mod deploys;
pub mod digest;
pub mod documents;
pub mod errors;
pub mod events;
pub mod evidence;
pub mod explore;
pub mod features;
pub mod feedback;
pub mod findings;
pub mod flags;
pub mod frictions;
pub mod goals;
pub mod goto;
pub mod impact;
pub mod in_flight;
mod input;
pub mod insights;
pub mod instance_status_page;
pub mod jobs;
pub mod journeys;
pub mod learnings;
pub mod maintenance;
pub mod mood;
pub mod orders;
pub mod pages;
pub mod people;
pub mod portfolio;
pub mod projects;
pub mod release_notes;
pub mod releases;
pub mod replays;
pub mod routes;
pub mod rules;
pub mod runtime;
pub mod searches;
pub mod setup;
pub mod status_page;
pub mod storage;
pub mod subscriptions;
pub mod surveys;
pub mod tickets;
pub mod tokens;
pub mod uptime;
pub mod usage;
pub mod views;

/// Who may run a command, in the terms of the server's access policy
/// (`crates/server/src/access.rs`, #294).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Anyone, without signing in: the command returns only what its
    /// owner chose to publish (the public status page, #561, D-079).
    Public,
    /// Anyone signed in who may see the project (any role).
    Read,
    /// Anyone signed in, about no one project: the command reads only the
    /// projects the caller may see ([`Caller::projects`], #717).
    Signed,
    /// An admin who may see the project, or the bearer token
    /// (`ProjectWrite`).
    Write,
    /// An admin of every project, or the bearer token (`Admin`).
    Admin,
}

/// A command: its name, input, output and access level.
pub trait Command {
    /// Stable name, `area.verb` (`goals.set`).
    const NAME: &'static str;
    /// The level a caller needs.
    const ACCESS: Access;
    /// What the caller sends.
    type Input: Serialize + DeserializeOwned + Send;
    /// What the command returns.
    type Output: Serialize;

    /// Run the command for `caller`.
    fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: Self::Input,
    ) -> impl Future<Output = Result<Self::Output, Error>> + Send;
}

/// A registry entry: what a front end needs to list a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Spec {
    /// [`Command::NAME`].
    pub name: &'static str,
    /// [`Command::ACCESS`].
    pub access: Access,
}

/// The entry of `C`.
#[must_use]
pub const fn spec<C: Command>() -> Spec {
    Spec {
        name: C::NAME,
        access: C::ACCESS,
    }
}

/// Every command.
pub const REGISTRY: &[Spec] = &[
    spec::<goals::List>(),
    spec::<goals::Set>(),
    spec::<goals::ChangeGoal>(),
    spec::<goals::Delete>(),
    spec::<goals::SetObjective>(),
    spec::<goals::DeleteObjective>(),
    spec::<alerts::GetStatus>(),
    spec::<alerts::GetUptime>(),
    spec::<alerts::GetSettings>(),
    spec::<alerts::SetSettings>(),
    spec::<alerts::Test>(),
    // Alert channels: N per instance and per project (#800, D-128).
    spec::<alert_channels::List>(),
    spec::<alert_channels::Add>(),
    spec::<alert_channels::Update>(),
    spec::<alert_channels::Remove>(),
    spec::<alert_channels::Test>(),
    spec::<alert_channels::SetInherit>(),
    // Alert rules the owner and the agent write (#1139, D-201).
    spec::<rules::List>(),
    spec::<rules::Set>(),
    spec::<rules::Pause>(),
    spec::<rules::Remove>(),
    spec::<rules::GetHistory>(),
    spec::<rules::Restore>(),
    // Drafts from the app's history, and their replay (#1141, D-202).
    spec::<rules::GetDrafts>(),
    spec::<rules::GetReplay>(),
    spec::<rules::Dismiss>(),
    // The owner wants no rule (#1142, D-203).
    spec::<rules::Decline>(),
    spec::<releases::List>(),
    spec::<releases::ReleaseReport>(),
    // A release's notes from the git host (#574).
    spec::<release_notes::Notes>(),
    spec::<tickets::List>(),
    spec::<tickets::DraftTicket>(),
    spec::<tickets::Record>(),
    spec::<tickets::Measure>(),
    spec::<tickets::SetTarget>(),
    // Findings: what the agent and the owner conclude (#1144, D-209).
    spec::<findings::List>(),
    spec::<findings::Record>(),
    spec::<findings::Revise>(),
    spec::<findings::Close>(),
    // Next actions (#715, D-114).
    spec::<actions::Next>(),
    spec::<actions::Curve>(),
    spec::<actions::PastDecisions>(),
    spec::<actions::Propose>(),
    spec::<actions::AskMore>(),
    spec::<actions::Approve>(),
    spec::<actions::Dismiss>(),
    spec::<actions::Undo>(),
    spec::<actions::Predict>(),
    // Product memory: what was tried, dismissed and predicted (#1092).
    spec::<learnings::List>(),
    spec::<deploys::RotateHook>(),
    spec::<deploys::Record>(),
    // A release recorded by its deploy step (#521).
    spec::<deploys::RecordRelease>(),
    // The impact of a change, read before its merge and recorded against
    // the commit that ships it (#1089).
    spec::<impact::GetImpact>(),
    spec::<impact::Arm>(),
    // Ask's lookups and its confirmed flag change (#508).
    spec::<ask::Board>(),
    spec::<ask::Feature>(),
    spec::<ask::Errors>(),
    spec::<ask::Sql>(),
    spec::<ask::Vitals>(),
    spec::<ask::Goals>(),
    spec::<ask::lookups::GetTrend>(),
    spec::<ask::lookups::GetPage>(),
    spec::<ask::lookups::GetFeedback>(),
    spec::<flags::List>(),
    spec::<flags::Update>(),
    spec::<flags::GetEffects>(),
    // Explore (#507).
    spec::<explore::GetPerson>(),
    spec::<explore::Breakdown>(),
    spec::<explore::Sql>(),
    spec::<explore::GetAcquisition>(),
    // The lifecycle (#708).
    spec::<explore::GetLifecycle>(),
    spec::<explore::Forms>(),
    spec::<explore::Churn>(),
    spec::<explore::FlagAudiences>(),
    spec::<explore::MakeAudience>(),
    spec::<explore::Vitals>(),
    spec::<explore::GetAudience>(),
    spec::<explore::Flows>(),
    spec::<explore::GetLive>(),
    // The sessions browsing agents made (#1094).
    spec::<agent_visitors::Agents>(),
    // The board's cost estimate (#514).
    spec::<board::GetEstimate>(),
    // Delivery metrics (#523).
    spec::<delivery::GetDelivery>(),
    // Server routes (#594).
    spec::<routes::List>(),
    // Runtime health per release (#610).
    spec::<runtime::List>(),
    // Outgoing dependencies per external host (#608).
    spec::<dependencies::List>(),
    // Uptime history (#559).
    spec::<uptime::GetDays>(),
    spec::<uptime::GetIncidents>(),
    // Availability windows and the SLO (#560).
    spec::<uptime::GetReport>(),
    spec::<uptime::SetTarget>(),
    // Planned maintenance windows (#563).
    spec::<maintenance::List>(),
    spec::<maintenance::Schedule>(),
    spec::<maintenance::Extend>(),
    spec::<maintenance::EndNow>(),
    spec::<maintenance::Cancel>(),
    // Status announcements and incident updates (#562).
    spec::<announcements::List>(),
    spec::<announcements::Create>(),
    spec::<announcements::Update>(),
    spec::<announcements::AddUpdate>(),
    spec::<announcements::Close>(),
    spec::<announcements::Delete>(),
    spec::<announcements::SetSend>(),
    // The mood check (#1083, D-177): on and off through an approval.
    spec::<mood::Get>(),
    spec::<mood::Set>(),
    // Standing orders (#1090, D-234): switched on by a signed-in admin.
    spec::<orders::List>(),
    spec::<orders::Set>(),
    spec::<orders::Revoke>(),
    spec::<orders::Undo>(),
    // The sidebar's Go to… field (#541).
    spec::<goto::Lookup>(),
    // The public status page (#561).
    spec::<status_page::Get>(),
    spec::<status_page::Set>(),
    spec::<status_page::GetPublic>(),
    // The instance status page (#803).
    spec::<instance_status_page::Get>(),
    spec::<instance_status_page::Set>(),
    spec::<instance_status_page::GetPublic>(),
    // Job check-ins (#609).
    spec::<jobs::CheckIn>(),
    spec::<jobs::List>(),
    spec::<jobs::Remove>(),
    spec::<jobs::SetAvailability>(),
    // Capacity follows the host (#606).
    spec::<capacity::Get>(),
    spec::<audit::List>(),
    // The S3 destination (#1227).
    spec::<storage::Get>(),
    spec::<storage::DeleteLeftovers>(),
    spec::<storage::BringBack>(),
    // What a project collected, erased (#1412).
    spec::<projects::EraseData>(),
    // The portfolio across projects (#717).
    spec::<portfolio::Get>(),
    // The errors of a period.
    spec::<errors::List>(),
    // What users say (#718).
    spec::<feedback::List>(),
    spec::<feedback::Record>(),
    // The micro-surveys and their answers (#1398).
    spec::<surveys::List>(),
    // Searches with no result and help asked for (#1104).
    spec::<searches::List>(),
    // What becomes of the AI features' answers (#1101).
    spec::<ai_outcomes::Outcomes>(),
    // Account health (#719).
    spec::<accounts::List>(),
    // The weekly digest by email, for the caller (#1446, D-436).
    spec::<digest::Subscribe>(),
    spec::<digest::Unsubscribe>(),
    // Recurring revenue (#1102, D-251).
    spec::<subscriptions::Record>(),
    spec::<subscriptions::Report>(),
    // Get started, the instance's first setup (#777).
    spec::<setup::Get>(),
    // What the agent did on a project, and its status lines (#805).
    spec::<setup::GetActivity>(),
    spec::<setup::Note>(),
    spec::<setup::GetArrivals>(),
    // API tokens belong to a team member (#807, D-127).
    spec::<tokens::List>(),
    spec::<tokens::Create>(),
    spec::<tokens::Assign>(),
    spec::<tokens::Revoke>(),
    // Approval requests: the agent prepares, a person approves (#804, D-130).
    spec::<approvals::File>(),
    spec::<approvals::List>(),
    spec::<approvals::Decide>(),
    // Stored documents that cannot be read (#1227, D-327).
    spec::<documents::List>(),
    spec::<documents::Reset>(),
    // The trimmed reads the agent tools return (#690).
    spec::<views::MapOverview>(),
    spec::<views::MapSuggestions>(),
    spec::<views::MapRelations>(),
    spec::<views::Insights>(),
    spec::<views::KpiReport>(),
    // Pages and their heatmap (#961).
    spec::<events::Summary>(),
    spec::<pages::List>(),
    spec::<pages::GetClickMap>(),
    // One recorded session as moments (#961).
    spec::<replays::List>(),
    spec::<replays::Digest>(),
    // Frictions across recorded sessions (#961).
    spec::<frictions::List>(),
    // A feature's health in words (#1062).
    spec::<features::Health>(),
    spec::<features::Trend>(),
    spec::<features::Handbook>(),
    spec::<features::Subtraction>(),
    // The change brief (#1088).
    spec::<features::Brief>(),
    // One value of the map (D-420).
    spec::<features::SetChurnWindow>(),
    // What the data allow to say (#1095).
    spec::<evidence::Compare>(),
    spec::<evidence::Chart>(),
    spec::<evidence::Budget>(),
    // The app's rhythm (#1098).
    spec::<usage::Rhythm>(),
    // The shape of use (#1105).
    spec::<usage::Shape>(),
    // The people of a period.
    spec::<people::List>(),
    // The journeys people really take, as a test spec (#1093).
    spec::<journeys::Export>(),
];

/// A 12-character id from `s` (the first bytes of its SHA-256, in hex).
pub(crate) fn short_hash(s: &str) -> String {
    use sha2::Digest;
    let h = hex::encode(sha2::Sha256::digest(s.as_bytes()));
    h.get(..12).unwrap_or(&h).to_owned()
}

/// Who runs a command, beyond the access level the adapter checked.
#[derive(Debug, Clone, Default)]
pub struct Caller {
    /// The viewer's own time zone, when valid; `None` counts in UTC
    /// (D-137: a project owns no zone).
    pub tz: Option<String>,
    /// The caller may read personal text, such as what a user wrote in a
    /// feedback (#718, D-116): an admin or the automation token. Off by
    /// default: a viewer gets counts.
    pub detail: bool,
    /// The projects the caller may see; `None`: every project (an admin
    /// of every project, the admin token). Read by commands about no one
    /// project ([`Access::Signed`], #717).
    pub projects: Option<Vec<String>>,
    /// Who calls: `owner` (the admin token, the instance owner's session),
    /// a user id (a session, or a scoped token's owner); `None` when no
    /// one is known. Read by commands about the caller's own things, such
    /// as their API tokens (#807).
    pub user: Option<String>,
    /// The caller is an admin of every project, or holds the admin token
    /// (or a token the adapter checked as `admin`). Off by default.
    pub admin: bool,
    /// A person signed in to the dashboard makes the call, with no token
    /// in it. Off by default. Read by commands no token may run, such as
    /// switching a standing order on (#1090, D-234).
    pub session: bool,
}

impl Caller {
    /// May the caller see `project`?
    #[must_use]
    pub fn may_see(&self, project: &str) -> bool {
        self.projects
            .as_ref()
            .is_none_or(|p| p.iter().any(|x| x == project))
    }
}

/// Why a command did not run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// No such project.
    #[error("unknown project")]
    NotFound,
    /// The input is refused; the text says why, for the person.
    #[error("{0}")]
    Invalid(String),
    /// The numbers it needs could not be computed.
    #[error("{0}")]
    Unavailable(String),
    /// Storing the result failed.
    #[error("{0}")]
    Storage(String),
}

/// Why the commands on the S3 destination do nothing without one.
pub const NO_S3: &str = "no S3 destination is set";

/// What a command needs from the process it runs in: the stores, and the
/// cached board and timeline the server keeps.
pub trait Host: Sync {
    /// The metadata store.
    fn meta(&self) -> &Meta;
    /// The event query engine.
    fn query(&self) -> &QueryEngine;
    /// A project by id.
    fn project(&self, id: &str) -> impl Future<Output = Option<Project>> + Send;
    /// The project's latest valid feature map, with its version.
    fn feature_map(&self, project: &str) -> impl Future<Output = Option<(FeatureMap, i64)>> + Send;
    /// What Home shows for these filters (cached by the host).
    fn board(
        &self,
        project: &str,
        f: &Filters,
        map: Option<(&FeatureMap, i64)>,
    ) -> impl Future<Output = crate::Result<Board>> + Send;
    /// The whole board for these filters: [`Self::board`] and the parts
    /// computed on demand (#1198, #1318; all cached by the host).
    fn full_board(
        &self,
        project: &str,
        f: &Filters,
        map: Option<(&FeatureMap, i64)>,
    ) -> impl Future<Output = crate::Result<FullBoard>> + Send {
        async move {
            let home = self.board(project, f, map).await?;
            let q = self.query();
            let long = crate::Long::of(q, project, f, map.map(|(_, v)| v)).await;
            let aside = Box::pin(crate::board_aside(q, project, f, map, &home, &long)).await?;
            aside.all_read()?;
            let detail = crate::board_detail(q, project, f, map, &home, &aside);
            let detail = Box::pin(detail).await?;
            Ok(FullBoard::of(home, aside, detail))
        }
    }
    /// What happened in the project over the last `days` (releases first
    /// seen, changes, alerts, notes).
    fn changes(&self, project: &str, releases: &[(String, String)], days: i64) -> Vec<Change>;
    /// Compare the newest releases of the environment that are not compared
    /// yet, without waiting for them: the next `releases.list` has their
    /// better and worse counts (#1367). A host that does no work behind its
    /// pages leaves them out.
    fn compare_releases(&self, project: &str, environment: &str) {
        let _ = (project, environment);
    }
    /// The alert level of one of the project's environments (`notify` or
    /// `log`, #410), from the rules the host keeps.
    fn alert_level(&self, project: &str, env: &str) -> String;
    /// Send one alert message on every channel that serves its project
    /// and whose routing takes it (#800), and by email unless it is a
    /// message raised during quiet hours (`msg.pass`): what was tried and
    /// how it went.
    fn send_alert(
        &self,
        msg: &alert_channels::Message,
    ) -> impl Future<Output = Vec<alerts::Delivery>> + Send;
    /// Send one message on one alert channel, once (#800): what the
    /// target answered. The format is the channel kind's (the JSON body
    /// of a webhook, an ntfy message). A host without transports sends
    /// nothing and says so.
    fn send_channel(
        &self,
        channel: &openlens_meta::AlertChannel,
        msg: &alert_channels::Message,
    ) -> impl Future<Output = alert_channels::Attempt> + Send {
        let _ = (channel, msg);
        async {
            alert_channels::Attempt {
                error: Some("this host sends no alert".into()),
                ..alert_channels::Attempt::default()
            }
        }
    }
    /// The project's GitHub repository, when a repository and a token are
    /// set: recorded issues on it are followed, release findings written.
    fn github(&self, project: &str) -> Option<tickets::GitHub>;
    /// One call to GitHub's REST API (`GET`, `POST` or `PATCH` on `url`),
    /// with `token`: the answer, or why it failed (a status of 300 or more
    /// is a failure).
    fn github_call(
        &self,
        method: &str,
        url: &str,
        token: &str,
        body: Option<serde_json::Value>,
    ) -> impl Future<Output = Result<serde_json::Value, String>> + Send;
    /// Store the GitHub token every project shares, sealed: why it could
    /// not be sealed.
    fn set_github_token(&self, token: &str) -> Result<(), String>;
    /// `bytes` random bytes from the system's secure source, in hex (a new
    /// secret, such as Ask's per-project pseudonym key).
    fn random_hex(&self, bytes: usize) -> String;
    /// The data directory (where session recordings are kept).
    fn data_dir(&self) -> &std::path::Path;
    /// What the capacity derivation reads (#606, D-088): the data
    /// volume, the last measurement of the disk and the budget override.
    /// Nothing is known by default, and the floors apply.
    fn capacity_inputs(&self) -> crate::capacity::Inputs {
        crate::capacity::Inputs::default()
    }
    /// The server process's memory now (#990), when the system reports
    /// it. Unknown by default.
    fn process_memory(&self) -> Option<crate::capacity::Memory> {
        None
    }
    /// Password sign-in is on (#428): *Get started* then wants the
    /// first admin account to have a password (#777). On by default.
    fn password_login(&self) -> bool {
        true
    }
    /// What the setup reads of the instance's configuration (#779):
    /// SMTP, the S3 copy, the AI key. Nothing by default.
    fn instance_facts(&self) -> setup::InstanceFacts {
        setup::InstanceFacts::default()
    }
    /// This server's fixed public address (`https://analytics.example.com`),
    /// when one is configured: the links a background pass writes outside
    /// OpenLens (#575). None by default, and then no link is written.
    fn public_url(&self) -> Option<String> {
        None
    }
    /// Store `events` and wait until they are durable (#1130): what a
    /// write command records as an event, such as a feedback someone
    /// heard. A host without storage stores nothing and says why.
    fn store_events(
        &self,
        events: Vec<openlens_event::Event>,
    ) -> impl Future<Output = Result<(), String>> + Send {
        let _ = events;
        async { Err("this host stores no events".to_owned()) }
    }
    /// What the S3 destination holds, read from it now (#1227). A host
    /// without one says so.
    fn s3_holdings(&self) -> impl Future<Output = Result<storage::Holdings, Error>> + Send {
        async { Err(Error::Invalid(NO_S3.to_owned())) }
    }
    /// Start deleting what S3 holds under this project id that no project
    /// here reads (#1227): what it is.
    fn delete_s3_leftovers(
        &self,
        project: &str,
    ) -> impl Future<Output = Result<storage::Leftover, Error>> + Send {
        let _ = project;
        async { Err(Error::Invalid(NO_S3.to_owned())) }
    }
    /// Start bringing the days that are on S3 only back to the disk
    /// (#1227): how many.
    fn bring_cold_days_back(
        &self,
    ) -> impl Future<Output = Result<storage::ColdDays, Error>> + Send {
        async { Err(Error::Invalid(NO_S3.to_owned())) }
    }
    /// Erase what a project collected and keep the project (#1412).
    fn erase_collected(
        &self,
        project: &str,
    ) -> impl Future<Output = Result<projects::Erased, Error>> + Send {
        let _ = project;
        async { Err(Error::Invalid("this host stores no events".to_owned())) }
    }
    /// The addresses that the server's settings send the weekly digest to
    /// (#1113), for every project. Nobody by default.
    fn digest_to(&self) -> Vec<String> {
        Vec::new()
    }
    /// Whether the weekly digest can be emailed (#1446). Not by default.
    fn digest_mail(&self) -> digest::Mail {
        digest::Mail::NoServer
    }
    /// Every feature's health for the handbook (#1081, D-174), as the host
    /// keeps it for map `version`; none while it is being read, and the
    /// host then reads it in the background. None by default: the
    /// handbook then lists the map without verdicts.
    fn handbook_health(
        &self,
        project: &str,
        environment: &str,
        version: i64,
    ) -> impl Future<Output = Option<crate::handbook::Read>> + Send {
        let _ = (project, environment, version);
        async { None }
    }
    /// The default board of `project` (production, the last 7 days, no
    /// role or release, in `tz` or else UTC) when the host
    /// keeps it already, and how long it took last time (#717, D-118).
    /// Never computes it. Nothing is kept by default.
    fn cached_board(
        &self,
        project: &Project,
        tz: Option<&str>,
    ) -> impl Future<Output = portfolio::CachedBoard> + Send {
        let _ = (project, tz);
        async { portfolio::CachedBoard::default() }
    }
}

/// Something that happened in a project, on the timeline.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    /// Day (YYYY-MM-DD).
    pub day: String,
    /// `release`, `change`, `alert` or `note`.
    pub kind: String,
    /// What happened.
    pub text: String,
}
