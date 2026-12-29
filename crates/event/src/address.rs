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

/// `text` with its `http` and `https` addresses cut at their first `?` or
/// `#`; borrowed when there is nothing to cut.
///
/// `openlens_engine` groups errors stored before this rule by the same one
/// (`errors::FINGERPRINT`): change both together.
#[must_use]
pub fn without_queries(text: &str) -> Cow<'_, str> {
    let b = text.as_bytes();
    let mut out = String::new();
    let mut kept = 0;
    let mut i = 0;
    while let Some(start) = next_address(b, i) {
        let end = b[start..]
            .iter()
            .position(|&c| ends_address(c))
            .map_or(b.len(), |n| start + n);
        if let Some(cut) = b[start..end]
            .iter()
            .position(|c| matches!(c, b'?' | b'#'))
            .map(|n| start + n)
            // Every bound is next to an ASCII byte, so `get` always succeeds.
            && let Some(before) = text.get(kept..cut)
        {
            out.push_str(before);
            kept = tail(b, cut + 1, end);
        }
        i = end;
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

/// Where the next address goes on after its `://`, from `from`.
fn next_address(b: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while let Some(colon) = b[i..].iter().position(|&c| c == b':').map(|n| i + n) {
        let scheme = |s: &[u8]| {
            colon
                .checked_sub(s.len())
                .and_then(|at| b.get(at..colon))
                .is_some_and(|w| w.eq_ignore_ascii_case(s))
        };
        if b[colon..].starts_with(b"://") && (scheme(b"http") || scheme(b"https")) {
            return Some(colon + 3);
        }
        i = colon + 1;
    }
    None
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
        .take_while(|c| matches!(c, b')' | b']' | b'}' | b',' | b'.' | b';' | b':' | b'\\'))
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
