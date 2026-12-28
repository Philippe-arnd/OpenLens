//! The request each format sends (#800 PR 2): pure functions from a
//! channel and a message to an [`Outgoing`] request, which the host sends
//! as it is. Chat services here; ntfy, the generic signed body and the
//! incident services (PagerDuty, Opsgenie) in [`super::incidents`].
//!
//! Each body was written from the service's public documentation (see
//! `docs/clean-room.md`), and stays within its published limits by
//! cutting long texts.

use chrono::{DateTime, Utc};
use openlens_meta::AlertChannel;
use serde_json::{Value, json};

use super::Message;
use super::config::{
    Config, DISCORD, GENERIC, GOOGLE_CHAT, MATTERMOST, NTFY_FORMAT, OPSGENIE, PAGERDUTY, SLACK,
    TEAMS, TELEGRAM, format_of,
};
use super::incidents;

/// One HTTP request, ready to send: always a POST.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    /// Where.
    pub url: String,
    /// The headers, `Content-Type` included.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

impl Outgoing {
    /// A JSON request to `url`.
    pub(crate) fn json(url: String, body: &Value) -> Self {
        Self {
            url,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: serde_json::to_vec(body).unwrap_or_default(),
        }
    }
}

/// At most `n` characters of `s`, with `…` when cut.
pub(crate) fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(n.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// `msg` as a chat service shows it literally. Its words may come from the
/// app's pages (an error's message): a zero-width space after `<`, `@` and
/// `]` keeps them from being read as a mention or a named link.
fn literal(msg: &Message) -> Message {
    let shown = |s: &str| {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            out.push(c);
            if matches!(c, '<' | '@' | ']') {
                out.push('\u{200B}');
            }
        }
        out
    };
    Message {
        title: shown(&msg.title),
        body: shown(&msg.body),
        ..msg.clone()
    }
}

/// The title then the text, on two lines.
fn plain(msg: &Message) -> String {
    format!("{}\n{}", msg.title, msg.body)
}

/// The request for one message on one channel, in its format, with its
/// extra headers.
///
/// # Errors
/// The channel lacks what its format needs (a key, a chat id): checked
/// when it is stored, so only a damaged store gets here.
pub fn build(c: &AlertChannel, msg: &Message, now: DateTime<Utc>) -> Result<Outgoing, String> {
    let cfg = Config::parse(&c.config);
    let target = c.target.trim();
    let chat = literal(msg);
    let mut out = match format_of(&c.kind, target, &cfg) {
        SLACK => slack(target, &chat),
        DISCORD => discord(target, &chat, now),
        TEAMS => teams(target, &chat),
        GOOGLE_CHAT => Outgoing::json(target.to_owned(), &json!({ "text": plain(&chat) })),
        MATTERMOST => Outgoing::json(target.to_owned(), &json!({ "text": plain(&chat) })),
        TELEGRAM => telegram(target, &chat, &cfg)?,
        NTFY_FORMAT => incidents::ntfy(target, msg, &cfg),
        PAGERDUTY => incidents::pagerduty(target, msg, &cfg)?,
        OPSGENIE => incidents::opsgenie(target, msg, &cfg)?,
        GENERIC => incidents::generic(target, msg, &cfg, now),
        other => return Err(format!("unknown format {other}")),
    };
    for h in &cfg.headers {
        out.headers.push((h.name.clone(), h.value.clone()));
    }
    Ok(out)
}

/// Slack: `text` (the notification's fallback) and blocks: a header (at
/// most 150 characters, plain text) and a section.
fn slack(target: &str, msg: &Message) -> Outgoing {
    Outgoing::json(
        target.to_owned(),
        &json!({
            "text": plain(msg),
            "blocks": [
                { "type": "header", "text": { "type": "plain_text", "text": cut(&msg.title, 150) } },
                { "type": "section", "text": { "type": "plain_text", "text": cut(&msg.body, 2900) } },
            ],
        }),
    )
}

/// The colour of an embed: green when resolved, blue for a test, else red.
fn colour(msg: &Message) -> u32 {
    match (msg.resolved, msg.rule.as_str()) {
        (true, _) => 0x1E8E3E,
        (false, "test") => 0x1A73E8,
        _ => 0xD93025,
    }
}

/// Discord: one embed (title at most 256 characters, description 4096).
fn discord(target: &str, msg: &Message, now: DateTime<Utc>) -> Outgoing {
    Outgoing::json(
        target.to_owned(),
        &json!({
            "embeds": [{
                "title": cut(&msg.title, 256),
                "description": cut(&msg.body, 4096),
                "color": colour(msg),
                "timestamp": now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            }],
        }),
    )
}

/// Microsoft Teams, a Workflows webhook: a message with one Adaptive Card.
fn teams(target: &str, msg: &Message) -> Outgoing {
    Outgoing::json(
        target.to_owned(),
        &json!({
            "type": "message",
            "attachments": [{
                "contentType": "application/vnd.microsoft.card.adaptive",
                "contentUrl": null,
                "content": {
                    "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                    "type": "AdaptiveCard",
                    "version": "1.2",
                    "body": [
                        { "type": "TextBlock", "text": msg.title, "weight": "Bolder", "size": "Medium", "wrap": true },
                        { "type": "TextBlock", "text": msg.body, "wrap": true },
                    ],
                },
            }],
        }),
    )
}

/// The scheme and host of a target (`https://api.telegram.org`), for
/// the services whose path OpenLens writes.
pub(crate) fn origin(target: &str) -> String {
    let rest = target.strip_prefix("https://").unwrap_or(target);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    format!("https://{host}")
}

/// Telegram: `sendMessage` with the bot token and the chat id, plain
/// text, no link preview.
fn telegram(target: &str, msg: &Message, cfg: &Config) -> Result<Outgoing, String> {
    let token = cfg.key.as_deref().ok_or("Telegram needs the bot token")?;
    let chat = cfg.chat_id.as_deref().ok_or("Telegram needs the chat id")?;
    Ok(Outgoing::json(
        format!("{}/bot{token}/sendMessage", origin(target)),
        &json!({
            "chat_id": chat,
            "text": cut(&plain(msg), 4000),
            "link_preview_options": { "is_disabled": true },
        }),
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn channel(target: &str, cfg: &Config) -> AlertChannel {
        AlertChannel {
            id: 1,
            project: "p".into(),
            kind: super::super::detect_kind(target).into(),
            target: target.into(),
            label: String::new(),
            created_at: 0,
            config: cfg.to_json(),
        }
    }

    pub(crate) fn message(resolved: bool) -> Message {
        Message {
            project: "journal".into(),
            title: "🔴 Journal is down".into(),
            body: "https://journal.example: HTTP 502".into(),
            rule: "down".into(),
            resolved,
            ..Message::default()
        }
    }

    pub(crate) fn body(o: &Outgoing) -> Value {
        serde_json::from_slice(&o.body).unwrap()
    }

    fn sent(target: &str, cfg: &Config) -> Outgoing {
        build(&channel(target, cfg), &message(false), Utc::now()).unwrap()
    }

    #[test]
    fn chat_services_get_their_own_shape() {
        let none = Config::default();
        let s = body(&sent("https://hooks.slack.com/services/T/B/x", &none));
        assert_eq!(s["blocks"][0]["type"], "header");
        assert!(s["text"].as_str().unwrap().contains("down"));
        let d = body(&sent("https://discord.com/api/webhooks/1/t", &none));
        assert!(d["embeds"][0]["title"].as_str().unwrap().contains("down"));
        assert!(d.get("content").is_none());
        let t = body(&sent(
            "https://x.westeurope.logic.azure.com/workflows/1",
            &none,
        ));
        assert_eq!(
            t["attachments"][0]["contentType"],
            "application/vnd.microsoft.card.adaptive"
        );
        let g = body(&sent(
            "https://chat.googleapis.com/v1/spaces/A/messages",
            &none,
        ));
        assert!(g["text"].as_str().unwrap().contains("HTTP 502"));
    }

    #[test]
    fn the_app_s_words_make_no_mention_and_no_named_link() {
        let m = Message {
            body: "<users/all> <!channel> @all [Sign in](https://x.example)".into(),
            ..message(false)
        };
        for target in [
            "https://chat.googleapis.com/v1/spaces/A/messages",
            "https://mattermost.example/hooks/abc",
            "https://hooks.slack.com/services/T/B/x",
            "https://discord.com/api/webhooks/1/t",
            "https://x.westeurope.logic.azure.com/workflows/1",
        ] {
            let o = build(&channel(target, &Config::default()), &m, Utc::now()).unwrap();
            let sent = body(&o).to_string();
            for markup in ["<users", "<!channel", "@all", "](http"] {
                assert!(!sent.contains(markup), "{markup}: {sent}");
            }
            assert!(sent.contains("Sign in") && sent.contains("https://x.example"));
        }
    }

    #[test]
    fn telegram_carries_the_token_in_the_path_and_the_chat_in_the_body() {
        let cfg = Config {
            key: Some("123:SECRET".into()),
            chat_id: Some("-100".into()),
            ..Config::default()
        };
        let o = sent("https://api.telegram.org/ignored", &cfg);
        assert!(o.url.ends_with("/bot123:SECRET/sendMessage"), "{}", o.url);
        assert!(!o.url.contains("ignored"));
        assert_eq!(body(&o)["chat_id"], "-100");
        // Telegram reads `@name` as a mention in plain text too.
        let m = Message {
            body: "hello @somebody".into(),
            ..message(false)
        };
        let o = build(&channel("https://api.telegram.org", &cfg), &m, Utc::now()).unwrap();
        let text = body(&o)["text"].to_string();
        assert!(!text.contains("@somebody"), "{text}");
        assert!(text.contains("somebody"), "{text}");
    }

    #[test]
    fn long_texts_are_cut_to_the_services_limits_and_extra_headers_follow() {
        let long = Message {
            title: "t".repeat(500),
            body: "b".repeat(9000),
            ..message(false)
        };
        let cfg = Config {
            headers: vec![super::super::config::Header {
                name: "Authorization".into(),
                value: "Bearer abc".into(),
            }],
            ..Config::default()
        };
        let o = build(
            &channel("https://discord.com/api/webhooks/1/t", &cfg),
            &long,
            Utc::now(),
        )
        .unwrap();
        let b = body(&o);
        assert!(b["embeds"][0]["title"].as_str().unwrap().chars().count() <= 256);
        assert!(
            b["embeds"][0]["description"]
                .as_str()
                .unwrap()
                .chars()
                .count()
                <= 4096
        );
        assert!(
            o.headers
                .iter()
                .any(|(n, v)| n == "Authorization" && v == "Bearer abc")
        );
        let slack = build(
            &channel("https://hooks.slack.com/services/x", &Config::default()),
            &long,
            Utc::now(),
        )
        .unwrap();
        let sb = body(&slack);
        assert!(
            sb["blocks"][0]["text"]["text"]
                .as_str()
                .unwrap()
                .chars()
                .count()
                <= 150
        );
    }
}
