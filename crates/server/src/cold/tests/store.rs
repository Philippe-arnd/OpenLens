//! The S3 endpoint in memory.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

use crate::s3::Config;

pub(crate) type Store = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// What to run while a request waits for its answer.
pub(crate) type During = Arc<Mutex<Option<(&'static str, Box<dyn FnOnce() + Send>)>>>;

/// Entries on one page of a listing, few enough for every test to turn pages.
const PAGE: usize = 2;

/// One page of `items` (`(key, xml)`, sorted), after the continuation token.
fn page(items: &[(String, String)], query: &str) -> Vec<u8> {
    let after = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("continuation-token="))
        .map(decode)
        .unwrap_or_default();
    let rest: Vec<_> = items.iter().filter(|(k, _)| *k > after).collect();
    let shown = &rest[..rest.len().min(PAGE)];
    let next = match shown.last() {
        Some((k, _)) if rest.len() > PAGE => format!(
            "<IsTruncated>true</IsTruncated><NextContinuationToken>{k}</NextContinuationToken>"
        ),
        _ => "<IsTruncated>false</IsTruncated>".to_owned(),
    };
    let xml: String = shown.iter().map(|(_, x)| x.as_str()).collect();
    format!("<ListBucketResult>{next}{xml}</ListBucketResult>").into_bytes()
}

/// An S3 endpoint that keeps objects: PUT (whole or in parts), GET, DELETE
/// and list-type=2. It refuses to store a key that contains the text of the
/// object `__refuse__`, and to delete while there is an object `__keep__`.
/// The text of the object `__modified__` is when every object was last sent,
/// instead of now.
pub(crate) fn fake_store() -> (String, Store) {
    fake_store_with(During::default())
}

/// [`fake_store`] that runs what `during` holds before it answers the next
/// request of that method for an object, or for a list when it is `"LIST"`.
pub(crate) fn fake_store_with(during: During) -> (String, Store) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let store: Store = Arc::default();
    let st = store.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or("").to_owned();
            let target = parts.next().unwrap_or("").to_owned();
            let mut len = 0usize;
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if h.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; len];
            r.read_exact(&mut body).unwrap();
            let (path, query) = target.split_once('?').unwrap_or((&target, ""));
            // `/bucket/key`.
            let key = decode(path.splitn(3, '/').nth(2).unwrap_or(""));
            let what = if key.is_empty() {
                "LIST"
            } else {
                method.as_str()
            };
            let meanwhile = during.lock().unwrap().take_if(|(m, _)| *m == what);
            if let Some((_, meanwhile)) = meanwhile {
                meanwhile();
            }
            let mut store = st.lock().unwrap();
            let (code, out): (&str, Vec<u8>) = match method.as_str() {
                "PUT"
                    if store.get("__refuse__").is_some_and(|t| {
                        key.contains(&String::from_utf8_lossy(t).into_owned())
                    }) =>
                {
                    ("500 Internal Server Error", b"<Code>No</Code>".to_vec())
                }
                "POST" if query.starts_with("uploads") => {
                    ("200 OK", b"<UploadId>id&amp;1</UploadId>".to_vec())
                }
                "PUT" if query.contains("partNumber=") => {
                    assert!(query.contains("uploadId=id%261"), "{query}");
                    let n: u32 = query
                        .split('&')
                        .find_map(|kv| kv.strip_prefix("partNumber="))
                        .unwrap()
                        .parse()
                        .unwrap();
                    store.insert(format!("__part__{n:05}"), body);
                    ("200 OK", Vec::new())
                }
                "POST" => {
                    let parts: Vec<String> = store
                        .keys()
                        .filter(|k| k.starts_with("__part__"))
                        .cloned()
                        .collect();
                    let whole = parts.iter().filter_map(|k| store.remove(k)).flatten();
                    let whole: Vec<u8> = whole.collect();
                    store.insert(key, whole);
                    ("200 OK", Vec::new())
                }
                "DELETE" if query.contains("uploadId=") => {
                    store.retain(|k, _| !k.starts_with("__part__"));
                    ("204 No Content", Vec::new())
                }
                "PUT" => {
                    store.insert(key, body);
                    ("200 OK", Vec::new())
                }
                "DELETE" if store.contains_key("__keep__") => {
                    ("403 Forbidden", b"<Code>AccessDenied</Code>".to_vec())
                }
                "DELETE" => {
                    store.remove(&key);
                    ("204 No Content", Vec::new())
                }
                "GET" if query.starts_with("lifecycle") => match store.get("__lifecycle__") {
                    Some(v) => ("200 OK", v.clone()),
                    None => (
                        "404 Not Found",
                        b"<Code>NoSuchLifecycleConfiguration</Code>".to_vec(),
                    ),
                },
                // A real bucket lists only at its root (`/bucket`).
                "GET" if query.contains("list-type=2") && !key.is_empty() => {
                    ("404 Not Found", b"<Code>NoSuchKey</Code>".to_vec())
                }
                "GET" if query.contains("list-type=2") && query.contains("delimiter=") => {
                    let prefix = query
                        .split('&')
                        .find_map(|kv| kv.strip_prefix("prefix="))
                        .map(decode)
                        .unwrap_or_default();
                    let mut seen = std::collections::BTreeSet::new();
                    for k in store.keys().filter(|k| k.starts_with(&prefix)) {
                        if let Some(rest) = k.get(prefix.len()..)
                            && let Some(i) = rest.find('/')
                        {
                            seen.insert(format!("{prefix}{}", &rest[..=i]));
                        }
                    }
                    let items: Vec<(String, String)> = seen
                        .into_iter()
                        .map(|p| {
                            let x =
                                format!("<CommonPrefixes><Prefix>{p}</Prefix></CommonPrefixes>");
                            (p, x)
                        })
                        .collect();
                    ("200 OK", page(&items, query))
                }
                "GET" if query.contains("list-type=2") => {
                    let prefix = query
                        .split('&')
                        .find_map(|kv| kv.strip_prefix("prefix="))
                        .map(decode)
                        .unwrap_or_default();
                    let at = store.get("__modified__").map_or_else(
                        || chrono::Utc::now().to_rfc3339(),
                        |at| String::from_utf8_lossy(at).into_owned(),
                    );
                    let items: Vec<(String, String)> = store
                        .iter()
                        .filter(|(k, _)| k.starts_with(&prefix))
                        .map(|(k, v)| {
                            let x = format!(
                                "<Contents><Key>{k}</Key><LastModified>{at}</LastModified><Size>{}</Size></Contents>",
                                v.len()
                            );
                            (k.clone(), x)
                        })
                        .collect();
                    ("200 OK", page(&items, query))
                }
                _ => match store.get(&key) {
                    Some(v) => ("200 OK", v.clone()),
                    None => ("404 Not Found", b"<Code>NoSuchKey</Code>".to_vec()),
                },
            };
            let head = format!(
                "HTTP/1.1 {code}\r\netag: \"t\"\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                out.len()
            );
            let w = r.get_mut();
            w.write_all(head.as_bytes()).unwrap();
            w.write_all(&out).unwrap();
        }
    });
    (url, store)
}

pub(crate) fn cfg(url: String) -> Config {
    Config {
        bucket: "lens".into(),
        region: "auto".into(),
        endpoint: Some(url),
        prefix: "prod/".into(),
        access_key: "ak".into(),
        secret_key: "sk".into(),
    }
}
