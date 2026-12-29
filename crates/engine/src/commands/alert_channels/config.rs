//! A channel's format, headers and key (#800 PR 2, D-128 "Formats").
//!
//! The format is detected from the target unless the person picked one.
//! The key is the format's credential: the HMAC key of a generic webhook,
//! a Telegram bot token, an ntfy access token, a PagerDuty routing key or
//! an Opsgenie API key. Header values and the key are secrets: stored in
//! the channel's `config` and never shown again, only whether they are
//! set ([`Shown`]). An agent never sets them (only a person does, in the
//! dashboard or with the API): see [`SECRET_FIELDS`].

use serde::{Deserialize, Serialize};

use super::routing::Routing;
use super::{NTFY, WEBHOOK};

/// Slack incoming webhook: a header and a section block.
pub const SLACK: &str = "slack";
/// Discord webhook: an embed.
pub const DISCORD: &str = "discord";
/// Microsoft Teams, a Workflows webhook: an Adaptive Card.
pub const TEAMS: &str = "teams";
/// Google Chat incoming webhook.
pub const GOOGLE_CHAT: &str = "google_chat";
/// Mattermost or Rocket.Chat incoming webhook.
pub const MATTERMOST: &str = "mattermost";
/// Telegram Bot API `sendMessage`.
pub const TELEGRAM: &str = "telegram";
/// ntfy, on ntfy.sh or a self-hosted server.
pub const NTFY_FORMAT: &str = NTFY;
/// OpenLens's own JSON body, versioned, signed when a key is set.
pub const GENERIC: &str = "generic";
/// PagerDuty Events API v2: trigger, then resolve on the same key.
pub const PAGERDUTY: &str = "pagerduty";
/// Opsgenie Alert API: create, then close on the same alias.
pub const OPSGENIE: &str = "opsgenie";

/// Every format, in the order the forms list them.
pub const FORMATS: [&str; 10] = [
    SLACK,
    DISCORD,
    TEAMS,
    GOOGLE_CHAT,
    MATTERMOST,
    TELEGRAM,
    NTFY_FORMAT,
    GENERIC,
    PAGERDUTY,
    OPSGENIE,
];

/// The input fields that carry a secret: a person sets them, never an
/// agent (the MCP tool refuses them, and #804's approvals leave them out).
pub const SECRET_FIELDS: [&str; 2] = ["headers", "key"];

/// Headers per channel, at most.
const MAX_HEADERS: usize = 5;
/// The longest header value or key.
const MAX_SECRET: usize = 1000;
/// Headers a channel may not set: the transport's own, and the signature.
const RESERVED: [&str; 6] = [
    "host",
    "content-length",
    "content-type",
    "transfer-encoding",
    "connection",
    "x-openlens-signature",
];

/// One extra header sent with every message (`Authorization: Bearer …`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    /// Its name.
    pub name: String,
    /// Its value: a secret.
    pub value: String,
}

/// What a channel stores besides its target. Holds secrets: it is stored
/// as JSON in the channel's `config` and never sent back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// The format the person picked; none: detected from the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Telegram's chat id (not a secret).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    /// Extra headers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Header>,
    /// The format's credential (see the module).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Which messages the channel takes (#800 PR 3); not a secret.
    #[serde(default, skip_serializing_if = "Routing::is_default")]
    pub routing: Routing,
}

impl Config {
    /// The stored config; an unreadable one reads as empty.
    #[must_use]
    pub fn parse(stored: &str) -> Self {
        serde_json::from_str(stored).unwrap_or_default()
    }

    /// The JSON to store.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// What is shown of a config: the format, whether it was detected, the
/// chat id, the header names and whether a key is set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Shown {
    /// The format messages are sent in.
    pub format: String,
    /// Detected from the target (the person picked none).
    pub detected: bool,
    /// Telegram's chat id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    /// The names of the extra headers; their values are never shown.
    pub headers: Vec<String>,
    /// A key is stored (never shown).
    pub key_set: bool,
    /// Which messages it takes.
    pub routing: Routing,
}

/// What is shown of a channel's config.
#[must_use]
pub fn shown(kind: &str, target: &str, cfg: &Config) -> Shown {
    Shown {
        format: format_of(kind, target, cfg).to_owned(),
        detected: cfg.format.is_none(),
        chat_id: cfg.chat_id.clone(),
        headers: cfg.headers.iter().map(|h| h.name.clone()).collect(),
        key_set: cfg.key.is_some(),
        routing: cfg.routing.clone(),
    }
}

/// The host of an https:// target, lowercase, without credentials or
/// port, and its path; none for an ntfy topic name.
pub(crate) fn host_path(target: &str) -> Option<(String, &str)> {
    let rest = target.trim().strip_prefix("https://")?;
    let (host, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    Some((host.to_ascii_lowercase(), path))
}

/// The server a target is on: its host, lowercase, and its port (ntfy.sh
/// for a topic name); none when no host can be read.
fn server(target: &str) -> Option<(String, &str)> {
    let Some(rest) = target.trim().strip_prefix("https://") else {
        return Some(("ntfy.sh".into(), "443"));
    };
    let host = rest.split(['/', '?', '#', '\\']).next().unwrap_or(rest);
    let host = host.rsplit('@').next().unwrap_or(host);
    let (host, port) = match host.rsplit_once(':') {
        Some((h, "")) => (h, "443"),
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => (h, p),
        _ => (host, "443"),
    };
    (!host.is_empty()).then(|| (host.to_ascii_lowercase(), port))
}

/// Are two targets on the same server? The secrets given for one are only
/// ever sent there.
pub(crate) fn same_server(a: &str, b: &str) -> bool {
    server(a).is_some_and(|s| Some(s) == server(b))
}

/// The format a target reads as, from public documentation of each
/// service's webhook address.
#[must_use]
pub fn detect_format(kind: &str, target: &str) -> &'static str {
    if kind == NTFY {
        return NTFY_FORMAT;
    }
    let Some((host, path)) = host_path(target) else {
        return NTFY_FORMAT;
    };
    let path = path.split(['?', '#']).next().unwrap_or("");
    match host.as_str() {
        "hooks.slack.com" | "hooks.slack-gov.com" => SLACK,
        // Discord's Slack-compatible address takes Slack's body.
        "discord.com" | "discordapp.com" if path.ends_with("/slack") => SLACK,
        "discord.com" | "discordapp.com" if path.starts_with("/api/webhooks/") => DISCORD,
        "chat.googleapis.com" => GOOGLE_CHAT,
        "api.telegram.org" => TELEGRAM,
        "events.pagerduty.com" => PAGERDUTY,
        "api.opsgenie.com" | "api.eu.opsgenie.com" => OPSGENIE,
        h if h.ends_with(".logic.azure.com") => TEAMS,
        h if h.starts_with("ntfy.") => NTFY_FORMAT,
        _ if path.starts_with("/hooks/") => MATTERMOST,
        _ => GENERIC,
    }
}

/// The format a channel sends in: the one picked, else the detected one.
#[must_use]
pub fn format_of<'a>(kind: &str, target: &str, cfg: &'a Config) -> &'a str {
    match cfg.format.as_deref() {
        Some(f) => f,
        None => detect_format(kind, target),
    }
}

/// The kind (transport) of a format: ntfy, or a webhook.
#[must_use]
pub fn kind_of(format: &str) -> &'static str {
    if format == NTFY_FORMAT { NTFY } else { WEBHOOK }
}

/// Does the format take a key, and must it have one?
fn key_use(format: &str) -> (bool, bool) {
    match format {
        TELEGRAM | PAGERDUTY | OPSGENIE => (true, true),
        GENERIC | NTFY_FORMAT => (true, false),
        _ => (false, false),
    }
}

/// Does the format take a key at all?
#[must_use]
pub fn takes_key(format: &str) -> bool {
    key_use(format).0
}

fn visible(s: &str) -> bool {
    s.chars().all(|c| c == ' ' || c.is_ascii_graphic())
}

/// Read headers typed one per line as `Name: value`; blank lines are
/// skipped.
///
/// # Errors
/// The first line that is not `Name: value`.
pub fn parse_headers(text: &str) -> Result<Vec<Header>, String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| match l.split_once(':') {
            Some((n, v)) if !n.trim().is_empty() => Ok(Header {
                name: n.trim().to_owned(),
                value: v.trim().to_owned(),
            }),
            _ => Err("headers: one per line, as Name: value".to_owned()),
        })
        .collect()
}

/// Check a config against its channel's kind and target.
///
/// # Errors
/// What is wrong, for the person.
pub fn validate_config(kind: &str, target: &str, cfg: &Config) -> Result<(), String> {
    if let Some(f) = cfg.format.as_deref() {
        if !FORMATS.contains(&f) {
            return Err(format!("the format is one of: {}", FORMATS.join(", ")));
        }
        if kind_of(f) != kind {
            return Err("an ntfy topic takes the ntfy format, a webhook any other".into());
        }
    }
    let format = format_of(kind, target, cfg);
    if cfg.headers.len() > MAX_HEADERS {
        return Err("at most 5 headers".into());
    }
    for h in &cfg.headers {
        let name_ok = !h.name.is_empty()
            && h.name.len() <= 64
            && h.name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !name_ok {
            return Err("a header name: letters, digits, - and _, at most 64".into());
        }
        if RESERVED.contains(&h.name.to_ascii_lowercase().as_str()) {
            return Err(format!("the header {} is set by OpenLens", h.name));
        }
        if h.value.is_empty() || h.value.len() > MAX_SECRET || !visible(&h.value) {
            return Err(format!(
                "the header {}: a value of at most 1000 printable characters",
                h.name
            ));
        }
    }
    let (takes, needs) = key_use(format);
    match cfg.key.as_deref() {
        None if needs => return Err(format!("the {format} format needs its key")),
        Some(_) if !takes => return Err(format!("the {format} format takes no key")),
        Some(k) if k.is_empty() || k.len() > MAX_SECRET || k.contains(' ') || !visible(k) => {
            return Err("the key: at most 1000 printable characters, without spaces".into());
        }
        Some(k) if format == GENERIC && k.len() < 16 => {
            return Err("the signing key: at least 16 characters".into());
        }
        _ => {}
    }
    match (format, cfg.chat_id.as_deref()) {
        (TELEGRAM, None) => Err("Telegram needs the chat id".into()),
        (TELEGRAM, Some(c)) => {
            let num = c.strip_prefix('-').unwrap_or(c);
            let name = c.strip_prefix('@').unwrap_or("");
            let ok =
                (!num.is_empty() && num.len() <= 20 && num.bytes().all(|b| b.is_ascii_digit()))
                    || (!name.is_empty()
                        && name.len() <= 64
                        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
            if ok {
                Ok(())
            } else {
                Err("the chat id: a number, or @channelname".into())
            }
        }
        (_, Some(_)) => Err("only Telegram takes a chat id".into()),
        (_, None) => Ok(()),
    }
}

/// The changes an add or an update asks for, before they are merged with
/// the stored config.
#[derive(Debug, Clone, Default)]
pub struct Change {
    /// A format; `""` goes back to detection.
    pub format: Option<String>,
    /// A chat id; `""` removes it.
    pub chat_id: Option<String>,
    /// New headers (they replace the stored ones; empty removes them).
    pub headers: Option<Vec<Header>>,
    /// A new key; `""` removes it.
    pub key: Option<String>,
    /// A new routing, replacing the stored one; absent keeps it.
    pub routing: Option<Routing>,
}

/// The stored config with a change applied. When the format changes, a
/// stored key or chat id the new format does not use is dropped.
#[must_use]
pub fn merge(kind: &str, target: &str, old: &Config, ch: Change) -> Config {
    let opt = |v: Option<String>, keep: &Option<String>| match v {
        Some(s) if s.trim().is_empty() => None,
        Some(s) => Some(s.trim().to_owned()),
        None => keep.clone(),
    };
    let key_given = ch.key.is_some();
    let chat_given = ch.chat_id.is_some();
    let mut cfg = Config {
        format: opt(ch.format, &old.format),
        chat_id: opt(ch.chat_id, &old.chat_id),
        headers: ch.headers.unwrap_or_else(|| old.headers.clone()),
        key: opt(ch.key, &old.key),
        routing: ch.routing.unwrap_or_else(|| old.routing.clone()),
    };
    let format = format_of(kind, target, &cfg).to_owned();
    if !key_given && !takes_key(&format) {
        cfg.key = None;
    }
    if !chat_given && format != TELEGRAM {
        cfg.chat_id = None;
    }
    cfg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_service_is_recognised_from_its_address() {
        let cases = [
            ("https://hooks.slack.com/services/T0/B0/x", SLACK),
            ("https://discord.com/api/webhooks/1/abc", DISCORD),
            ("https://discord.com/api/webhooks/1/abc/slack", SLACK),
            (
                "https://prod-01.westeurope.logic.azure.com:443/workflows/x",
                TEAMS,
            ),
            (
                "https://chat.googleapis.com/v1/spaces/A/messages?key=k",
                GOOGLE_CHAT,
            ),
            ("https://chat.example.org/hooks/abc123", MATTERMOST),
            ("https://api.telegram.org", TELEGRAM),
            ("https://events.pagerduty.com/v2/enqueue", PAGERDUTY),
            ("https://api.eu.opsgenie.com", OPSGENIE),
            ("https://ntfy.example.org/ops", NTFY_FORMAT),
            ("https://example.org/openlens", GENERIC),
        ];
        for (target, want) in cases {
            let kind = super::super::detect_kind(target);
            assert_eq!(detect_format(kind, target), want, "{target}");
        }
        assert_eq!(detect_format(NTFY, "ops-alerts"), NTFY_FORMAT);
    }

    #[test]
    fn a_server_is_its_host_and_port_and_nothing_else() {
        let at = char::from(64);
        let hook = "https://hooks.example.com/a";
        for same in [
            "https://hooks.example.com/b?c=d".to_owned(),
            "https://HOOKS.example.com:443/a".to_owned(),
            format!("https://user:pw{at}hooks.example.com/a"),
        ] {
            assert!(same_server(hook, &same), "{same}");
        }
        for other in [
            "https://hooks.example.org/a".to_owned(),
            "https://hooks.example.com:8443/a".to_owned(),
            "https://hooks.example.com.example.org/a".to_owned(),
            format!("https://hooks.example.com{at}example.org/a"),
            format!("https://example.org\\{at}hooks.example.com/a"),
            format!("https://example.org?{at}hooks.example.com/a"),
            "ops-alerts".to_owned(),
            "https:///a".to_owned(),
        ] {
            assert!(!same_server(hook, &other), "{other}");
        }
        assert!(same_server("ops-alerts", "https://ntfy.sh/other"));
    }

    #[test]
    fn a_format_gets_the_key_and_headers_it_needs_and_nothing_else() {
        let pd = "https://events.pagerduty.com/v2/enqueue";
        let none = Config::default();
        assert!(
            validate_config(WEBHOOK, pd, &none).is_err(),
            "no routing key"
        );
        let keyed = Config {
            key: Some("R0UT1NGKEY".into()),
            ..Config::default()
        };
        assert!(validate_config(WEBHOOK, pd, &keyed).is_ok());
        let slack = "https://hooks.slack.com/services/x";
        assert!(
            validate_config(WEBHOOK, slack, &keyed).is_err(),
            "Slack takes no key"
        );
        let tg = Config {
            key: Some("123:abc".into()),
            chat_id: Some("-1001".into()),
            ..Config::default()
        };
        assert!(validate_config(WEBHOOK, "https://api.telegram.org", &tg).is_ok());
        let bad_chat = Config {
            chat_id: Some("1; drop".into()),
            ..tg.clone()
        };
        assert!(validate_config(WEBHOOK, "https://api.telegram.org", &bad_chat).is_err());
        let short_hmac = Config {
            key: Some("short".into()),
            ..Config::default()
        };
        assert!(validate_config(WEBHOOK, "https://example.org/x", &short_hmac).is_err());
        let reserved = Config {
            headers: vec![Header {
                name: "Content-Type".into(),
                value: "text/plain".into(),
            }],
            ..Config::default()
        };
        assert!(validate_config(WEBHOOK, slack, &reserved).is_err());
        let injected = Config {
            headers: vec![Header {
                name: "Authorization".into(),
                value: "Bearer x\r\nX-Evil: 1".into(),
            }],
            ..Config::default()
        };
        assert!(validate_config(WEBHOOK, slack, &injected).is_err());
        let wrong_kind = Config {
            format: Some(SLACK.into()),
            ..Config::default()
        };
        assert!(validate_config(NTFY, "ops", &wrong_kind).is_err());
    }

    #[test]
    fn headers_are_read_one_per_line_and_secrets_survive_an_update_that_omits_them() {
        let h = parse_headers("Authorization: Bearer abc:def\n\nX-Team: ops").unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].value, "Bearer abc:def");
        assert!(parse_headers("no colon").is_err());
        let target = "https://example.org/x";
        let old = Config {
            key: Some("a-long-enough-signing-key".into()),
            headers: h,
            ..Config::default()
        };
        let kept = merge(WEBHOOK, target, &old, Change::default());
        assert_eq!(kept, old);
        let removed = Change {
            key: Some(String::new()),
            ..Change::default()
        };
        assert!(merge(WEBHOOK, target, &old, removed).key.is_none());
        let to_slack = Change {
            format: Some(SLACK.into()),
            ..Change::default()
        };
        let moved = merge(WEBHOOK, target, &old, to_slack);
        assert!(moved.key.is_none(), "Slack uses no key: it is dropped");
        assert!(validate_config(WEBHOOK, target, &moved).is_ok());
    }
}
