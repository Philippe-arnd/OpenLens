//! Signed agent requests (#1094, D-233): HTTP Message Signatures
//! (RFC 9421) with the `Signature-Agent` header of the IETF Web Bot Auth
//! drafts. A browsing agent that signs its requests signs those its page
//! sends to `/capture` too, so OpenLens checks them itself: no SDK does
//! any cryptography.
//!
//! The name of an agent is the host of its key directory, and it is
//! trusted only once a key read from that host verifies the signature.
//! Everything here comes from a visitor: sizes, components, dates and
//! hosts are bounded, and anything unread, expired or unsupported is a
//! claim, never a name.

use std::sync::Arc;

use axum::http::{HeaderMap, Uri};
use openlens_engine::reach::decode_base64;
use ring::signature::{ED25519, UnparsedPublicKey};
use sha2::{Digest, Sha256};

use crate::AppState;

/// The longest signature header read, in bytes.
const MAX_HEADER: usize = 4 * 1024;
/// Components a signature may cover.
const MAX_COMPONENTS: usize = 16;
/// The longest life of a signature, in seconds: the drafts advise a day
/// at most.
const MAX_LIFE_SECS: i64 = 24 * 60 * 60;
/// Clock difference accepted, in seconds.
const SKEW_SECS: i64 = 60;
/// The largest key directory read, in bytes.
const MAX_DIRECTORY: u64 = 64 * 1024;
/// Keys kept from one directory.
const MAX_KEYS: usize = 64;
/// Key directories read for the whole server: a burst, then one a minute.
/// The host is the visitor's choice, so this bounds what a visitor can
/// make this server ask for.
const FETCH_BURST: f64 = 10.0;
/// Key directories one client address may have read at once.
const CLIENT_BURST: f64 = 3.0;
const FETCH_RATE: f64 = 1.0 / 60.0;
/// Seconds one directory may take.
const FETCH_SECS: u64 = 4;

/// Whether a request was signed by an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Signed {
    /// By the agent of this host: the signature was verified.
    By(String),
    /// It says so, but nothing proves it.
    Claimed,
}

/// One key of a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Key {
    /// The directory's own id of the key.
    kid: Option<String>,
    /// The key's thumbprint (RFC 7638), decoded.
    thumbprint: [u8; 32],
    /// The Ed25519 public key.
    public: Vec<u8>,
}

/// What a signed request claims, ready to be verified.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Claim {
    /// The host whose directory holds the key.
    host: String,
    /// The key it names.
    keyid: String,
    /// The signed text (RFC 9421, the signature base).
    base: String,
    signature: Vec<u8>,
}

/// `s` cut at each `sep` outside quotes and parentheses, trimmed.
fn split(s: &str, sep: u8) -> Vec<&str> {
    let (mut out, mut from, mut depth) = (Vec::new(), 0, 0_u32);
    let (mut quoted, mut escaped) = (false, false);
    for (i, b) in s.bytes().enumerate() {
        if quoted {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => quoted = false,
                _ => {}
            }
        } else {
            match b {
                b'"' => quoted = true,
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                b if b == sep && depth == 0 => {
                    out.push(s.get(from..i).unwrap_or_default().trim());
                    from = i + 1;
                }
                _ => {}
            }
        }
    }
    out.push(s.get(from..).unwrap_or_default().trim());
    out
}

/// The member `label` of a dictionary header.
fn member<'a>(s: &'a str, label: &str) -> Option<&'a str> {
    split(s, b',')
        .into_iter()
        .filter_map(|m| m.split_once('='))
        .find(|(k, _)| *k == label)
        .map(|(_, v)| v)
}

/// The text of a quoted string without escapes.
fn unquote(s: &str) -> Option<&str> {
    let v = s.strip_prefix('"')?.strip_suffix('"')?;
    (!v.contains(['"', '\\'])).then_some(v)
}

/// The host of a `Signature-Agent` value, a quoted `https` address
/// without a port.
fn agent_host(value: &str) -> Option<String> {
    let url = unquote(split(value, b';').first().copied()?)?;
    let host = url
        .strip_prefix("https://")?
        .split(['/', '?', '#'])
        .next()?;
    let ok = host.len() <= 253
        && host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        // An address is not a name anyone can trust.
        && host.parse::<std::net::Ipv4Addr>().is_err();
    ok.then(|| host.to_ascii_lowercase())
}

/// One header as text, within [`MAX_HEADER`]; sent twice counts as absent.
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut all = headers.get_all(name).iter();
    let v = all.next()?.to_str().ok()?.trim();
    (all.next().is_none() && v.len() <= MAX_HEADER).then_some(v)
}

/// The claim of a signed `POST` to `uri`, or none when it cannot be read,
/// is out of date, or does not sign who it is for and who made it.
fn claim(headers: &HeaderMap, uri: &Uri, now: i64) -> Option<Claim> {
    let input = header(headers, "signature-input")?;
    let agent = header(headers, "signature-agent")?;
    let (label, signed) = split(input, b',')
        .into_iter()
        .filter_map(|m| m.split_once('='))
        .find(|(_, v)| split(v, b';').contains(&"tag=\"web-bot-auth\""))?;
    let mut parts = split(signed, b';').into_iter();
    let components = parts.next()?.strip_prefix('(')?.strip_suffix(')')?;
    let params: Vec<(&str, &str)> = parts.filter_map(|p| p.split_once('=')).collect();
    let param = |k: &str| params.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
    let created: i64 = param("created")?.parse().ok()?;
    let expires: i64 = param("expires")?.parse().ok()?;
    if created > now.saturating_add(SKEW_SECS)
        || expires < now
        || expires.saturating_sub(created) > MAX_LIFE_SECS
        || param("alg").is_some_and(|a| a != "\"ed25519\"")
    {
        return None;
    }
    let keyid = unquote(param("keyid")?)?.to_owned();
    let authority = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .or_else(|| uri.authority().map(axum::http::uri::Authority::as_str))?
        .to_ascii_lowercase();
    let authority = authority.strip_suffix(":443").unwrap_or(&authority);
    let (mut base, mut host, mut for_us, mut seen) = (String::new(), None, false, 0);
    for c in components.split_ascii_whitespace() {
        seen += 1;
        if seen > MAX_COMPONENTS {
            return None;
        }
        let value = match c {
            "\"@authority\"" => {
                for_us = true;
                authority.to_owned()
            }
            "\"@method\"" => "POST".to_owned(),
            "\"@path\"" => uri.path().to_owned(),
            "\"@query\"" => format!("?{}", uri.query().unwrap_or_default()),
            _ => match c.split_once(';') {
                // The newer drafts sign one member of the header.
                Some(("\"signature-agent\"", key)) => {
                    let v = member(agent, unquote(key.strip_prefix("key=")?)?)?;
                    host = agent_host(v);
                    v.to_owned()
                }
                Some(_) => return None,
                None => {
                    let name = unquote(c)?;
                    if name.starts_with('@') {
                        return None;
                    }
                    let v = header(headers, name)?;
                    if name == "signature-agent" {
                        host = agent_host(v);
                    }
                    v.to_owned()
                }
            },
        };
        base.push_str(c);
        base.push_str(": ");
        base.push_str(&value);
        base.push('\n');
    }
    // Signed for another site, it could be a copy.
    if !for_us {
        return None;
    }
    base.push_str("\"@signature-params\": ");
    base.push_str(signed);
    let signature = member(header(headers, "signature")?, label)?
        .strip_prefix(':')?
        .strip_suffix(':')?;
    Some(Claim {
        host: host?,
        keyid,
        base,
        signature: decode_base64(signature)?,
    })
}

/// base64url without padding, decoded.
fn decode_base64url(s: &str) -> Option<Vec<u8>> {
    let mut v: String = s
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            c => c,
        })
        .collect();
    while !v.len().is_multiple_of(4) {
        v.push('=');
    }
    decode_base64(&v)
}

/// The Ed25519 keys of a directory (a JSON Web Key set).
fn keys_of(body: &[u8]) -> Vec<Key> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let list = v.get("keys").and_then(serde_json::Value::as_array);
    list.into_iter()
        .flatten()
        .take(MAX_KEYS)
        .filter_map(|k| {
            let get = |n: &str| k.get(n).and_then(serde_json::Value::as_str);
            if get("kty") != Some("OKP") || get("crv") != Some("Ed25519") {
                return None;
            }
            let x = get("x")?;
            let public = decode_base64url(x)?;
            (public.len() == 32).then(|| Key {
                kid: get("kid").map(str::to_owned),
                thumbprint: Sha256::digest(format!(r#"{{"crv":"Ed25519","kty":"OKP","x":"{x}"}}"#))
                    .into(),
                public,
            })
        })
        .collect()
}

/// Whether one of `keys` made the claim's signature.
fn verified(c: &Claim, keys: &[Key]) -> bool {
    let thumbprint = decode_base64url(&c.keyid);
    keys.iter()
        .filter(|k| {
            k.kid.as_deref() == Some(c.keyid.as_str())
                || thumbprint.as_deref() == Some(&k.thumbprint[..])
        })
        .any(|k| {
            UnparsedPublicKey::new(&ED25519, &k.public)
                .verify(c.base.as_bytes(), &c.signature)
                .is_ok()
        })
}

/// The key directory of `host`: a public address over https, no redirect.
fn fetch(host: &str) -> Option<Vec<Key>> {
    let url = format!("https://{host}/.well-known/http-message-signatures-directory");
    let mut r = crate::icon::public_agent("OpenLens agent keys", FETCH_SECS, true)
        .get(&url)
        .config()
        .https_only(true)
        .max_redirects(0)
        .build()
        .call()
        .ok()?;
    let body = r
        .body_mut()
        .with_config()
        .limit(MAX_DIRECTORY)
        .read_to_vec()
        .ok()?;
    Some(keys_of(&body))
}

/// The keys of `host`, from the cache or its directory. A directory that
/// cannot be read is not asked again for some minutes, nor while another
/// request is reading it. One client address starts [`CLIENT_BURST`]
/// reads at once, so it cannot spend the server's alone.
async fn keys(state: &AppState, host: &str, client: &str) -> Arc<Vec<Key>> {
    let id = host.to_owned();
    let caches = &state.caches;
    if let Some(k) = caches.agent_keys.get(&id) {
        return k;
    }
    if caches.agent_misses.get(&id).is_some() {
        return Arc::default();
    }
    let allowed = caches.agent_fetches.lock().is_ok_and(|mut b| {
        b.take(&format!("client {client}"), 1.0, FETCH_RATE, CLIENT_BURST)
            && b.take("all", 1.0, FETCH_RATE, FETCH_BURST)
    });
    if !allowed {
        return Arc::default();
    }
    // A miss until it is read, for the requests that come meanwhile.
    caches.agent_misses.insert(id.clone(), ());
    let h = id.clone();
    match tokio::task::spawn_blocking(move || fetch(&h)).await {
        Ok(Some(got)) => {
            let got = Arc::new(got);
            caches.agent_keys.insert(id, got.clone());
            got
        }
        _ => Arc::default(),
    }
}

/// Whether the request came to the server's own address, when that is
/// known (`fixed`, its public URL). The sender writes the `Host` header,
/// so a signature made for another site could be sent here with it.
fn is_ours(headers: &HeaderMap, uri: &Uri, fixed: Option<&str>) -> bool {
    let Some(ours) = fixed
        .and_then(|u| u.parse::<Uri>().ok())
        .and_then(|u| u.host().map(str::to_ascii_lowercase))
    else {
        return true;
    };
    let host = headers.get("host").and_then(|v| v.to_str().ok());
    host.map_or_else(
        || uri.authority().cloned(),
        |h| h.parse::<axum::http::uri::Authority>().ok(),
    )
    .is_some_and(|a| a.host().eq_ignore_ascii_case(&ours))
}

/// Whether an agent signed this `POST` to `uri`; none for a request that
/// does not say so.
pub(crate) async fn read(
    state: &AppState,
    headers: &HeaderMap,
    uri: &Uri,
    client: Option<String>,
) -> Option<Signed> {
    if !headers.contains_key("signature-agent") {
        return None;
    }
    if !is_ours(headers, uri, crate::fixed_public_url().as_deref()) {
        return Some(Signed::Claimed);
    }
    let Some(c) = claim(headers, uri, chrono::Utc::now().timestamp()) else {
        return Some(Signed::Claimed);
    };
    let keys = keys(state, &c.host, client.as_deref().unwrap_or("unknown")).await;
    Some(if verified(&c, &keys) {
        Signed::By(c.host)
    } else {
        Signed::Claimed
    })
}

#[cfg(test)]
mod tests {
    use ring::signature::{Ed25519KeyPair, KeyPair};

    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn base64(bytes: &[u8], url: bool) -> String {
        let table: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in bytes.chunks(3) {
            let n = c.iter().fold(0_u32, |n, b| (n << 8) | u32::from(*b)) << (8 * (3 - c.len()));
            for i in 0..=c.len() {
                out.push(char::from(table[(n >> (18 - 6 * i)) as usize & 63]));
            }
            if !url {
                out.push_str(&"=".repeat(3 - c.len()));
            }
        }
        if url {
            out = out.replace('+', "-").replace('/', "_");
        }
        out
    }

    fn pair() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
    }

    fn directory(p: &Ed25519KeyPair) -> Vec<Key> {
        let x = base64(p.public_key().as_ref(), true);
        keys_of(
            format!(r#"{{"keys":[{{"kty":"RSA"}},{{"kty":"OKP","crv":"Ed25519","x":"{x}","kid":"k1"}}]}}"#)
                .as_bytes(),
        )
    }

    fn uri() -> Uri {
        "/capture?key=k".parse().unwrap()
    }

    /// A request signed by [`pair`] over `lines`, its covered components
    /// and their values.
    fn signed(agent: &str, lines: &[(&str, &str)], (created, expires): (i64, i64)) -> HeaderMap {
        let names: Vec<&str> = lines.iter().map(|(c, _)| *c).collect();
        let params = format!(
            "({});created={created};expires={expires};keyid=\"k1\";alg=\"ed25519\";tag=\"web-bot-auth\"",
            names.join(" ")
        );
        let mut base: String = lines.iter().map(|(c, v)| format!("{c}: {v}\n")).collect();
        base.push_str(&format!("\"@signature-params\": {params}"));
        let sig = base64(pair().sign(base.as_bytes()).as_ref(), false);
        let mut h = HeaderMap::new();
        for (k, v) in [
            ("host", "stats.example.com".to_owned()),
            ("signature-agent", agent.to_owned()),
            ("signature-input", format!("sig1={params}")),
            ("signature", format!("sig1=:{sig}:")),
        ] {
            h.insert(k, v.parse().unwrap());
        }
        h
    }

    const AGENT: &str = "\"https://agent.example\"";
    const LINES: &[(&str, &str)] = &[
        ("\"@authority\"", "stats.example.com"),
        ("\"@path\"", "/capture"),
        ("\"signature-agent\"", AGENT),
    ];

    #[test]
    fn a_verified_signature_names_the_agent() {
        let c = claim(&signed(AGENT, LINES, (NOW - 5, NOW + 60)), &uri(), NOW).unwrap();
        assert_eq!(c.host, "agent.example");
        assert!(verified(&c, &directory(&pair())));
        // The newer drafts' dictionary form.
        let member = [
            ("\"@authority\"", "stats.example.com"),
            ("\"signature-agent\";key=\"a\"", AGENT),
        ];
        let h = signed(&format!("a={AGENT}"), &member, (NOW - 5, NOW + 60));
        let c = claim(&h, &uri(), NOW).unwrap();
        assert!(verified(&c, &directory(&pair())));
        // The key can be named by its thumbprint too.
        let keys = directory(&pair());
        let by_print = Claim {
            keyid: base64(&keys[0].thumbprint, true),
            ..c
        };
        assert!(verified(&by_print, &keys));
    }

    #[test]
    fn nothing_else_names_one() {
        let ok = signed(AGENT, LINES, (NOW - 5, NOW + 60));
        let c = claim(&ok, &uri(), NOW).unwrap();
        let other = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
        assert!(!verified(&c, &directory(&other)), "another key");
        assert!(!verified(&c, &[]), "no directory");
        // Copied to another site, the signed text differs.
        let mut moved = ok.clone();
        moved.insert("host", "other.example.com".parse().unwrap());
        let c = claim(&moved, &uri(), NOW).unwrap();
        assert!(
            !verified(&c, &directory(&pair())),
            "signed for another site"
        );
        // Out of date, too long, or silent about whom it is for.
        for times in [
            (NOW - 600, NOW - 1),
            (NOW + 3_600, NOW + 3_700),
            (NOW - 5, NOW + 10 * MAX_LIFE_SECS),
        ] {
            assert!(claim(&signed(AGENT, LINES, times), &uri(), NOW).is_none());
        }
        assert!(
            claim(
                &signed(AGENT, &LINES[1..], (NOW - 5, NOW + 60)),
                &uri(),
                NOW
            )
            .is_none()
        );
        assert!(
            claim(
                &signed(AGENT, &LINES[..2], (NOW - 5, NOW + 60)),
                &uri(),
                NOW
            )
            .is_none()
        );
    }

    #[test]
    fn hostile_headers_are_read_as_nothing() {
        for host in [
            "\"http://agent.example\"",
            "\"https://127.0.0.1\"",
            "\"https://localhost\"",
            "\"https://agent.example:8443\"",
            "\"https://user\u{40}agent.example\"",
            "\"https://\"",
            "https://agent.example",
            "\"",
            "",
        ] {
            assert_eq!(agent_host(host), None, "{host}");
        }
        let long = format!("sig1=({})", "\"date\" ".repeat(2_000));
        for input in [
            "",
            "sig1",
            "sig1=",
            "sig1=(;tag=\"web-bot-auth\"",
            "sig1=)(;created=1;expires=2;keyid=\"k\";tag=\"web-bot-auth\"",
            "sig1=(\"@authority\");created=x;tag=\"web-bot-auth\"",
            "\"\\",
            long.as_str(),
        ] {
            let mut h = signed(AGENT, LINES, (NOW - 5, NOW + 60));
            h.insert("signature-input", input.parse().unwrap());
            assert_eq!(claim(&h, &uri(), NOW), None, "{input}");
        }
        assert!(keys_of(b"[1,").is_empty());
        assert!(keys_of(br#"{"keys":[{"kty":"OKP","crv":"Ed25519","x":"AA"}]}"#).is_empty());
    }

    /// The sender writes `Host`: a signature made for another site, sent
    /// here with that site's name, is not ours when our address is known.
    #[test]
    fn a_request_named_for_another_site_is_not_ours() {
        let uri: Uri = "/capture".parse().unwrap();
        let to = |host: &str| {
            let mut h = HeaderMap::new();
            h.insert("host", host.parse().unwrap());
            h
        };
        let fixed = Some("https://stats.example.com");
        assert!(is_ours(&to("Stats.example.com"), &uri, fixed));
        assert!(is_ours(&to("stats.example.com:443"), &uri, fixed));
        assert!(!is_ours(&to("evil.example"), &uri, fixed));
        assert!(!is_ours(&HeaderMap::new(), &uri, fixed));
        // No fixed address: nothing to compare with.
        assert!(is_ours(&to("evil.example"), &uri, None));
    }
}
