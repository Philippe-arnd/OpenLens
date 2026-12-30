//! The addresses quoted by an error: kept without what follows `?` or `#`,
//! like the page's own ([`crate::clean_url`]). An error of a script written
//! in a page names the page itself, as the browser gives its address.
//!
//! What ends an address stays: the `:line:column` of a stack frame, which
//! source maps read, and the punctuation of the sentence around it.

use std::borrow::Cow;

use serde_json::{Map, Value};

/// Digits of a line or a column, at most: more is no position.
const MAX_DIGITS: usize = 7;

/// `text` with its addresses cut at their first `?` or `#`: those with a
/// scheme (`https://`, `wss://`, `webpack://`), and those without one that
/// have a path and go on with a named value (`/users?mail=…`). Borrowed when
/// there is nothing to cut.
///
/// `openlens_engine` groups errors stored before this rule by the same one
/// (`errors::FINGERPRINT`): change both together.
#[must_use]
pub fn without_queries(text: &str) -> Cow<'_, str> {
    let b = text.as_bytes();
    let mut out = String::new();
    let mut kept = 0;
    let mut i = 0;
    while i < b.len() {
        let end = b[i..]
            .iter()
            .position(|&c| ends_address(c))
            .map_or(b.len(), |n| i + n);
        // Every bound is next to an ASCII byte, so `get` always succeeds.
        if let Some(cut) = query(b, i, end)
            && let Some(before) = text.get(kept..cut)
        {
            out.push_str(before);
            kept = tail(b, cut + 1, end);
        }
        i = end + 1;
    }
    if kept == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(text.get(kept..).unwrap_or_default());
    Cow::Owned(out)
}

/// Cut the addresses in the texts of an `$error`. Whether one was cut.
pub(crate) fn cut_in_error(props: &mut Map<String, Value>) -> bool {
    let mut any = false;
    for key in ["$message", "$source", "$stack"] {
        if let Some(Value::String(text)) = props.get_mut(key)
            && let Cow::Owned(cut) = without_queries(text)
        {
            *text = cut;
            any = true;
        }
    }
    any
}

/// The `properties` of an `$error` stored before capture cut its addresses,
/// with them cut (D-335); `None` when there is nothing to cut, or when they
/// cannot be read.
#[must_use]
pub fn cut_in_stored_error(properties: &str) -> Option<String> {
    let mut props: Map<String, Value> = serde_json::from_str(properties).ok()?;
    cut_in_error(&mut props).then(|| Value::Object(props).to_string())
}

/// The `?` or `#` that ends the page of the address in `b[from..end]`.
fn query(b: &[u8], mut from: usize, end: usize) -> Option<usize> {
    loop {
        let at = b[from..end]
            .iter()
            .position(|c| matches!(c, b'?' | b'#'))
            .map(|n| from + n)?;
        let page = &b[from..at];
        if has_scheme(page) || (page.contains(&b'/') && names_a_value(&b[at + 1..end])) {
            return Some(at);
        }
        from = at + 1;
    }
}

/// Whether `page` holds a scheme and its `://`.
fn has_scheme(page: &[u8]) -> bool {
    let mut letter = false;
    page.iter().enumerate().any(|(i, c)| {
        if *c == b':' && letter && page[i..].starts_with(b"://") {
            return true;
        }
        let scheme = c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'-');
        letter = scheme && (letter || c.is_ascii_alphabetic());
        false
    })
}

/// Whether `query` starts with `name=value`: after a path without a scheme,
/// anything else may be a sentence or code.
fn names_a_value(query: &[u8]) -> bool {
    let name = query
        .iter()
        .take_while(|c| {
            c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'%' | b'[' | b']' | b'-')
        })
        .count();
    name > 0
        && query.get(name) == Some(&b'=')
        && query
            .get(name + 1)
            .is_some_and(|c| !matches!(c, b'=' | b'\\') && !closes(*c))
}

/// What may close the sentence or the code around an address.
fn closes(c: u8) -> bool {
    matches!(c, b')' | b']' | b'}' | b',' | b'.' | b';' | b':')
}

/// What no address holds: a browser writes these as `%20`, `%22`…
fn ends_address(c: u8) -> bool {
    c.is_ascii_whitespace() || matches!(c, b'"' | b'\'' | b'<' | b'>')
}

/// Where the text goes on after a query that starts at `from`, in an address
/// that stops at `end`: at its `:line:column`, else at the punctuation that
/// closes it.
fn tail(b: &[u8], from: usize, end: usize) -> usize {
    let closing = b[from..end]
        .iter()
        .rev()
        .take_while(|c| closes(**c) || **c == b'\\')
        .count();
    let at = end - closing;
    number(b, from, at)
        .and_then(|column| number(b, from, column))
        .unwrap_or(at)
}

/// Where the `:digits` that stop at `end` start, not before `from`.
fn number(b: &[u8], from: usize, end: usize) -> Option<usize> {
    let digits = b[from..end]
        .iter()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .count();
    let colon = end.checked_sub(digits + 1)?;
    ((1..=MAX_DIGITS).contains(&digits) && colon >= from && b[colon] == b':').then_some(colon)
}
