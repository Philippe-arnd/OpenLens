//! The forms of a channel: what they post, and what a refused one brings
//! back.

use std::collections::HashMap;

use openlens_engine::commands::Error;
use openlens_engine::commands::alert_channels as cmd;
use openlens_ui::{ChannelAddFailed, FormErrors};
use serde::Deserialize;

/// The add form. Headers are typed one per line (`Name: value`); the
/// routing fields (`route…`) land in `rest`.
#[derive(Deserialize)]
pub(crate) struct AddForm {
    #[serde(flatten)]
    pub(super) rest: HashMap<String, String>,
    pub(super) target: String,
    #[serde(default)]
    pub(super) label: String,
    #[serde(default)]
    pub(super) kind: String,
    #[serde(default)]
    pub(super) format: String,
    #[serde(default)]
    pub(super) chat_id: String,
    #[serde(default)]
    pub(super) key: String,
    #[serde(default)]
    pub(super) headers: String,
}

/// The edit form: an empty target, key or headers field keeps the stored
/// one; the two boxes remove the key or the headers.
#[derive(Deserialize)]
pub(crate) struct EditForm {
    #[serde(flatten)]
    pub(super) rest: HashMap<String, String>,
    #[serde(default)]
    pub(super) label: String,
    #[serde(default)]
    pub(super) target: String,
    #[serde(default)]
    pub(super) format: Option<String>,
    #[serde(default)]
    pub(super) chat_id: Option<String>,
    #[serde(default)]
    pub(super) key: String,
    #[serde(default)]
    pub(super) headers: String,
    #[serde(default)]
    pub(super) clear_key: Option<String>,
    #[serde(default)]
    pub(super) clear_headers: Option<String>,
}

/// A form field: none when left empty.
pub(super) fn filled(s: String) -> Option<String> {
    Some(s).filter(|v| !v.trim().is_empty())
}

/// The headers typed in a form: none when the field is empty.
pub(super) fn typed_headers(text: &str) -> Result<Option<Vec<cmd::Header>>, Error> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    cmd::parse_headers(text).map(Some).map_err(Error::Invalid)
}

/// The field of a channel's form an engine refusal is about (#1028 B2), by
/// the start of its message (`check_add`'s and `validate_config`'s);
/// none: the whole form.
pub(super) fn form_field(msg: &str) -> &'static str {
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| msg.starts_with(p));
    if starts(&["the label"]) {
        "label"
    } else if starts(&["the target", "the webhook", "ntfy"]) {
        "target"
    } else if starts(&["the key", "the signing key"])
        || (msg.starts_with("the ")
            && (msg.ends_with("needs its key") || msg.ends_with("takes no key")))
    {
        "key"
    } else if starts(&["the format", "an ntfy topic takes"]) {
        "format"
    } else if starts(&[
        "Telegram needs the chat id",
        "the chat id",
        "only Telegram takes a chat id",
    ]) {
        "chat"
    } else if starts(&[
        "at most 5 headers",
        "a header name",
        "the header ",
        "headers:",
    ]) {
        "headers"
    } else {
        ""
    }
}

/// The header names typed, one `Name:` per line: shown back after a
/// refusal, never their values (secrets).
fn header_names(text: &str) -> String {
    text.lines()
        .filter_map(|l| l.split_once(':').map(|(n, _)| n.trim()))
        .filter(|n| !n.is_empty())
        .take(20)
        .map(|n| format!("{n}: "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What was typed in a channel's form, besides its secrets.
pub(super) struct Typed {
    item: Option<i64>,
    label: String,
    format: String,
    chat_id: String,
    header_names: String,
    routing: cmd::Routing,
}

impl Typed {
    pub(super) fn add(f: &AddForm) -> Self {
        Self {
            item: None,
            label: f.label.clone(),
            format: f.format.clone(),
            chat_id: f.chat_id.clone(),
            header_names: header_names(&f.headers),
            routing: crate::alert_routing::from_form(&f.rest).unwrap_or_default(),
        }
    }

    pub(super) fn edit(id: i64, f: &EditForm) -> Self {
        Self {
            item: Some(id),
            label: f.label.clone(),
            format: f.format.clone().unwrap_or_default(),
            chat_id: f.chat_id.clone().unwrap_or_default(),
            header_names: header_names(&f.headers),
            routing: crate::alert_routing::from_form(&f.rest).unwrap_or_default(),
        }
    }

    /// What a refused form brings back (#1028 B2): the error on its field
    /// and what was typed, never the target, key or header values.
    pub(super) fn refused(self, field: &str, msg: &str) -> ChannelAddFailed {
        let id = |name: &str| openlens_ui::channel_field(self.item, name);
        let errors = if field.is_empty() {
            FormErrors::form(msg)
        } else {
            FormErrors::field(&id(field), msg)
        };
        ChannelAddFailed {
            errors: errors
                .keep(&id("label"), &self.label)
                .keep(&id("format"), &self.format)
                .keep(&id("chat"), &self.chat_id)
                .keep(&id("headers"), &self.header_names),
            item: self.item,
            routing: self.routing,
        }
    }
}
