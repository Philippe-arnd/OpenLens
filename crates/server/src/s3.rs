//! Optional second copy of the data on S3-compatible storage (D-016).
//!
//! Local disk stays the source of truth; this only uploads. Off unless
//! `OPENLENS_S3_BUCKET`, `OPENLENS_S3_ACCESS_KEY_ID` and
//! `OPENLENS_S3_SECRET_ACCESS_KEY` are set. Optional: `OPENLENS_S3_REGION`
//! (default `us-east-1`), `OPENLENS_S3_ENDPOINT` (for R2, MinIO, Garage…;
//! path-style addressing) and `OPENLENS_S3_PREFIX`.
//!
//! What goes up, from the background loop: every closed day of events
//! (`events/project=…/date=…/*.parquet`, once compacted; again if its files
//! change, and the replaced ones are then deleted there, D-270), the rollups
//! of closed days (D-026) and a daily snapshot of `meta.db`. Requests are signed with AWS
//! Signature Version 4, implemented here (no SDK).

use std::fs;
use std::path::Path;

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

mod copy;
mod lifecycle;
pub(crate) use copy::{
    MARK, SENT, TO, day_files, destination, holds, listing, mark, name_of, names_in, objects,
    sent_names, sync, write_sent,
};

/// Connection settings.
#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub bucket: String,
    pub region: String,
    pub endpoint: Option<String>,
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
}

pub(crate) fn config() -> Option<Config> {
    let get = |k: &str| {
        std::env::var(k)
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    Some(Config {
        bucket: get("OPENLENS_S3_BUCKET")?,
        access_key: get("OPENLENS_S3_ACCESS_KEY_ID")?,
        secret_key: get("OPENLENS_S3_SECRET_ACCESS_KEY")?,
        region: get("OPENLENS_S3_REGION").unwrap_or_else(|| "us-east-1".into()),
        endpoint: get("OPENLENS_S3_ENDPOINT").map(|e| e.trim_end_matches('/').to_owned()),
        prefix: get("OPENLENS_S3_PREFIX")
            .map(|p| format!("{}/", p.trim_matches('/')))
            .unwrap_or_default(),
    })
}

/// Settings saved from the dashboard (#218), used when no `OPENLENS_S3_*`
/// variable is set. The secret is sealed ([`crate::secrets`]).
pub(crate) const KEYS: [&str; 6] = [
    "bucket",
    "region",
    "endpoint",
    "prefix",
    "access_key",
    "secret",
];

/// Where the S3 settings come from: the environment wins over the
/// dashboard (shown as read-only there).
pub(crate) fn configured(
    meta: &openlens_meta::Meta,
    data_dir: &Path,
) -> Option<(Config, &'static str)> {
    if let Some(c) = config() {
        return Some((c, "environment"));
    }
    let get = |k: &str| {
        meta.setting(&format!("s3:{k}"))
            .ok()
            .flatten()
            .filter(|v| !v.is_empty())
    };
    let secret = crate::secrets::open(data_dir, &get("secret")?).ok()?;
    Some((
        Config {
            bucket: get("bucket")?,
            access_key: get("access_key")?,
            secret_key: secret,
            region: get("region").unwrap_or_else(|| "us-east-1".into()),
            endpoint: get("endpoint").map(|e| e.trim_end_matches('/').to_owned()),
            prefix: get("prefix")
                .map(|p| format!("{}/", p.trim_matches('/')))
                .unwrap_or_default(),
        },
        "dashboard",
    ))
}

/// Remember how the last copy went (shown on the Storage page).
pub(crate) fn record(meta: &openlens_meta::Meta, result: &Result<usize, String>) {
    let now = chrono::Utc::now().to_rfc3339();
    match result {
        Ok(n) => {
            let _ = meta.set_setting("s3:last_ok", &now);
            let _ = meta.set_setting("s3:last_objects", &n.to_string());
            let _ = meta.set_setting("s3:last_error", "");
        }
        Err(e) => {
            let _ = meta.set_setting("s3:last_error", &format!("{now} {e}"));
        }
    }
}

fn hmac(key: &[u8], msg: &str) -> Vec<u8> {
    match Hmac::<Sha256>::new_from_slice(key) {
        Ok(mut m) => {
            m.update(msg.as_bytes());
            m.finalize().into_bytes().to_vec()
        }
        Err(_) => Vec::new(),
    }
}

fn sha_hex(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

/// URI-encode per SigV4 (unreserved characters kept; `/` kept in paths).
fn uri_encode(s: &str, keep_slash: bool) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b'/' if keep_slash => "/".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// What a SigV4 `Authorization` header signs (service `s3`). `headers`
/// must include `host`, `x-amz-date` and `x-amz-content-sha256`, names
/// lowercase. `query` is the canonical query string (`a=1&b=2`, sorted,
/// already encoded), empty for none.
pub(crate) struct Signed<'a> {
    pub access_key: &'a str,
    pub secret_key: &'a str,
    pub region: &'a str,
    pub method: &'a str,
    pub path: &'a str,
    pub query: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub payload_hash: &'a str,
}

pub(crate) fn authorization(r: &Signed<'_>) -> String {
    let Signed {
        access_key,
        secret_key,
        region,
        method,
        path,
        query,
        headers,
        payload_hash,
    } = *r;
    let amz_date = headers
        .iter()
        .find(|h| h.0 == "x-amz-date")
        .map_or("", |h| h.1);
    let day = amz_date.get(..8).unwrap_or("");
    let mut hs: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| (k.to_lowercase(), v.trim().to_owned()))
        .collect();
    hs.sort();
    let canonical_headers: String = hs.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed: Vec<&str> = hs.iter().map(|(k, _)| k.as_str()).collect();
    let signed = signed.join(";");
    let canonical = format!(
        "{method}\n{}\n{query}\n{canonical_headers}\n{signed}\n{payload_hash}",
        uri_encode(path, true)
    );
    let scope = format!("{day}/{region}/s3/aws4_request");
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha_hex(canonical.as_bytes())
    );
    let k = hmac(format!("AWS4{secret_key}").as_bytes(), day);
    let k = hmac(&k, region);
    let k = hmac(&k, "s3");
    let k = hmac(&k, "aws4_request");
    let sig = hex::encode(hmac(&k, &to_sign));
    format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed}, Signature={sig}"
    )
}

/// The URL, date and `Authorization` of a request whose body hashes to
/// `hash`. `key` is under the prefix; `query` pairs are sorted and encoded
/// here.
fn prepare(
    cfg: &Config,
    method: &str,
    key: &str,
    query: &[(&str, &str)],
    hash: &str,
) -> (String, String, String) {
    // A list call targets the bucket root: its prefix travels in the query.
    let key = if key.is_empty() {
        String::new()
    } else {
        format!("{}{key}", cfg.prefix)
    };
    let (base, host, path) = match &cfg.endpoint {
        Some(ep) => {
            let host = ep.split("://").nth(1).unwrap_or(ep).to_owned();
            let path = if key.is_empty() {
                format!("/{}", cfg.bucket)
            } else {
                format!("/{}/{key}", cfg.bucket)
            };
            (ep.clone(), host, path)
        }
        None => {
            let host = format!("{}.s3.{}.amazonaws.com", cfg.bucket, cfg.region);
            (format!("https://{host}"), host, format!("/{key}"))
        }
    };
    let mut q: Vec<(String, String)> = query
        .iter()
        .map(|(k, v)| (uri_encode(k, false), uri_encode(v, false)))
        .collect();
    q.sort();
    let qs = q
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let now = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let auth = authorization(&Signed {
        access_key: &cfg.access_key,
        secret_key: &cfg.secret_key,
        region: &cfg.region,
        method,
        path: &path,
        query: &qs,
        headers: &[
            ("host", &host),
            ("x-amz-content-sha256", hash),
            ("x-amz-date", &now),
        ],
        payload_hash: hash,
    });
    let url = format!(
        "{base}{}{}{qs}",
        uri_encode(&path, true),
        if qs.is_empty() { "" } else { "?" }
    );
    (url, now, auth)
}

/// An HTTP client that gives a transfer of `bytes` a minute plus the time
/// it takes at 50 kB/s, 6 hours at most.
fn agent(bytes: u64) -> ureq::Agent {
    let secs = (60 + bytes / 50_000).min(6 * 3600);
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(secs)))
        .timeout_connect(Some(std::time::Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into()
}

/// An answer held in memory.
struct Reply {
    status: u16,
    etag: Option<String>,
    body: Vec<u8>,
}

/// One signed request: `(status, body)`. `key` is under the prefix;
/// `query` pairs are sorted and encoded here. For small answers: an object
/// is read with [`get_file`].
pub(crate) fn request(
    cfg: &Config,
    method: &str,
    key: &str,
    query: &[(&str, &str)],
    body: &[u8],
) -> Result<(u16, Vec<u8>), String> {
    exchange(cfg, method, key, query, body).map(|r| (r.status, r.body))
}

fn exchange(
    cfg: &Config,
    method: &str,
    key: &str,
    query: &[(&str, &str)],
    body: &[u8],
) -> Result<Reply, String> {
    let hash = sha_hex(body);
    let (url, now, auth) = prepare(cfg, method, key, query, &hash);
    // S3 can take minutes to join the parts of a large file (`POST`).
    let agent = agent(if method == "POST" {
        ONE_PUT / 100
    } else {
        body.len() as u64
    });
    let r = match method {
        "PUT" | "POST" => {
            let r = if method == "PUT" {
                agent.put(&url)
            } else {
                agent.post(&url)
            };
            r.header("x-amz-date", &now)
                .header("x-amz-content-sha256", &hash)
                .header("authorization", &auth)
                .send(body)
        }
        "GET" | "DELETE" => {
            let r = if method == "GET" {
                agent.get(&url)
            } else {
                agent.delete(&url)
            };
            r.header("x-amz-date", &now)
                .header("x-amz-content-sha256", &hash)
                .header("authorization", &auth)
                .call()
        }
        _ => return Err("unsupported method".into()),
    };
    let mut r = r.map_err(|e| e.to_string())?;
    let status = r.status().as_u16();
    let etag = r
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = r
        .body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    Ok(Reply { status, etag, body })
}

/// Does S3 answer at all, whatever it says?
pub(crate) fn reachable(cfg: &Config) -> bool {
    request(
        cfg,
        "GET",
        "",
        &[("list-type", "2"), ("max-keys", "1")],
        &[],
    )
    .is_ok()
}

/// The text of the first `<name>` element of `xml`, entities decoded.
fn tag(xml: &str, name: &str) -> Option<String> {
    let after = xml.split(&format!("<{name}>")).nth(1)?;
    after.split(&format!("</{name}>")).next().map(unescape)
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn ok(r: (u16, Vec<u8>), what: &str) -> Result<Vec<u8>, String> {
    if (200..300).contains(&r.0) {
        Ok(r.1)
    } else {
        let text = String::from_utf8_lossy(&r.1);
        let code = text
            .split("<Code>")
            .nth(1)
            .and_then(|t| t.split("</Code>").next())
            .unwrap_or("");
        Err(format!("{what}: HTTP {} {code}", r.0))
    }
}

/// After how many days the bucket's lifecycle rules take an object out of
/// reach; `None` when no enabled rule does.
#[derive(Debug, Default)]
pub(crate) struct Lifecycle {
    /// The shortest expiration (#417). Every rule counts, whatever its prefix
    /// filter (the safe reading).
    pub expires: Option<u32>,
    /// The shortest move of the events to an archive (D-348).
    pub archives: Option<u32>,
}

/// Read the [`Lifecycle`] of the bucket.
pub(crate) fn lifecycle_days(cfg: &Config) -> Result<Lifecycle, String> {
    let (status, body) = request(cfg, "GET", "", &[("lifecycle", "")], &[])?;
    let text = String::from_utf8_lossy(&body).into_owned();
    if status == 404 && text.contains("NoSuchLifecycleConfiguration") {
        return Ok(Lifecycle::default());
    }
    ok((status, body), "lifecycle rules")?;
    Ok(Lifecycle {
        expires: parse_min_expiration(&text),
        archives: lifecycle::parse_min_archive(&text, &format!("{}events/", cfg.prefix)),
    })
}

/// Read `GetBucketLifecycleConfiguration`: the smallest `<Expiration>
/// <Days>` of an enabled rule. An expiration at a fixed `<Date>` counts as
/// 0 days (it may already have passed).
pub(crate) fn parse_min_expiration(xml: &str) -> Option<u32> {
    let between = |t: &str, open: &str, close: &str| -> Option<String> {
        Some(t.split(open).nth(1)?.split(close).next()?.to_owned())
    };
    xml.split("<Rule>")
        .skip(1)
        .filter_map(|r| r.split("</Rule>").next())
        .filter(|r| r.contains("<Status>Enabled</Status>"))
        .filter_map(|r| between(r, "<Expiration>", "</Expiration>"))
        .filter_map(|e| match between(&e, "<Days>", "</Days>") {
            Some(d) => d.trim().parse().ok(),
            None => e.contains("<Date>").then_some(0),
        })
        .min()
}

/// Upload one object.
pub(crate) fn put(cfg: &Config, key: &str, body: &[u8]) -> Result<(), String> {
    ok(request(cfg, "PUT", key, &[], body)?, "upload").map(|_| ())
}

/// The largest file sent in one request: S3 takes at most 5 GB that way.
const ONE_PUT: u64 = 4 << 30;
/// A larger file goes up in parts of this size, larger ones when S3's limit
/// of 10,000 parts asks for it.
const PART: u64 = 16 << 20;
const MAX_PARTS: u64 = 10_000;

/// Upload a file without holding it in memory: hashed in a first pass,
/// then streamed (a backup archive can be larger than RAM; review of
/// v0.3.0). Above [`ONE_PUT`] it goes in parts.
pub(crate) fn put_file(cfg: &Config, key: &str, path: &std::path::Path) -> Result<(), String> {
    use sha2::Digest;
    use std::io::{Read, Seek};
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    let size = f.metadata().map_err(|e| e.to_string())?.len();
    if size > ONE_PUT {
        return put_parts(cfg, key, path, PART.max(size.div_ceil(MAX_PARTS)));
    }
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    let hash = hex::encode(h.finalize());
    let (url, now, auth) = prepare(cfg, "PUT", key, &[], &hash);
    // The same open file: a daily table can be replaced under its name since
    // it was hashed.
    f.rewind().map_err(|e| e.to_string())?;
    let mut r = agent(size)
        .put(&url)
        .header("x-amz-date", &now)
        .header("x-amz-content-sha256", &hash)
        .header("authorization", &auth)
        .send(f)
        .map_err(|e| e.to_string())?;
    let status = r.status().as_u16();
    let body = r
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    ok((status, body), "upload").map(|_| ())
}

/// Upload a file in parts of `part` bytes, each held in memory. What was
/// sent is dropped when a part fails: S3 bills the parts it keeps.
pub(crate) fn put_parts(cfg: &Config, key: &str, path: &Path, part: u64) -> Result<(), String> {
    let start = ok(
        request(cfg, "POST", key, &[("uploads", "")], &[])?,
        "upload",
    )?;
    let id =
        tag(&String::from_utf8_lossy(&start), "UploadId").ok_or("upload: S3 gave no upload id")?;
    let sent = send_parts(cfg, key, &id, path, part);
    if sent.is_err() {
        let _ = request(cfg, "DELETE", key, &[("uploadId", &id)], &[]);
    }
    sent
}

fn send_parts(cfg: &Config, key: &str, id: &str, path: &Path, part: u64) -> Result<(), String> {
    use std::io::Read;
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut done = String::from("<CompleteMultipartUpload>");
    let mut buf = Vec::new();
    for n in 1..=MAX_PARTS {
        buf.clear();
        file.by_ref()
            .take(part)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        if buf.is_empty() {
            break;
        }
        let n = n.to_string();
        let query = [("partNumber", n.as_str()), ("uploadId", id)];
        let r = exchange(cfg, "PUT", key, &query, &buf)?;
        ok((r.status, r.body), "upload")?;
        let etag = r.etag.ok_or("upload: S3 gave no tag for a part")?;
        done += &format!("<Part><PartNumber>{n}</PartNumber><ETag>{etag}</ETag></Part>");
    }
    done += "</CompleteMultipartUpload>";
    let end = request(cfg, "POST", key, &[("uploadId", id)], done.as_bytes())?;
    let end = ok(end, "upload")?;
    // S3 can answer 200, then fail while it joins the parts.
    let end = String::from_utf8_lossy(&end);
    if end.contains("<Error>") {
        let code = tag(&end, "Code").unwrap_or_default();
        return Err(format!("upload: the parts were not joined: {code}"));
    }
    Ok(())
}

/// Read one small object into memory.
pub(crate) fn get(cfg: &Config, key: &str) -> Result<Vec<u8>, String> {
    ok(request(cfg, "GET", key, &[], &[])?, "read")
}

/// [`get`], or `None` when there is no such object.
pub(crate) fn get_if_there(cfg: &Config, key: &str) -> Result<Option<Vec<u8>>, String> {
    match request(cfg, "GET", key, &[], &[])? {
        (404, _) => Ok(None),
        r => ok(r, "read").map(Some),
    }
}

/// Read one object of `size` bytes into the file `to`, whatever its size,
/// durable on return.
pub(crate) fn get_file(cfg: &Config, key: &str, to: &Path, size: u64) -> Result<(), String> {
    let hash = sha_hex(&[]);
    let (url, now, auth) = prepare(cfg, "GET", key, &[], &hash);
    let mut r = agent(size)
        .get(&url)
        .header("x-amz-date", &now)
        .header("x-amz-content-sha256", &hash)
        .header("authorization", &auth)
        .call()
        .map_err(|e| e.to_string())?;
    let status = r.status().as_u16();
    if !(200..300).contains(&status) {
        let body = r
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        return ok((status, body), "read").map(|_| ());
    }
    let mut out = fs::File::create(to).map_err(|e| e.to_string())?;
    let n = std::io::copy(&mut r.body_mut().as_reader(), &mut out).map_err(|e| e.to_string())?;
    if n != size {
        return Err(format!("read: {key}: {n} bytes instead of {size}"));
    }
    out.sync_all().map_err(|e| e.to_string())
}

/// Delete one object.
pub(crate) fn delete(cfg: &Config, key: &str) -> Result<(), String> {
    ok(request(cfg, "DELETE", key, &[], &[])?, "delete").map(|_| ())
}

/// Every page of a listing under `prefix` (S3 gives at most 1000 entries a
/// page), read by `each`.
fn pages(
    cfg: &Config,
    prefix: &str,
    delimiter: bool,
    mut each: impl FnMut(&str),
) -> Result<(), String> {
    let full = format!("{}{prefix}", cfg.prefix);
    let mut token = String::new();
    loop {
        let body = {
            let mut query = vec![("list-type", "2"), ("prefix", full.as_str())];
            if delimiter {
                query.push(("delimiter", "/"));
            }
            if !token.is_empty() {
                query.push(("continuation-token", token.as_str()));
            }
            ok(request(cfg, "GET", "", &query, &[])?, "list")?
        };
        let text = String::from_utf8_lossy(&body);
        each(&text);
        if tag(&text, "IsTruncated").as_deref() != Some("true") {
            return Ok(());
        }
        match tag(&text, "NextContinuationToken") {
            Some(next) if !next.is_empty() && next != token => token = next,
            _ => return Err("list: S3 did not say where the next page starts".into()),
        }
    }
}

/// `key` without the configured prefix.
fn below(cfg: &Config, key: &str) -> String {
    key.strip_prefix(&cfg.prefix).unwrap_or(key).to_owned()
}

/// Keys under `prefix` (below the configured prefix).
pub(crate) fn list(cfg: &Config, prefix: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    pages(cfg, prefix, false, |text| {
        out.extend(
            text.split("<Key>")
                .skip(1)
                .filter_map(|t| t.split("</Key>").next())
                .map(|k| below(cfg, &unescape(k))),
        );
    })?;
    Ok(out)
}

/// One object of a listing.
pub(crate) struct Object {
    /// Its key, below the configured prefix.
    pub key: String,
    /// Its bytes.
    pub size: u64,
    /// When it was last sent, if S3 says so.
    pub modified: Option<chrono::DateTime<chrono::Utc>>,
}

/// The objects under `prefix` (below the configured prefix).
pub(crate) fn list_objects(cfg: &Config, prefix: &str) -> Result<Vec<Object>, String> {
    let mut out = Vec::new();
    pages(cfg, prefix, false, |text| {
        out.extend(text.split("<Contents>").skip(1).filter_map(|c| {
            Some(Object {
                key: below(cfg, &tag(c, "Key")?),
                size: tag(c, "Size")?.parse().ok()?,
                modified: tag(c, "LastModified").and_then(|at| at.parse().ok()),
            })
        }));
    })?;
    Ok(out)
}

/// `(key, size)` of [`list_objects`] (#326).
pub(crate) fn list_sized(cfg: &Config, prefix: &str) -> Result<Vec<(String, u64)>, String> {
    let all = list_objects(cfg, prefix)?.into_iter();
    Ok(all.map(|o| (o.key, o.size)).collect())
}

/// The immediate "sub-directories" under `prefix` (a `/`-delimited
/// listing): `events/` returns `events/project=<p>/`, and
/// `events/project=<p>/` returns that project's `events/project=<p>/date=<d>/`
/// (#326).
pub(crate) fn list_prefixes(cfg: &Config, prefix: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    pages(cfg, prefix, true, |text| {
        out.extend(
            text.split("<CommonPrefixes>")
                .skip(1)
                .filter_map(|t| Some(below(cfg, &tag(t, "Prefix")?))),
        );
    })?;
    Ok(out)
}

/// Put, read back and delete a probe object: are the settings right?
pub(crate) fn test(cfg: &Config) -> Result<(), String> {
    let key = format!(".openlens-probe-{}", chrono::Utc::now().timestamp());
    put(cfg, &key, b"openlens")?;
    let back = get(cfg, &key)?;
    delete(cfg, &key)?;
    if back != b"openlens" {
        return Err("read back something else".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::{Arc, Mutex};

    /// A fake S3 endpoint recording `PUT` paths and whether they were signed.
    /// `(path, signed)` of each request the fake endpoint received.
    type Seen = Arc<Mutex<Vec<(String, bool)>>>;

    fn fake_s3() -> (String, Seen) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut r = BufReader::new(s);
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                let (mut len, mut signed) = (0usize, false);
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    let lower = h.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    signed |= lower.starts_with("authorization: aws4-hmac-sha256 credential=ak/");
                    if h.trim().is_empty() {
                        break;
                    }
                }
                let mut body = vec![0u8; len];
                r.read_exact(&mut body).unwrap();
                g.lock().unwrap().push((path, signed));
                r.get_mut()
                    .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                    .unwrap();
            }
        });
        (url, got)
    }

    #[test]
    fn sync_uploads_closed_days_once_and_again_after_they_change() {
        let d = tempfile::tempdir().unwrap();
        let day = d.path().join("events/project=p/date=2026-11-20");
        fs::create_dir_all(&day).unwrap();
        fs::write(day.join("a.parquet"), b"x").unwrap();
        let today = d.path().join("events/project=p/date=2026-11-22");
        fs::create_dir_all(&today).unwrap();
        fs::write(today.join("t.parquet"), b"x").unwrap();
        let meta = openlens_meta::Meta::in_memory().unwrap();
        let (url, got) = fake_s3();
        let cfg = Config {
            bucket: "lens".into(),
            region: "auto".into(),
            endpoint: Some(url),
            prefix: "prod/".into(),
            access_key: "ak".into(),
            secret_key: "sk".into(),
        };
        assert_eq!(sync(&cfg, d.path(), &meta, "2026-11-22").unwrap(), 2);
        let paths: Vec<String> = got.lock().unwrap().iter().map(|p| p.0.clone()).collect();
        assert!(
            paths.contains(&"/lens/prod/events/project%3Dp/date%3D2026-11-20/a.parquet".to_owned()),
            "{paths:?}"
        );
        assert!(
            paths
                .iter()
                .any(|p| p == "/lens/prod/meta/meta-2026-11-22.db")
        );
        assert!(
            !paths.iter().any(|p| p.contains("2026-11-22/t.parquet")),
            "today is not closed"
        );
        assert!(
            got.lock().unwrap().iter().all(|p| p.1),
            "every request is signed"
        );
        assert_eq!(
            sync(&cfg, d.path(), &meta, "2026-11-22").unwrap(),
            0,
            "nothing changed"
        );
        fs::write(day.join("b.parquet"), b"y").unwrap();
        assert_eq!(
            sync(&cfg, d.path(), &meta, "2026-11-22").unwrap(),
            2,
            "a compacted day goes up again"
        );
        // Rollups go up too, and again when rewritten under the same name
        // (someone erased, D-026).
        let r = d.path().join("rollups/v1/project=p/date=2025-01-01");
        fs::create_dir_all(&r).unwrap();
        fs::write(r.join("person_q.parquet"), b"r1").unwrap();
        assert_eq!(sync(&cfg, d.path(), &meta, "2026-11-22").unwrap(), 1);
        assert!(
            got.lock()
                .unwrap()
                .iter()
                .any(|p| p.0
                    == "/lens/prod/rollups/v1/project%3Dp/date%3D2025-01-01/person_q.parquet")
        );
        assert_eq!(sync(&cfg, d.path(), &meta, "2026-11-22").unwrap(), 0);
        fs::write(r.join("person_q.parquet"), b"r2-trimmed").unwrap();
        assert_eq!(sync(&cfg, d.path(), &meta, "2026-11-22").unwrap(), 1);
        // A table deleted since it was listed does not stop the copy (#1215).
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(r.join("gone"), r.join("click_q.parquet")).unwrap();
            fs::write(r.join("person_q.parquet"), b"r3").unwrap();
            assert_eq!(sync(&cfg, d.path(), &meta, "2026-11-22").unwrap(), 1);
        }
    }

    /// The worked "PUT Object" example of the AWS SigV4 documentation.
    #[test]
    fn matches_the_aws_documentation_example() {
        let body_hash = sha_hex(b"Welcome to Amazon S3.");
        assert_eq!(
            body_hash,
            "44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072"
        );
        let auth = authorization(&Signed {
            access_key: "AKIAIOSFODNN7EXAMPLE",
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            region: "us-east-1",
            method: "PUT",
            path: "/test$file.text",
            query: "",
            headers: &[
                ("host", "examplebucket.s3.amazonaws.com"),
                ("date", "Fri, 24 May 2013 00:00:00 GMT"),
                ("x-amz-date", "20130524T000000Z"),
                ("x-amz-storage-class", "REDUCED_REDUNDANCY"),
                ("x-amz-content-sha256", &body_hash),
            ],
            payload_hash: &body_hash,
        });
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=date;host;x-amz-content-sha256;x-amz-date;x-amz-storage-class, \
             Signature=98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"
        );
    }
}
