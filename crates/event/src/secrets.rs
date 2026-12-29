//! Secrets in captured errors (#1161, D-189): an exception often quotes the
//! request, header or connection string it failed on. [`mask_properties`]
//! replaces what is recognisably a secret by [`MASK`] before an `$error` is
//! stored, whichever SDK sent it.
//!
//! A secret is found by its own shape (a private key, a signed token, a
//! token with a published prefix, a payment card number) or by what comes
//! before it (`Bearer`, `password=`, `user:` in an address). Ordinary text
//! and the `:line:column` of a stack frame stay as they are, so errors are
//! still grouped and source maps still resolve.
//!
//! One pass over the text: a part that was looked at and kept is read again
//! at most once, whatever the input.

use std::borrow::Cow;

use serde_json::{Map, Value};

/// What replaces a secret.
pub const MASK: &str = "[masked]";

/// Published prefixes of access tokens (code hosts, payment, chat, cloud
/// and model providers). At least [`MIN_TOKEN`] characters, one of them a
/// digit, must follow: these formats are longer, and an identifier that
/// happens to start the same way stays readable.
const PREFIXES: [&str; 21] = [
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "sk_live_",
    "sk_test_",
    "rk_live_",
    "rk_test_",
    "whsec_",
    "xoxa-",
    "xoxb-",
    "xoxp-",
    "xoxr-",
    "xoxs-",
    "xapp-",
    "AIza",
    "sk-ant-",
    "sk-proj-",
];
const MIN_TOKEN: usize = 16;

/// How the name of a secret ends, in lowercase with `_` for `-` and `.`.
/// `key` alone is not one: it names map and cache keys.
const NAMES: [&str; 16] = [
    "password",
    "passwd",
    "passphrase",
    "pwd",
    "secret",
    "token",
    "apikey",
    "api_key",
    "accesskey",
    "access_key",
    "secretkey",
    "secret_key",
    "privatekey",
    "private_key",
    "credential",
    "credentials",
];

const PEM_BEGIN: &[u8] = b"-----BEGIN ";
/// Where a value stops: what follows is read as a key of its own.
const PEM_START: &[u8] = b"-----BEGIN";
const PEM_END: &[u8] = b"-----END ";

/// Mask the secrets in every string of `props`, at any depth (bounded by
/// the caller), and the whole value under a key that names a secret,
/// whatever its type.
pub(crate) fn mask_properties(props: &mut Map<String, Value>) {
    for (key, value) in props.iter_mut() {
        if holds_something(value) && names_secret(key.as_bytes()) {
            *value = Value::String(MASK.to_owned());
        } else {
            mask_value(value);
        }
    }
}

/// Whether a value can be a secret. Nothing, an empty value, true and false
/// are none, and explain an error.
fn holds_something(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(_) => false,
        Value::Number(_) => true,
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

fn mask_value(value: &mut Value) {
    match value {
        Value::String(s) => {
            if let Cow::Owned(masked) = mask(s) {
                *s = masked;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(mask_value),
        Value::Object(map) => mask_properties(map),
        _ => {}
    }
}

/// `text` with its secrets replaced by [`MASK`]; borrowed when it has none.
#[must_use]
pub fn mask(text: &str) -> Cow<'_, str> {
    let b = text.as_bytes();
    let mut out = String::new();
    let mut kept = 0;
    let mut i = 0;
    while i < b.len() {
        let (found, next) = if is_word(b[i]) {
            let end = run(b, i, is_word);
            (in_word(b, i, end), end)
        } else if b[i] == b'/' {
            (address_password(b, i), i + 1)
        } else {
            (None, i + 1)
        };
        // Every bound is next to an ASCII byte, so `get` always succeeds.
        if let Some((start, end)) = found
            && let Some(before) = text.get(kept..start)
        {
            out.push_str(before);
            out.push_str(MASK);
            kept = end;
            i = end.max(i + 1);
        } else {
            i = next;
        }
    }
    if kept == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(text.get(kept..).unwrap_or_default());
    Cow::Owned(out)
}

/// The bytes to mask, from start to end.
type Span = Option<(usize, usize)>;

/// Bytes of a name or a token.
fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

/// Whether a PEM block starts at `at`.
fn starts_pem(b: &[u8], at: usize) -> bool {
    b.get(at..).is_some_and(|rest| rest.starts_with(PEM_START))
}

/// The end of the value of `allowed` bytes that starts at `from`, before
/// any PEM block: a private key spans lines, so it is masked whole when the
/// pass reaches it. Stopping there also keeps the pass linear: a value is
/// either masked or not read past what will be read once more.
fn value_end(b: &[u8], from: usize, mut allowed: impl FnMut(u8) -> bool) -> usize {
    let mut at = from;
    while b.get(at).is_some_and(|c| allowed(*c)) && !starts_pem(b, at) {
        at += 1;
    }
    at
}

/// The end of the run of `allowed` bytes that starts at `from`.
fn run(b: &[u8], from: usize, allowed: impl Fn(u8) -> bool) -> usize {
    b[from..]
        .iter()
        .position(|c| !allowed(*c))
        .map_or(b.len(), |n| from + n)
}

fn find(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    b.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|n| from + n)
}

/// The secret that the word `b[start..end]` is or announces.
fn in_word(b: &[u8], start: usize, end: usize) -> Span {
    let word = &b[start..end];
    // The word may begin before the dashes (`\n-----BEGIN` once escaped).
    if let Some(at) = find(word, 0, PEM_START) {
        return private_key(b, start + at);
    }
    // A dot or a dash that ends a sentence is not part of the token.
    let trailing = word
        .iter()
        .rev()
        .take_while(|c| matches!(c, b'.' | b'-'))
        .count();
    let core = &word[..word.len() - trailing];
    if is_token(core) {
        return Some((start, start + core.len()));
    }
    credentials(b, word, end)
        .or_else(|| named_value(b, word, end))
        .or_else(|| card(b, start))
}

/// A PEM private key, to its END line, or to the end of a text cut before it.
fn private_key(b: &[u8], start: usize) -> Span {
    if !b.get(start..)?.starts_with(PEM_BEGIN) {
        return None;
    }
    let label = start + PEM_BEGIN.len();
    let label_end = run(b, label, |c| {
        c.is_ascii_uppercase() || matches!(c, b' ' | b'0'..=b'9')
    });
    let label = &b[label..label_end];
    if !(label.ends_with(b"PRIVATE KEY") || label.ends_with(b"PRIVATE KEY BLOCK")) {
        return None;
    }
    let end = find(b, label_end, PEM_END)
        .and_then(|e| find(b, e + PEM_END.len(), b"-----"))
        .map_or(b.len(), |e| e + 5);
    Some((start, end))
}

/// A token told by its own shape.
fn is_token(word: &[u8]) -> bool {
    let digit = |w: &[u8]| w.iter().any(u8::is_ascii_digit);
    if PREFIXES.iter().any(|p| {
        word.strip_prefix(p.as_bytes())
            .is_some_and(|rest| rest.len() >= MIN_TOKEN && digit(rest))
    }) {
        return true;
    }
    // A cloud access key id: 20 capitals and digits.
    if word.len() == 20 && (word.starts_with(b"AKIA") || word.starts_with(b"ASIA")) {
        return word
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    }
    // A JSON Web Token: base64url parts, the first one an object (`{"`).
    word.starts_with(b"eyJ") && {
        let mut parts = 0;
        word.split(|c| *c == b'.').all(|p| {
            parts += 1;
            p.len() >= 4
        }) && parts >= 3
    }
}

/// `Bearer <token>` and `Basic <credentials>`: the scheme stays. An
/// ordinary word after it is prose (*basic authentication*).
fn credentials(b: &[u8], word: &[u8], end: usize) -> Span {
    if !(word.eq_ignore_ascii_case(b"bearer") || word.eq_ignore_ascii_case(b"basic")) {
        return None;
    }
    let start = run(b, end, |c| c == b' ');
    if start == end {
        return None;
    }
    let stop = value_end(b, start, |c| {
        is_word(c) || matches!(c, b'+' | b'/' | b'=' | b'~')
    });
    let value = &b[start..stop];
    // `Bearer realm="api"` is a challenge, not a credential.
    let letters = value.strip_suffix(b"=").unwrap_or(value);
    let some = value.iter().any(u8::is_ascii_alphanumeric);
    (some && !is_one_word(letters)).then_some((start, stop))
}

/// Whether a name says its value is a secret (`db_password`, `apiKey`,
/// `X-Api-Key`).
fn names_secret(name: &[u8]) -> bool {
    is_authorization(name)
        || NAMES.iter().any(|n| {
            name.len() >= n.len()
                && name[name.len() - n.len()..]
                    .iter()
                    .zip(n.bytes())
                    .all(|(a, n)| match a {
                        b'-' | b'.' => n == b'_',
                        a => a.to_ascii_lowercase() == n,
                    })
        })
}

fn is_authorization(name: &[u8]) -> bool {
    ends_with(name, b"authorization")
}

/// The value after a secret's name: `password=x`, `token: x`,
/// `"apiKey":"x"`, also with its quotes escaped.
fn named_value(b: &[u8], name: &[u8], end: usize) -> Span {
    if !names_secret(name) {
        return None;
    }
    let is_quote = |c: Option<&u8>| matches!(c, Some(b'"' | b'\''));
    // The quote that closes the name.
    let mut at = run(b, end, |c| c == b'\\');
    let quoted_name = is_quote(b.get(at));
    at = if quoted_name { at + 1 } else { end };
    at = run(b, at, |c| c == b' ');
    let colon = match b.get(at) {
        Some(b'=') => false,
        Some(b':') => true,
        _ => return None,
    };
    let after = at + 1;
    // A comparison in quoted code (`token === null`), not a value.
    if b.get(after) == Some(&b'=') {
        return None;
    }
    let mut start = run(b, after, |c| c == b' ');
    let open = run(b, start, |c| c == b'\\');
    if is_quote(b.get(open)) {
        let quote = b[open];
        // In a text escaped `n` times over, the quote that opens the value
        // has 2^n - 1 backslashes. The one that closes it has as many, after
        // the pairs that stand for backslashes of the value; a quote with
        // fewer ends the text around it, and any other is in the value.
        // A value longer than its first quote is never prose, so it is
        // masked, and the pass stays linear.
        let escapes = open - start;
        let mut slashes = 0;
        start = open + 1;
        let mut stop = value_end(b, start, |c| {
            let ends =
                c == quote && (slashes < escapes || slashes % (2 * (escapes + 1)) == escapes);
            slashes = if c == b'\\' { slashes + 1 } else { 0 };
            !ends && c != b'\n'
        });
        while stop > start && b[stop - 1] == b'\\' {
            stop -= 1;
        }
        let value = &b[start..stop];
        // *Unexpected token: 'else'* is a parser speaking.
        let prose = colon && !quoted_name && ends_with(name, b"token") && is_prose(value);
        return keep_if(value, prose).then_some((start, stop));
    }
    let mut stop = value_end(b, start, is_value);
    if is_authorization(name) && b[start..stop].iter().all(u8::is_ascii_alphabetic) {
        // `Authorization: <scheme> <credentials>`: the scheme stays.
        let next = run(b, stop, |c| c == b' ');
        if b[next..].starts_with(MASK.as_bytes()) {
            return None;
        }
        let last = value_end(b, next, is_value);
        if last > next {
            (start, stop) = (next, last);
        }
    }
    stop = before_position(b, start, stop);
    let value = &b[start..stop];
    // *Invalid token: expected a string*, and `token:12:5` in a stack.
    let position = start == after && value.iter().all(|c| c.is_ascii_digit() || *c == b':');
    let prose = colon && !quoted_name && (is_prose(value) || position);
    keep_if(value, prose).then_some((start, stop))
}

/// Whether `name` ends with `end`, whatever its case.
fn ends_with(name: &[u8], end: &[u8]) -> bool {
    name.len() >= end.len() && name[name.len() - end.len()..].eq_ignore_ascii_case(end)
}

/// Bytes of a value without quotes.
fn is_value(c: u8) -> bool {
    !c.is_ascii_whitespace()
        && !matches!(
            c,
            b'&' | b';'
                | b','
                | b'"'
                | b'\''
                | b'`'
                | b'\\'
                | b'|'
                | b'<'
                | b'>'
                | b'('
                | b')'
                | b'['
                | b']'
                | b'{'
                | b'}'
        )
}

/// A single character or a lowercase word: a sentence, not a secret.
fn is_prose(value: &[u8]) -> bool {
    value.len() == 1 || value.iter().all(u8::is_ascii_lowercase)
}

/// A word as people write one: letters, all small or all capital after the
/// first. Encoded credentials mix them.
fn is_one_word(value: &[u8]) -> bool {
    let rest = value.get(1..).unwrap_or_default();
    value.iter().all(|c| c.is_ascii_alphabetic() || *c == b'.')
        && !(rest.iter().any(u8::is_ascii_uppercase) && rest.iter().any(u8::is_ascii_lowercase))
}

/// Whether a value is worth masking: there is one, it is not prose, and it
/// is not one of the empty values that explain an error.
fn keep_if(value: &[u8], prose: bool) -> bool {
    !prose
        && !matches!(
            value,
            b"" | b"null" | b"undefined" | b"None" | b"nil" | b"true" | b"false"
        )
}

/// `stop`, moved before a `:line:column` that ends `b[start..stop]`: a
/// frame's address may carry a query string.
fn before_position(b: &[u8], start: usize, stop: usize) -> usize {
    let number = |stop: usize| {
        let digits = b[start..stop]
            .iter()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count();
        let colon = (stop - digits).checked_sub(1)?;
        (digits > 0 && colon > start && b[colon] == b':').then_some(colon)
    };
    number(stop).and_then(number).unwrap_or(stop)
}

/// The password of `scheme://user:password@host`, or without the scheme, from
/// the second slash. An encoder may write each slash `\/`.
fn address_password(b: &[u8], slash: usize) -> Span {
    if b[..slash].iter().rfind(|c| **c != b'\\') != Some(&b'/') {
        return None;
    }
    let from = slash + 1;
    let stop = run(b, from, |c| {
        !c.is_ascii_whitespace() && !matches!(c, b'/' | b'?' | b'#' | b'"' | b'\'' | b'<' | b'>')
    });
    let authority = &b[from..stop];
    let at = authority.iter().rposition(|c| *c == b'@')?;
    let user = authority[..at].iter().position(|c| *c == b':')?;
    let start = from + user + 1;
    (start < from + at).then_some((start, from + at))
}

/// A payment card number: 16 digits, or 15 for the brand that has 15, with
/// no separator or in the groups printed on the card, and a valid check
/// digit.
fn card(b: &[u8], start: usize) -> Span {
    const GROUPS: [&[usize]; 4] = [&[16], &[4, 4, 4, 4], &[15], &[4, 6, 5]];
    let first = *b.get(start)?;
    if !(b'2'..=b'6').contains(&first) {
        return None;
    }
    GROUPS.iter().find_map(|groups| {
        let mut digits = Vec::with_capacity(16);
        let mut at = start;
        for (n, len) in groups.iter().enumerate() {
            if n > 0 {
                if !matches!(b.get(at), Some(b' ' | b'-')) {
                    return None;
                }
                at += 1;
            }
            let group = b.get(at..at + len)?;
            if !group.iter().all(u8::is_ascii_digit) {
                return None;
            }
            digits.extend(group.iter().map(|c| u32::from(c - b'0')));
            at += len;
        }
        let brand = if digits.len() == 15 {
            digits.starts_with(&[3, 4]) || digits.starts_with(&[3, 7])
        } else {
            first != b'3' || digits.starts_with(&[3, 5])
        };
        let ends = !b
            .get(at)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_');
        (brand && ends && check_digit(&digits)).then_some((start, at))
    })
}

/// The Luhn check of ISO/IEC 7812.
fn check_digit(digits: &[u32]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| match i % 2 {
            0 => *d,
            _ if *d > 4 => d * 2 - 9,
            _ => d * 2,
        })
        .sum();
    sum.is_multiple_of(10)
}
