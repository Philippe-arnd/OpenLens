//! `invite_sent` and `invite_accepted` (#1103, D-250): who brought whom
//! into a team. The person is the inviter on the first and the invitee,
//! once signed in, on the second; an opaque [`ID`] links the two.
//!
//! The invitee's address is never stored. Both events keep a closed list
//! of properties (the SDK's own context and the invitation's id): `email`,
//! `name` or a message are dropped here, whatever the app sends, and so is
//! a page address with the invitee's in it. What every event of the app
//! says the same way ([`DIMENSIONS`]) is kept as it is: a release may be
//! named `web@1.4.2`.

use serde_json::{Map, Value};

/// A person invited a colleague.
pub const SENT: &str = "invite_sent";
/// The invited colleague signed in for the first time.
pub const ACCEPTED: &str = "invite_accepted";
/// The property with the invitation's id, the same on both events.
pub const ID: &str = "invite_id";
/// Longest invitation id kept, in bytes.
const MAX_INVITE_ID: usize = 100;

/// The SDKs' own properties, the only others kept.
const KEPT: [&str; 16] = [
    "$current_url",
    "$pathname",
    "$environment",
    "$lib",
    "$lib_version",
    "$release",
    "$build",
    "$role",
    "$account",
    "$plan",
    "$internal",
    "$flags",
    "$variants",
    "$sample",
    "$feature",
    // Whether a browsing agent sent it (#1094): capture rewrites the value.
    "$agent",
];

/// Those of [`KEPT`] that say who sent the event and from which version of
/// the app, not what the page was.
const DIMENSIONS: [&str; 7] = [
    "$environment",
    "$release",
    "$role",
    "$account",
    "$plan",
    "$flags",
    "$feature",
];

/// Whether `event` is one of the two.
#[must_use]
pub fn is_invite(event: &str) -> bool {
    event == SENT || event == ACCEPTED
}

/// Whether a value can hold an address, plain or percent-encoded.
fn has_address(s: &str) -> bool {
    s.contains('@') || s.contains("%40")
}

/// An invitation's id, when it is opaque: letters, digits, `-`, `_`, `.`
/// and `:`, so never an address.
fn id(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let ok = !s.is_empty()
        && s.len() <= MAX_INVITE_ID
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'));
    ok.then_some(s)
}

/// Keep only what the two events may hold.
pub(crate) fn clean(props: &mut Map<String, Value>) {
    let id = props.get(ID).and_then(id);
    props.retain(|k, v| {
        let k = k.as_str();
        KEPT.contains(&k)
            && match v {
                Value::String(s) => DIMENSIONS.contains(&k) || !has_address(s),
                Value::Number(_) | Value::Bool(_) => true,
                Value::Null | Value::Array(_) | Value::Object(_) => false,
            }
    });
    if let Some(id) = id {
        props.insert(ID.to_owned(), Value::String(id));
    }
}
