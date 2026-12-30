//! Alert channels (#800, D-128): N webhooks and ntfy topics for the
//! instance and N per project, with inheritance, a masked target, a test
//! per channel and a delivery log per channel.
//!
//! - An **instance** channel serves every project that inherits (the
//!   default). A project's own channels add to the instance's, or replace
//!   them when the project turns inheriting off; a project upgraded with
//!   its own webhook or topic starts in *replace* mode (see
//!   `openlens_meta::alert_channels`), so nothing changes on upgrade.
//! - It applies wherever a project channel did: production, and monitored
//!   environments at their `notify` level (#410).
//! - The target (a webhook URL, an ntfy topic) works as a password: it is
//!   stored, and only its masked form ([`mask`]) is ever shown again.
//! - Each channel sends in its format (#800 PR 2): detected from the
//!   target, or picked (Slack, Discord, Teams, Google Chat, Mattermost,
//!   Telegram, ntfy, the generic signed JSON, PagerDuty, Opsgenie), with
//!   optional headers and a key ([`config`]); the request is built by pure
//!   functions ([`formats::build`]). The transport is the host's
//!   ([`Host::send_channel`]); it retries a 5xx or a timeout
//!   ([`RETRY_AFTER`]), never a 4xx.
//!
//! Without a project, the commands act on the instance's channels, which
//! is an admin's: the adapters check it, and a caller limited to some
//! projects is refused here too.

use openlens_meta::{AlertChannel, AlertDelivery, Meta};
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};

pub mod config;
pub mod formats;
pub mod incidents;
pub mod routing;
pub mod standing;

pub use config::{
    Change, Config, FORMATS, Header, SECRET_FIELDS, Shown, detect_format, parse_headers,
};
pub use routing::{FLAG_AFTER, Pass, RULE_GROUPS, Routing, Severity, rule_group};
pub use standing::{Standing, last_message, standing};

/// A webhook channel (the JSON body of Slack, Discord, Mattermost…).
pub const WEBHOOK: &str = "webhook";
/// An ntfy topic.
pub const NTFY: &str = "ntfy";

/// Seconds before each retry of a delivery that failed with a 5xx or a
/// timeout: three attempts over about five minutes.
pub const RETRY_AFTER: [u64; 2] = [60, 240];

/// The longest webhook URL or ntfy topic URL.
const MAX_TARGET: usize = 500;
/// The longest label.
const MAX_LABEL: usize = 80;
/// The longest answer excerpt kept.
pub const MAX_EXCERPT: usize = 160;

/// One message on one channel, as the host sends it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    /// The project it is about; empty for an instance test.
    pub project: String,
    /// The title line.
    pub title: String,
    /// The text.
    pub body: String,
    /// The alert rule (`down`, `traffic`, `test`…).
    pub rule: String,
    /// The incident ended.
    pub resolved: bool,
    /// Which way it goes through quiet hours (#800 PR 3): which channels
    /// take it ([`routing`]).
    pub pass: Pass,
}

/// What one delivery attempt got back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Attempt {
    /// The HTTP status, when the target answered.
    pub status: Option<u16>,
    /// Why it was not delivered (a status of 300 or more, or no answer).
    pub error: Option<String>,
    /// The start of the answer's body.
    pub excerpt: Option<String>,
    /// Nothing was sent: the request could not be built (never retried).
    #[serde(skip)]
    pub local: bool,
}

impl Attempt {
    /// Worth retrying: no answer (a timeout, a refused connection) or a
    /// 5xx. A 4xx is the request's fault and is never retried, nor a
    /// request that could not be built.
    #[must_use]
    pub fn transient(&self) -> bool {
        !self.local && self.error.is_some() && self.status.is_none_or(|s| s >= 500)
    }
}

/// The kind a target reads as: an ntfy topic name, an ntfy URL (its host
/// starts with `ntfy.`), else a webhook.
#[must_use]
pub fn detect_kind(target: &str) -> &'static str {
    let t = target.trim();
    let host = t
        .strip_prefix("https://")
        .map(|rest| rest.split(['/', '?', '#']).next().unwrap_or(""));
    match host {
        None => NTFY,
        Some(h) if h.starts_with("ntfy.") => NTFY,
        Some(_) => WEBHOOK,
    }
}

/// Check a channel before it is stored.
///
/// # Errors
/// What is wrong, for the person.
pub fn validate(kind: &str, target: &str, label: &str) -> Result<(), String> {
    if label.chars().count() > MAX_LABEL || label.chars().any(char::is_control) {
        return Err("the label: at most 80 characters, on one line".into());
    }
    if target.len() > MAX_TARGET || target.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("the target: at most 500 characters, without spaces".into());
    }
    match kind {
        WEBHOOK if target.starts_with("https://") && target.len() > "https://".len() => Ok(()),
        WEBHOOK => Err("the webhook URL starts with https://".into()),
        NTFY if target.starts_with("https://") && target.len() > "https://".len() => Ok(()),
        NTFY if !target.is_empty()
            && target.len() <= 64
            && target
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') =>
        {
            Ok(())
        }
        NTFY => {
            Err("ntfy: a topic name (letters, digits, - and _), or an https:// topic URL".into())
        }
        _ => Err("the kind is webhook or ntfy".into()),
    }
}

/// The last `n` characters of `s`.
fn tail(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}

/// What ends the host of an address.
const HOST_END: [char; 4] = ['/', '?', '#', '\\'];

/// What is shown of a target: the host and the end of the path for a
/// URL, the end of a topic name. Never the whole secret.
#[must_use]
pub fn mask(target: &str) -> String {
    let Some(rest) = target.strip_prefix("https://") else {
        // A topic on ntfy.sh: the name is the secret.
        let shown = if target.chars().count() > 6 {
            tail(target, 2)
        } else {
            String::new()
        };
        return format!("ntfy.sh/…{shown}");
    };
    let (host, path) = rest.split_at(rest.find(HOST_END).unwrap_or(rest.len()));
    // Credentials in the address are never shown.
    let host = host.rsplit('@').next().unwrap_or(host);
    let path = path.split(['?', '#']).next().unwrap_or("");
    let path = path.strip_prefix('/').unwrap_or(path);
    if path.is_empty() {
        return host.to_owned();
    }
    let shown = if path.chars().count() > 8 {
        tail(path, 4)
    } else {
        String::new()
    };
    format!("{host}/…{shown}")
}

/// An error text with the channel's target replaced by its masked form,
/// so no log line or answer carries the secret. An answer often quotes
/// only the path or the query it was asked for: they are cut out too.
#[must_use]
pub fn scrub(text: &str, target: &str) -> String {
    if target.is_empty() {
        return text.to_owned();
    }
    let mut out = text.replace(target, &mask(target));
    if let Some(rest) = target.strip_prefix("https://") {
        out = out.replace(rest, &mask(target));
        let asked = rest.split('#').next().unwrap_or(rest);
        let asked = &asked[asked.find(HOST_END).unwrap_or(asked.len())..];
        let (path, query) = asked.split_once('?').unwrap_or((asked, ""));
        for part in [asked, path, query] {
            // `/` or `/x` is no secret, and would cut any text.
            if part.len() > 4 {
                out = out.replace(part, "…");
            }
        }
    }
    out
}

/// An error text with every secret of the channel masked: its target,
/// its key and its header values.
#[must_use]
pub fn scrub_channel(text: &str, c: &AlertChannel) -> String {
    let mut out = scrub(text, &c.target);
    let cfg = Config::parse(&c.config);
    let secrets = cfg
        .key
        .iter()
        .chain(cfg.headers.iter().map(|h| &h.value))
        .filter(|s| s.len() >= 4);
    for s in secrets {
        out = out.replace(s.as_str(), "…");
    }
    out
}

/// The channels that serve a project now: its own, and the instance's
/// unless it replaced them.
#[must_use]
pub fn effective(meta: &Meta, project: &str) -> Vec<AlertChannel> {
    let mut out = meta.alert_channels(project).unwrap_or_default();
    if meta.alert_inherit(project).unwrap_or(true) {
        out.extend(meta.alert_channels("").unwrap_or_default());
    }
    out
}

/// Has the instance at least one channel?
#[must_use]
pub fn instance_has_channel(meta: &Meta) -> bool {
    meta.alert_channels("").is_ok_and(|c| !c.is_empty())
}

/// Record an attempt in the channel's log.
pub fn record(meta: &Meta, channel: i64, msg: &Message, attempt: i64, got: &Attempt) {
    let d = AlertDelivery {
        at: chrono::Utc::now().timestamp(),
        project: msg.project.clone(),
        rule: msg.rule.clone(),
        attempt,
        status: got.status.map(i64::from),
        error: got.error.clone(),
        excerpt: got.excerpt.clone(),
    };
    let _ = meta.record_alert_delivery(channel, &d);
}

/// A channel as it is shown: the target masked, with its log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelView {
    /// Id.
    pub id: i64,
    /// The project it belongs to; none for the instance's.
    pub project: Option<String>,
    /// `webhook` or `ntfy`.
    pub kind: String,
    /// The target, masked ([`mask`]).
    pub target: String,
    /// What it is for.
    pub label: String,
    /// Its format, chat id, header names and whether a key is set; never
    /// a header value or the key.
    #[serde(flatten)]
    pub delivery: Shown,
    /// In a project's list: an instance channel ("inherited from the
    /// instance").
    pub inherited: bool,
    /// It delivers this project's alerts now (an instance channel does
    /// not when the project replaced it).
    pub active: bool,
    /// Added (Unix seconds).
    pub created_at: i64,
    /// The last attempts, newest first (at most 20).
    pub log: Vec<AlertDelivery>,
    /// Messages it failed in a row, from its log; [`FLAG_AFTER`] or more
    /// flags it on the setup card and the board.
    pub failed_in_a_row: usize,
}

/// What `caller` sees of a channel. An instance channel serves several
/// projects: a caller limited to some gets the deliveries and the project
/// ids of those only.
fn view(
    meta: &Meta,
    caller: &Caller,
    c: AlertChannel,
    inherited: bool,
    active: bool,
) -> ChannelView {
    let mut delivery = config::shown(&c.kind, &c.target, &Config::parse(&c.config));
    let mut log = meta.alert_deliveries(c.id).unwrap_or_default();
    let failed_in_a_row = routing::failed_in_a_row(&log);
    log.retain(|d| caller.may_see(&d.project));
    delivery.routing.projects.retain(|p| caller.may_see(p));
    ChannelView {
        delivery,
        failed_in_a_row,
        log,
        target: mask(&c.target),
        project: (!c.project.is_empty()).then_some(c.project),
        id: c.id,
        kind: c.kind,
        label: c.label,
        inherited,
        active,
        created_at: c.created_at,
    }
}

/// Is the channel in `caller`'s list? One limited to projects the caller
/// may not see is not: without their ids it would read as serving all.
fn listed(caller: &Caller, c: &AlertChannel) -> bool {
    if !c.project.is_empty() {
        return caller.may_see(&c.project);
    }
    let served = routing::of(c).projects;
    served.is_empty() || served.iter().any(|p| caller.may_see(p))
}

/// `alert_channels.list`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listing {
    /// For a project: whether it inherits the instance's channels. None
    /// for the instance's list.
    pub inherit: Option<bool>,
    /// A project's own channels then the instance's; for the instance,
    /// its channels then every project's own.
    pub channels: Vec<ChannelView>,
}

/// The scope a command acts on: `""` for the instance (refused to a
/// caller limited to some projects), else the project's id.
async fn scope<H: Host>(host: &H, caller: &Caller, project: Option<&str>) -> Result<String, Error> {
    match project {
        None if caller.projects.is_some() => Err(Error::Invalid(
            "the instance's alert channels are changed by an admin of every project".into(),
        )),
        None => Ok(String::new()),
        Some(p) if !caller.may_see(p) => Err(Error::NotFound),
        Some(p) => host.project(p).await.map(|p| p.id).ok_or(Error::NotFound),
    }
}

/// The input of `alert_channels.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// The project; none for the instance's list.
    #[serde(default)]
    pub project: Option<String>,
}

/// `alert_channels.list`: a project's channels (its own and the
/// instance's, with whether each delivers now), or the instance's list
/// (its channels and every project's own), masked, with their log.
pub struct List;

impl Command for List {
    const NAME: &'static str = "alert_channels.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Listing;

    async fn run<H: Host>(host: &H, caller: &Caller, input: ListInput) -> Result<Listing, Error> {
        let meta = host.meta();
        if let Some(p) = input.project.as_deref() {
            let p = scope(host, caller, Some(p)).await?;
            let inherit = meta.alert_inherit(&p).unwrap_or(true);
            let mut channels: Vec<ChannelView> = meta
                .alert_channels(&p)
                .unwrap_or_default()
                .into_iter()
                .map(|c| view(meta, caller, c, false, true))
                .collect();
            channels.extend(
                meta.alert_channels("")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| listed(caller, c))
                    .map(|c| {
                        // An instance channel limited to other projects
                        // does not serve this one.
                        let serves = inherit && routing::of(&c).serves(&p);
                        view(meta, caller, c, true, serves)
                    }),
            );
            return Ok(Listing {
                inherit: Some(inherit),
                channels,
            });
        }
        let channels = meta
            .all_alert_channels()
            .unwrap_or_default()
            .into_iter()
            .filter(|c| listed(caller, c))
            .map(|c| view(meta, caller, c, false, true))
            .collect();
        Ok(Listing {
            inherit: None,
            channels,
        })
    }
}

/// The input of `alert_channels.add`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddInput {
    /// The project; none adds an instance channel (an admin's).
    #[serde(default)]
    pub project: Option<String>,
    /// The webhook URL, or the ntfy topic or topic URL.
    pub target: String,
    /// `webhook` or `ntfy`; from the format, else detected from the
    /// target, when absent.
    #[serde(default)]
    pub kind: Option<String>,
    /// What it is for (optional).
    #[serde(default)]
    pub label: String,
    /// The format ([`FORMATS`]); detected from the target when absent.
    #[serde(default)]
    pub format: Option<String>,
    /// Telegram's chat id.
    #[serde(default)]
    pub chat_id: Option<String>,
    /// Extra headers (a secret: set by a person).
    #[serde(default)]
    pub headers: Option<Vec<Header>>,
    /// The format's key (a secret: set by a person): the HMAC key of a
    /// generic webhook, a Telegram bot token, an ntfy access token, a
    /// PagerDuty routing key, an Opsgenie API key.
    #[serde(default)]
    pub key: Option<String>,
    /// Which messages it takes (#800 PR 3); absent: all, as before.
    #[serde(default)]
    pub routing: Option<Routing>,
}

/// The kind of a target: the one given, else the format's, else detected.
fn kind_for(kind: Option<&str>, format: Option<&str>, target: &str) -> String {
    match (
        kind.map(str::trim).filter(|k| !k.is_empty()),
        format.map(str::trim).filter(|f| !f.is_empty()),
    ) {
        (Some(k), _) => k.to_owned(),
        (None, Some(f)) => config::kind_of(f).to_owned(),
        (None, None) => detect_kind(target).to_owned(),
    }
}

/// The kind and the configuration of the channel `input` adds, checked
/// (`alert_channels.add`'s own checks, also run by an approval request
/// before a person approves it, #804).
///
/// # Errors
/// What is wrong, for the person.
pub fn check_add(input: &AddInput) -> Result<(String, Config), Error> {
    let target = input.target.trim();
    let kind = kind_for(input.kind.as_deref(), input.format.as_deref(), target);
    validate(&kind, target, input.label.trim()).map_err(Error::Invalid)?;
    let change = Change {
        format: input.format.clone(),
        chat_id: input.chat_id.clone(),
        headers: input.headers.clone(),
        key: input.key.clone(),
        routing: None,
    };
    // A key the format does not take is refused (`validate_config`):
    // the person meant another format.
    let cfg = config::merge(&kind, target, &Config::default(), change);
    config::validate_config(&kind, target, &cfg).map_err(Error::Invalid)?;
    Ok((kind, cfg))
}

/// `alert_channels.add`: add a channel to a project or to the instance
/// (at most 10 each). Its masked view.
pub struct Add;

impl Command for Add {
    const NAME: &'static str = "alert_channels.add";
    const ACCESS: Access = Access::Write;
    type Input = AddInput;
    type Output = ChannelView;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: AddInput,
    ) -> Result<ChannelView, Error> {
        let scope = scope(host, caller, input.project.as_deref()).await?;
        let (kind, cfg) = check_add(&input)?;
        let target = input.target.trim();
        let label = input.label.trim();
        // The routing names projects, so it is checked against the store
        // here rather than in `check_add`.
        let mut cfg = cfg;
        if let Some(r) = checked_routing(host, &scope, input.routing).await? {
            cfg.routing = r;
        }
        let meta = host.meta();
        let new = AlertChannel {
            id: 0,
            project: scope,
            kind,
            target: target.to_owned(),
            label: label.to_owned(),
            created_at: chrono::Utc::now().timestamp(),
            config: cfg.to_json(),
        };
        let id = meta.add_alert_channel(&new).map_err(|e| match e {
            openlens_meta::MetaError::Invalid(m) => Error::Invalid(m.into()),
            e => Error::Storage(e.to_string()),
        })?;
        let c = meta
            .alert_channel(id)
            .ok()
            .flatten()
            .ok_or_else(|| Error::Storage("the channel was not stored".into()))?;
        Ok(view(meta, caller, c, false, true))
    }
}

/// A routing given to an add or an update, checked for the channel's
/// scope (`""`: the instance's), with each project read as its id.
async fn checked_routing<H: Host>(
    host: &H,
    scope: &str,
    routing: Option<Routing>,
) -> Result<Option<Routing>, Error> {
    let Some(r) = routing.map(Routing::normalized) else {
        return Ok(None);
    };
    r.validate(scope.is_empty()).map_err(Error::Invalid)?;
    let mut ids = Vec::with_capacity(r.projects.len());
    for p in &r.projects {
        match host.project(p).await {
            Some(found) => ids.push(found.id),
            None => return Err(Error::Invalid(format!("routing: no project {p}"))),
        }
    }
    Ok(Some(Routing { projects: ids, ..r }.normalized()))
}

/// The channel `id` when the scope may change it: its own, or any for
/// the instance's admin.
fn owned(meta: &Meta, scope: &str, id: i64) -> Result<AlertChannel, Error> {
    match meta.alert_channel(id) {
        Ok(Some(c)) if scope.is_empty() || c.project == scope => Ok(c),
        Ok(_) => Err(Error::Invalid("no such alert channel here".into())),
        Err(e) => Err(Error::Storage(e.to_string())),
    }
}

/// The input of `alert_channels.update`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateInput {
    /// The project the channel belongs to; none for the instance's admin.
    #[serde(default)]
    pub project: Option<String>,
    /// The channel.
    pub id: i64,
    /// The new label.
    #[serde(default)]
    pub label: Option<String>,
    /// A new target; absent or empty keeps the stored one. One on another
    /// server comes with the channel's key and headers again, or removes
    /// them: the stored ones never follow it.
    #[serde(default)]
    pub target: Option<String>,
    /// The new target's kind; detected when absent.
    #[serde(default)]
    pub kind: Option<String>,
    /// A new format; `""` goes back to detection.
    #[serde(default)]
    pub format: Option<String>,
    /// A new Telegram chat id; `""` removes it.
    #[serde(default)]
    pub chat_id: Option<String>,
    /// New headers, replacing the stored ones (empty removes them);
    /// absent keeps them.
    #[serde(default)]
    pub headers: Option<Vec<Header>>,
    /// A new key; `""` removes it; absent keeps it.
    #[serde(default)]
    pub key: Option<String>,
    /// A new routing, replacing the stored one (fields left out take
    /// their default); absent keeps it.
    #[serde(default)]
    pub routing: Option<Routing>,
}

/// `alert_channels.update`: change a channel's label, or its target.
pub struct Update;

impl Command for Update {
    const NAME: &'static str = "alert_channels.update";
    const ACCESS: Access = Access::Write;
    type Input = UpdateInput;
    type Output = ChannelView;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: UpdateInput,
    ) -> Result<ChannelView, Error> {
        let scope = scope(host, caller, input.project.as_deref()).await?;
        let meta = host.meta();
        let c = owned(meta, &scope, input.id)?;
        let label = input
            .label
            .as_deref()
            .map_or(c.label.as_str(), str::trim)
            .to_owned();
        let target = input
            .target
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty());
        let format = input.format.as_deref().map(str::trim);
        let kind = match (target, input.kind.as_deref().map(str::trim), format) {
            (_, Some(k), _) if !k.is_empty() => k.to_owned(),
            (_, _, Some(f)) if !f.is_empty() => config::kind_of(f).to_owned(),
            (Some(t), _, _) => detect_kind(t).to_owned(),
            (None, _, _) => c.kind.clone(),
        };
        let target = target.unwrap_or(&c.target).to_owned();
        validate(&kind, &target, &label).map_err(Error::Invalid)?;
        let (key_given, headers_given) = (input.key.is_some(), input.headers.is_some());
        let change = Change {
            format: input.format,
            chat_id: input.chat_id,
            headers: input.headers,
            key: input.key,
            routing: checked_routing(host, &scope, input.routing).await?,
        };
        let cfg = config::merge(&kind, &target, &Config::parse(&c.config), change);
        let stored =
            (!key_given && cfg.key.is_some()) || (!headers_given && !cfg.headers.is_empty());
        if stored && !config::same_server(&c.target, &target) {
            return Err(Error::Invalid(
                "the new target is on another server, where the stored key and headers are not sent: give them again, or remove them"
                    .into(),
            ));
        }
        config::validate_config(&kind, &target, &cfg).map_err(Error::Invalid)?;
        let changed = AlertChannel {
            label,
            kind,
            target,
            config: cfg.to_json(),
            ..c
        };
        meta.update_alert_channel(&changed)
            .map_err(|e| Error::Storage(e.to_string()))?;
        let c = owned(meta, &scope, changed.id)?;
        Ok(view(meta, caller, c, false, true))
    }
}

/// The input of `alert_channels.remove` and `alert_channels.test`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChannelInput {
    /// The project; none for the instance's admin.
    #[serde(default)]
    pub project: Option<String>,
    /// The channel.
    pub id: i64,
}

/// `alert_channels.remove`: remove a channel and its log.
pub struct Remove;

impl Command for Remove {
    const NAME: &'static str = "alert_channels.remove";
    const ACCESS: Access = Access::Write;
    type Input = ChannelInput;
    type Output = ();

    async fn run<H: Host>(host: &H, caller: &Caller, input: ChannelInput) -> Result<(), Error> {
        let scope = scope(host, caller, input.project.as_deref()).await?;
        let meta = host.meta();
        let c = owned(meta, &scope, input.id)?;
        meta.delete_alert_channel(c.id)
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(())
    }
}

/// What a test sent and what came back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tested {
    /// The channel.
    pub id: i64,
    /// Its target, masked.
    pub target: String,
    /// What the target answered.
    #[serde(flatten)]
    pub attempt: Attempt,
}

/// `alert_channels.test`: one test message on one channel, once (no
/// retry), recorded in its log: the status and the start of the answer.
/// A project may test the instance channels that serve it.
pub struct Test;

impl Command for Test {
    const NAME: &'static str = "alert_channels.test";
    const ACCESS: Access = Access::Write;
    type Input = ChannelInput;
    type Output = Tested;

    async fn run<H: Host>(host: &H, caller: &Caller, input: ChannelInput) -> Result<Tested, Error> {
        let scope = scope(host, caller, input.project.as_deref()).await?;
        let meta = host.meta();
        let c = match meta.alert_channel(input.id) {
            Ok(Some(c))
                if scope.is_empty()
                    || c.project == scope
                    || (c.project.is_empty()
                        && meta.alert_inherit(&scope).unwrap_or(true)
                        && routing::of(&c).serves(&scope)) =>
            {
                c
            }
            Ok(_) => return Err(Error::Invalid("no such alert channel here".into())),
            Err(e) => return Err(Error::Storage(e.to_string())),
        };
        let name = match host.project(&scope).await {
            Some(p) => p.name,
            None => String::new(),
        };
        let msg = Message {
            title: if name.is_empty() {
                "🔔 Test alert from OpenLens".into()
            } else {
                format!("🔔 Test alert for {name}")
            },
            body: "This is a test from OpenLens: alerts reach you here.".into(),
            project: scope,
            rule: "test".into(),
            resolved: false,
            pass: Pass::Now,
        };
        let got = host.send_channel(&c, &msg).await;
        record(meta, c.id, &msg, 1, &got);
        Ok(Tested {
            id: c.id,
            target: mask(&c.target),
            attempt: got,
        })
    }
}

/// The input of `alert_channels.inherit`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InheritInput {
    /// The project.
    pub project: String,
    /// Use the instance's channels next to the project's own (`true`), or
    /// only the project's own (`false`: with none, no webhook or ntfy).
    pub inherit: bool,
}

/// `alert_channels.inherit`: whether a project's alerts also go to the
/// instance's channels, or only to its own.
pub struct SetInherit;

impl Command for SetInherit {
    const NAME: &'static str = "alert_channels.inherit";
    const ACCESS: Access = Access::Write;
    type Input = InheritInput;
    type Output = bool;

    async fn run<H: Host>(host: &H, caller: &Caller, input: InheritInput) -> Result<bool, Error> {
        let p = scope(host, caller, Some(&input.project)).await?;
        host.meta()
            .set_alert_inherit(&p, input.inherit)
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(input.inherit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_is_never_shown_whole() {
        // Credentials in the address: `user:pw`, then the host.
        let with_credentials = format!(
            "https://user:pw{}ntfy.example.org/my-private-topic",
            char::from(64)
        );
        for secret in [
            "https://hooks.slack.com/services/T000/B000/abcdefghijkl",
            with_credentials.as_str(),
            "my-private-topic",
        ] {
            let shown = mask(secret);
            assert!(!shown.contains(secret), "{shown}");
            assert!(shown.len() < secret.len(), "{shown}");
            assert!(!shown.contains("pw"), "{shown}");
        }
        assert!(
            mask("https://hooks.slack.com/services/T0/B0/xyz123").starts_with("hooks.slack.com/")
        );
        let err = "error sending to https://hooks.slack.com/services/T0/B0/xyz123: timeout";
        assert!(!scrub(err, "https://hooks.slack.com/services/T0/B0/xyz123").contains("T0/B0"));
    }

    #[test]
    fn a_secret_after_the_host_is_masked_whatever_separates_them() {
        for (target, answer) in [
            (
                "https://hooks.example.com?token=S3CRET",
                "GET /?token=S3CRET",
            ),
            (
                "https://hooks.example.com/?token=S3CRET",
                "no ?token=S3CRET",
            ),
            (
                "https://hooks.example.com#S3CRET",
                "at hooks.example.com#S3CRET",
            ),
            (
                "https://hooks.example.com/in/S3CRET/x",
                "Cannot POST /in/S3CRET/x",
            ),
            (
                "https://hooks.example.com/in?token=S3CRET",
                "/in?token=S3CRET: no",
            ),
        ] {
            let shown = mask(target);
            assert!(shown.starts_with("hooks.example.com"), "{shown}");
            assert!(!shown.contains("S3CRET"), "{shown}");
            let scrubbed = scrub(answer, target);
            assert!(!scrubbed.contains("S3CRET"), "{scrubbed}");
        }
        let kept = "HTTP 404: no such hook";
        assert_eq!(scrub(kept, "https://hooks.example.com/"), kept);
    }

    #[test]
    fn the_kind_is_detected_and_targets_are_checked() {
        assert_eq!(detect_kind("ops-alerts"), NTFY);
        assert_eq!(detect_kind("https://ntfy.example.org/ops"), NTFY);
        assert_eq!(detect_kind("https://hooks.slack.com/x"), WEBHOOK);
        assert!(validate(WEBHOOK, "http://hooks.example/x", "").is_err());
        assert!(validate(NTFY, "my topic", "").is_err());
        assert!(validate(NTFY, "ops-alerts", "phone").is_ok());
        assert!(validate(WEBHOOK, "https://hooks.example/x", "a\nb").is_err());
    }

    #[test]
    fn only_a_timeout_or_a_5xx_is_retried() {
        let got = |status, error: bool| Attempt {
            status,
            error: error.then(|| "failed".into()),
            excerpt: None,
            local: false,
        };
        assert!(got(None, true).transient());
        assert!(got(Some(503), true).transient());
        assert!(!got(Some(404), true).transient());
        assert!(!got(Some(200), false).transient());
        let unbuilt = Attempt {
            local: true,
            ..got(None, true)
        };
        assert!(
            !unbuilt.transient(),
            "a request that could not be built is not retried"
        );
    }
}
