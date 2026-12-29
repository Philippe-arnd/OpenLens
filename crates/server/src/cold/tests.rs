//! The cold tier and the copy job against an S3 endpoint in memory.

#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

type Store = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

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
fn fake_store() -> (String, Store) {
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
                    let items: Vec<(String, String)> = store
                        .iter()
                        .filter(|(k, _)| k.starts_with(&prefix))
                        .map(|(k, v)| {
                            let x = format!(
                                "<Contents><Key>{k}</Key><Size>{}</Size></Contents>",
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

fn cfg(url: String) -> Config {
    Config {
        bucket: "lens".into(),
        region: "auto".into(),
        endpoint: Some(url),
        prefix: "prod/".into(),
        access_key: "ak".into(),
        secret_key: "sk".into(),
    }
}

fn event(day: NaiveDate, who: &str, n: u32) -> openlens_event::Event {
    let t = day.and_hms_opt(10, 0, n).unwrap().and_utc();
    openlens_event::Event {
        uuid: format!("0191f0c0-0000-7000-8000-{n:012}"),
        project: "p".into(),
        event: "$pageview".into(),
        distinct_id: who.into(),
        session_id: None,
        timestamp: t,
        received_at: t,
        url: None,
        path: None,
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: None,
        flags: None,
        properties: "{}".into(),
    }
}

/// Write a day's (empty) rollups. The erasure generation is
/// process-wide, and other tests of this crate erase in parallel: a bump
/// between reading it and writing makes `write` refuse, so read it again
/// and retry.
fn put_rollup(root: &std::path::Path, day: NaiveDate) {
    let tables = openlens_storage::rollup::empty();
    let written = (0..100).any(|_| {
        let g = openlens_storage::rollup::generation();
        openlens_storage::rollup::write(root, "p", day, g, &tables).unwrap()
    });
    assert!(written, "rollups for {day} refused 100 times");
}

#[test]
fn lifecycle_rules_are_read_safely() {
    let r = |days: &str, status: &str| {
        format!("<Rule><ID>x</ID><Status>{status}</Status><Expiration>{days}</Expiration></Rule>")
    };
    let doc = |rules: &[String]| {
        format!(
            "<LifecycleConfiguration>{}</LifecycleConfiguration>",
            rules.concat()
        )
    };
    assert_eq!(s3::parse_min_expiration(&doc(&[])), None);
    assert_eq!(
        s3::parse_min_expiration(&doc(&[r("<Days>30</Days>", "Enabled")])),
        Some(30)
    );
    assert_eq!(
        s3::parse_min_expiration(&doc(&[
            r("<Days>30</Days>", "Disabled"),
            r("<Days>500</Days>", "Enabled")
        ])),
        Some(500)
    );
    assert_eq!(
        s3::parse_min_expiration(&doc(&[r("<Date>2027-01-01T00:00:00Z</Date>", "Enabled")])),
        Some(0)
    );
    let noncurrent = "<LifecycleConfiguration><Rule><Status>Enabled</Status><NoncurrentVersionExpiration><NoncurrentDays>7</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>";
    assert_eq!(
        s3::parse_min_expiration(noncurrent),
        None,
        "old versions only"
    );
}

#[test]
fn the_tier_is_opt_in_and_refuses_a_bucket_that_forgets_too_soon() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let today = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
    let old = today - chrono::Duration::days(COLD_AFTER_DAYS + 5);
    let (mut w, _) =
        openlens_storage::Writer::open(root, openlens_storage::FlushPolicy::default()).unwrap();
    w.append(&[event(old, "ann", 1)]).unwrap();
    w.flush().unwrap();
    put_rollup(root, old);
    let (url, store) = fake_store();
    let cfg = cfg(url);
    let meta = openlens_meta::Meta::in_memory().unwrap();
    s3::sync(&cfg, root, &meta, &today.to_string()).unwrap();
    let old_dir = root.join(rel("p", old));

    // Off by default: S3 is a second copy, nothing leaves the disk.
    assert_eq!(
        offload_checked(&cfg, root, &meta, today, &HashSet::new()).unwrap(),
        0
    );
    assert!(old_dir.is_dir());
    // On, but the bucket expires objects after 30 days: refused, said why.
    meta.set_setting(OPT_IN, "on").unwrap();
    store.lock().unwrap().insert(
        "__lifecycle__".into(),
        b"<LifecycleConfiguration><Rule><Status>Enabled</Status><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>".to_vec(),
    );
    assert_eq!(
        offload_checked(&cfg, root, &meta, today, &HashSet::new()).unwrap(),
        0
    );
    assert!(old_dir.is_dir(), "no local file removed");
    assert!(blocked(&meta).unwrap().contains("30 days"));
    // No lifecycle rule: the day moves, and the warning clears.
    store.lock().unwrap().remove("__lifecycle__");
    assert_eq!(
        offload_checked(&cfg, root, &meta, today, &HashSet::new()).unwrap(),
        1
    );
    assert!(!old_dir.exists());
    assert_eq!(blocked(&meta), None);
}

#[test]
fn old_days_move_to_s3_only_when_verified_and_stay_erasable() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let today = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
    let old = today - chrono::Duration::days(COLD_AFTER_DAYS + 5);
    let recent = today - chrono::Duration::days(10);
    let (mut w, _) =
        openlens_storage::Writer::open(root, openlens_storage::FlushPolicy::default()).unwrap();
    w.append(&[
        event(old, "ann", 1),
        event(old, "bob", 2),
        event(recent, "ann", 3),
    ])
    .unwrap();
    w.flush().unwrap();
    for day in [old, recent] {
        put_rollup(root, day);
    }
    let (url, store) = fake_store();
    let cfg = cfg(url);
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let old_dir = root.join(rel("p", old));

    // Not uploaded yet: nothing leaves the disk.
    assert_eq!(
        offload(&cfg, root, &meta, today, &HashSet::new()).unwrap(),
        0
    );
    // Uploaded but S3 lost a file: still kept.
    s3::sync(&cfg, root, &meta, &today.to_string()).unwrap();
    let k = store
        .lock()
        .unwrap()
        .keys()
        .find(|k| k.contains(&format!("date={old}")))
        .cloned()
        .unwrap();
    store.lock().unwrap().remove(&k).unwrap();
    assert_eq!(
        offload(&cfg, root, &meta, today, &HashSet::new()).unwrap(),
        0
    );
    assert!(old_dir.is_dir());
    // The next copy sends it again.
    s3::sync(&cfg, root, &meta, &today.to_string()).unwrap();
    assert!(store.lock().unwrap().contains_key(&k));
    // Verified: the old day goes, the recent one stays.
    assert_eq!(
        offload(&cfg, root, &meta, today, &HashSet::new()).unwrap(),
        1
    );
    assert!(!old_dir.exists());
    assert!(root.join(rel("p", recent)).is_dir());
    assert_eq!(cold_days(root), [("p".to_owned(), old)]);

    // NSEC-02: losing the local marker (a restore, or the disk failing
    // while the bucket survived) must not stop erasure, expiry or
    // export from reaching this day: S3 is still asked, and the
    // marker is rebuilt from it.
    fs::remove_dir_all(root.join("cold")).unwrap();
    assert!(cold_days(root).is_empty(), "marker lost");
    assert_eq!(
        authoritative_cold_days(&cfg, root).unwrap(),
        [("p".to_owned(), old)]
    );
    assert_eq!(
        cold_days(root),
        [("p".to_owned(), old)],
        "marker rebuilt from S3"
    );

    // Erasing bob reaches the cold day, which goes back to S3 without him.
    let ids = Forgotten::from([("bob".to_owned(), i64::MAX)]);
    assert_eq!(erase(&cfg, root, "p", &ids).unwrap(), 1);
    assert!(!old_dir.exists());
    restore_project(&cfg, root, &meta, "p").unwrap();
    assert_eq!(
        openlens_storage::count_rows(root, "p").unwrap(),
        2,
        "ann twice, bob gone"
    );
    assert!(cold_days(root).is_empty());
    // Back on disk and still current: it moves again at once.
    assert_eq!(
        offload(&cfg, root, &meta, today, &HashSet::new()).unwrap(),
        1
    );

    // Past the 400 days, its objects go.
    let later = old + chrono::Duration::days(openlens_storage::EVENT_RETENTION_DAYS + 1);
    assert_eq!(expire(&cfg, root, later).unwrap(), 1);
    assert!(
        !store
            .lock()
            .unwrap()
            .keys()
            .any(|k| k.starts_with(&format!("prod/{}", rel("p", old))))
    );
    assert!(cold_days(root).is_empty());
}

/// The file names S3 holds of a day.
fn on_s3(store: &Store, day: NaiveDate) -> BTreeSet<String> {
    let prefix = format!("prod/{}/", rel("p", day));
    store
        .lock()
        .unwrap()
        .keys()
        .filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned))
        .collect()
}

fn on_disk(root: &Path, day: NaiveDate) -> BTreeSet<String> {
    let files = s3::day_files(&root.join(rel("p", day))).unwrap();
    files.iter().map(|f| s3::name_of(f)).collect()
}

/// Store events, one file per call and day.
fn put_events(root: &Path, events: &[openlens_event::Event]) {
    let (mut w, _) =
        openlens_storage::Writer::open(root, openlens_storage::FlushPolicy::default()).unwrap();
    w.append(events).unwrap();
    w.flush().unwrap();
}

struct Tier {
    dir: tempfile::TempDir,
    cfg: Config,
    store: Store,
    meta: openlens_meta::Meta,
    today: NaiveDate,
    /// A day old enough for the cold tier.
    old: NaiveDate,
}

impl Tier {
    fn new() -> Self {
        let (url, store) = fake_store();
        let today = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        let meta = openlens_meta::Meta::in_memory().unwrap();
        crate::stored_urls::set_done(&meta, "p").unwrap();
        Self {
            dir: tempfile::tempdir().unwrap(),
            cfg: cfg(url),
            store,
            meta,
            today,
            old: today - chrono::Duration::days(COLD_AFTER_DAYS + 5),
        }
    }
    fn root(&self) -> &Path {
        self.dir.path()
    }
    fn sync(&self) -> Result<usize, String> {
        s3::sync(&self.cfg, self.root(), &self.meta, &self.today.to_string())
    }
    fn offload(&self) -> usize {
        offload(
            &self.cfg,
            self.root(),
            &self.meta,
            self.today,
            &HashSet::new(),
        )
        .unwrap()
    }
    fn restore(&self) -> Result<usize, String> {
        restore_project(&self.cfg, self.root(), &self.meta, "p")
    }
    fn erase(&self, who: &str) -> Result<usize, String> {
        let ids = Forgotten::from([(who.to_owned(), i64::MAX)]);
        erase(&self.cfg, self.root(), "p", &ids)
    }
    /// The bucket refuses to delete, or does not any more.
    fn refuse_deletes(&self, on: bool) {
        let mut store = self.store.lock().unwrap();
        if on {
            store.insert("__keep__".into(), Vec::new());
        } else {
            store.remove("__keep__");
        }
    }
    fn marker(&self) -> PathBuf {
        marker(self.root(), "p", self.old)
    }
    /// Ann's and bob's events of `old`, on S3 only.
    fn cold(&self) {
        let events = [event(self.old, "ann", 1), event(self.old, "bob", 2)];
        put_events(self.root(), &events);
        put_rollup(self.root(), self.old);
        self.sync().unwrap();
        assert_eq!(self.offload(), 1);
    }
    fn rows(&self) -> usize {
        openlens_storage::count_rows(self.root(), "p").unwrap()
    }
}

#[test]
fn every_page_of_a_listing_is_read() {
    let t = Tier::new();
    for i in 0..5 {
        let key = format!("prod/events/project=p{i}/a.parquet");
        t.store.lock().unwrap().insert(key, vec![0; i]);
    }
    assert_eq!(s3::list(&t.cfg, "events/").unwrap().len(), 5);
    assert_eq!(s3::list_prefixes(&t.cfg, "events/").unwrap().len(), 5);
    let sized = s3::list_sized(&t.cfg, "events/").unwrap();
    assert_eq!(
        sized.last(),
        Some(&("events/project=p4/a.parquet".to_owned(), 4))
    );
}

#[test]
fn an_object_of_any_size_is_read_to_a_file() {
    let t = Tier::new();
    let big = vec![7u8; 17 * 1024 * 1024];
    let size = big.len() as u64;
    t.store.lock().unwrap().insert("prod/big".into(), big);
    let to = t.root().join("big");
    s3::get_file(&t.cfg, "big", &to, size).unwrap();
    assert_eq!(fs::metadata(&to).unwrap().len(), size);
    // Another size than the listing gave: not the file that was asked for.
    assert!(s3::get_file(&t.cfg, "big", &to, size + 1).is_err());
}

#[test]
fn a_file_goes_up_in_parts_and_a_failed_one_leaves_none() {
    let t = Tier::new();
    let file = t.root().join("f");
    fs::write(&file, b"0123456789").unwrap();
    s3::put_parts(&t.cfg, "whole", &file, 4).unwrap();
    assert_eq!(
        t.store.lock().unwrap().get("prod/whole").unwrap(),
        b"0123456789"
    );
    t.store
        .lock()
        .unwrap()
        .insert("__refuse__".into(), b"other".to_vec());
    assert!(s3::put_parts(&t.cfg, "other", &file, 4).is_err());
    let store = t.store.lock().unwrap();
    assert!(!store.contains_key("prod/other"));
    assert!(!store.keys().any(|k| k.starts_with("__part__")));
}

#[test]
fn a_file_replaced_on_the_disk_leaves_s3_and_nothing_else_does() {
    let t = Tier::new();
    let day = t.today - chrono::Duration::days(10);
    put_events(t.root(), &[event(day, "ann", 1)]);
    put_events(t.root(), &[event(day, "bob", 2)]);
    t.sync().unwrap();
    assert_eq!(on_s3(&t.store, day), on_disk(t.root(), day));
    // An object this disk never sent is not a replaced file.
    let foreign = format!("prod/{}/foreign.parquet", rel("p", day));
    t.store.lock().unwrap().insert(foreign, b"x".to_vec());

    let now = t.today.and_hms_opt(12, 0, 0).unwrap().and_utc();
    openlens_storage::compact(t.root(), "p", now).unwrap();
    let ids = Forgotten::from([("bob".to_owned(), i64::MAX)]);
    openlens_storage::erase(t.root(), "p", &ids).unwrap();
    t.sync().unwrap();
    let mut want = on_disk(t.root(), day);
    assert_eq!(want.len(), 1);
    want.insert("foreign.parquet".into());
    assert_eq!(on_s3(&t.store, day), want);
}

#[test]
fn a_day_that_fails_does_not_stop_the_others() {
    let t = Tier::new();
    let days: Vec<NaiveDate> = (10..13)
        .map(|d| t.today - chrono::Duration::days(d))
        .collect();
    for (i, day) in days.iter().enumerate() {
        put_events(t.root(), &[event(*day, "ann", i as u32)]);
    }
    let refused = format!("date={}", days[1]);
    t.store
        .lock()
        .unwrap()
        .insert("__refuse__".into(), refused.into_bytes());
    assert!(t.sync().is_err(), "the failure is reported");
    assert!(on_s3(&t.store, days[1]).is_empty());
    for day in [days[0], days[2]] {
        assert_eq!(on_s3(&t.store, day), on_disk(t.root(), day));
    }
    let meta = format!("prod/meta/meta-{}.db", t.today);
    assert!(t.store.lock().unwrap().contains_key(&meta));
}

#[test]
fn another_destination_gets_every_day_again() {
    let mut t = Tier::new();
    let day = t.today - chrono::Duration::days(10);
    put_events(t.root(), &[event(day, "ann", 1)]);
    assert_eq!(t.sync().unwrap(), 2, "the day and meta.db");
    assert_eq!(t.sync().unwrap(), 0);
    // The mark of 0.19.0 names no destination: S3 is asked, and what it
    // has is not sent again.
    let dir = t.root().join(rel("p", day));
    let old_mark = s3::listing(&s3::day_files(&dir).unwrap());
    fs::write(dir.join(MARK), &old_mark).unwrap();
    assert_eq!(t.sync().unwrap(), 0);
    t.cfg.prefix = "second/".into();
    assert_eq!(t.sync().unwrap(), 2);
    let key = format!("second/{}/", rel("p", day));
    assert!(t.store.lock().unwrap().keys().any(|k| k.starts_with(&key)));
    // Also for a mark of 0.19.0.
    fs::write(dir.join(MARK), &old_mark).unwrap();
    t.cfg.prefix = "third/".into();
    assert_eq!(t.sync().unwrap(), 2);
}

#[test]
fn an_event_that_arrives_while_its_day_leaves_the_disk_is_kept() {
    let t = Tier::new();
    put_events(t.root(), &[event(t.old, "ann", 1)]);
    let dir = t.root().join(rel("p", t.old));
    let checked = s3::day_files(&dir).unwrap();
    put_events(t.root(), &[event(t.old, "bob", 2)]);
    leave_disk(&dir, &checked).unwrap();
    assert_eq!(t.rows(), 1, "bob's event came after the check");
}

#[test]
fn late_events_join_a_cold_day() {
    let t = Tier::new();
    put_events(t.root(), &[event(t.old, "ann", 1)]);
    put_rollup(t.root(), t.old);
    t.sync().unwrap();
    assert_eq!(t.offload(), 1);
    put_events(t.root(), &[event(t.old, "bob", 2)]);
    t.sync().unwrap();
    assert_eq!(on_s3(&t.store, t.old).len(), 2, "the cold part stays");
    assert_eq!(t.offload(), 1);
    assert_eq!(t.rows(), 0);
    t.restore().unwrap();
    assert_eq!(t.rows(), 2);
}

/// An import between the checks and the move deletes the day's tables: the
/// day stays on the disk, where the next pass makes them again.
#[test]
fn a_day_whose_tables_went_during_the_checks_does_not_move() {
    let t = Tier::new();
    put_events(t.root(), &[event(t.old, "ann", 1)]);
    t.sync().unwrap();
    let day = ("p", t.old);
    assert!(!offload_day(&t.cfg, t.root(), &t.meta, day, &mut 0).unwrap());
    assert!(cold_days(t.root()).is_empty());
    assert_eq!(t.rows(), 1);
    put_rollup(t.root(), t.old);
    assert!(offload_day(&t.cfg, t.root(), &t.meta, day, &mut 0).unwrap());
}

/// Before 0.19.1 the objects a rewrite replaced stayed on S3.
fn two_versions(t: &Tier, day: NaiveDate) -> String {
    put_events(t.root(), &[event(day, "ann", 1), event(day, "bob", 2)]);
    put_rollup(t.root(), day);
    let dir = t.root().join(rel("p", day));
    let first = s3::day_files(&dir).unwrap().remove(0);
    let key = format!("prod/{}/{}", rel("p", day), s3::name_of(&first));
    let body = fs::read(&first).unwrap();
    t.store.lock().unwrap().insert(key, body);
    let ids = Forgotten::from([("bob".to_owned(), i64::MAX)]);
    openlens_storage::erase_day(t.root(), "p", day, &ids).unwrap();
    s3::name_of(&first)
}

/// Days as 0.19.0 left them: the marker names the files, S3 holds one more.
fn left_by_0_19_0(t: &Tier, days: &[NaiveDate]) -> Vec<String> {
    let first = days.iter().map(|day| two_versions(t, *day)).collect();
    t.sync().unwrap();
    for day in days {
        let dir = t.root().join(rel("p", *day));
        let to = marker(t.root(), "p", *day);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::write(&to, s3::listing(&s3::day_files(&dir).unwrap())).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }
    first
}

#[test]
fn a_day_with_older_versions_on_s3_is_put_in_order_before_it_moves() {
    let t = Tier::new();
    let first = two_versions(&t, t.old);
    t.meta.forget("p", &["bob".to_owned()]).unwrap();
    t.sync().unwrap();
    assert_eq!(on_s3(&t.store, t.old).len(), 2);
    assert_eq!(t.offload(), 0, "S3 lists a file the disk does not have");
    assert_eq!(t.rows(), 1, "neither twice nor erased for nothing");
    t.sync().unwrap();
    assert!(!on_s3(&t.store, t.old).contains(&first));
    assert_eq!(t.offload(), 1);
    t.restore().unwrap();
    assert_eq!(t.rows(), 1);
}

#[test]
fn a_cold_day_with_older_versions_is_put_in_order() {
    let t = Tier::new();
    let first = left_by_0_19_0(&t, &[t.old]).remove(0);
    t.meta.forget("p", &["bob".to_owned()]).unwrap();

    assert_eq!(put_in_order(&t.cfg, t.root(), &t.meta).unwrap(), 1);
    assert!(!t.root().join(rel("p", t.old)).exists());
    let left = on_s3(&t.store, t.old);
    assert!(left.len() == 1 && !left.contains(&first), "{left:?}");
    assert_eq!(put_in_order(&t.cfg, t.root(), &t.meta).unwrap(), 0, "once");
    t.restore().unwrap();
    assert_eq!(t.rows(), 1, "ann once, bob gone");
}

/// A day that 0.19.1 moved holds the paths as clients sent them (D-302).
#[test]
fn a_cold_day_loses_the_query_strings_of_its_paths() {
    let t = Tier::new();
    let mut sent = event(t.old, "ann", 1);
    sent.path = Some("/reset?token=abc".into());
    put_events(t.root(), &[sent]);
    put_rollup(t.root(), t.old);
    t.sync().unwrap();
    assert_eq!(t.offload(), 1);
    let text = fs::read_to_string(t.marker()).unwrap();
    fs::write(t.marker(), text.replace(SETTLED, "settled")).unwrap();
    let before = on_s3(&t.store, t.old);

    assert_eq!(put_in_order(&t.cfg, t.root(), &t.meta).unwrap(), 1);
    assert_eq!(put_in_order(&t.cfg, t.root(), &t.meta).unwrap(), 0, "once");
    let left = on_s3(&t.store, t.old);
    assert!(left.len() == 1 && left.is_disjoint(&before), "{left:?}");
    bring_back(&t.cfg, t.root(), "p", t.old).unwrap();
    assert_eq!(t.rows(), 1);
    let again = openlens_storage::clean_urls_of(t.root(), "p", t.old).unwrap();
    assert_eq!(again, 0, "nothing left to clean");
}

#[test]
fn a_cold_day_s3_does_not_list_keeps_its_marker() {
    let t = Tier::new();
    put_events(t.root(), &[event(t.old, "ann", 1)]);
    put_rollup(t.root(), t.old);
    t.sync().unwrap();
    assert_eq!(t.offload(), 1);
    let mut elsewhere = t.cfg.clone();
    elsewhere.prefix = "elsewhere/".into();
    assert!(restore_project(&elsewhere, t.root(), &t.meta, "p").is_err());
    assert!(!t.root().join(rel("p", t.old)).exists());
    assert_eq!(cold_days(t.root()), [("p".to_owned(), t.old)]);
    // The right destination again: nothing was lost.
    t.restore().unwrap();
    assert_eq!(t.rows(), 1);
}

#[test]
fn an_unreadable_list_of_forgotten_people_leaves_the_erasure_to_do() {
    let t = Tier::new();
    let done = || t.meta.project_setting("p", DONE).unwrap();
    let run = |ids, now| erase_forgotten(&t.cfg, t.root(), &t.meta, "p", ids, now);
    run(Ok(Forgotten::new()), 10).unwrap();
    assert_eq!(done().as_deref(), Some("10"));
    assert!(run(Err("busy".into()), 20).is_err());
    assert_eq!(done().as_deref(), Some("10"));
}

#[test]
fn the_s3_copy_of_a_deleted_project_goes_and_no_other() {
    let t = Tier::new();
    let day = t.old;
    for key in [
        format!("prod/{}/a.parquet", rel("p", day)),
        format!("prod/rollups/v1/project=p/date={day}/person_q.parquet"),
        format!("prod/{}/a.parquet", rel("p-2", day)),
    ] {
        t.store.lock().unwrap().insert(key, b"x".to_vec());
    }
    crate::purge::forget_copy(t.root(), "p").unwrap();
    // A new project of the same id does not get the old one's days.
    assert_eq!(
        authoritative_cold_days(&t.cfg, t.root()).unwrap(),
        [("p-2".to_owned(), day)]
    );
    t.sync().unwrap();
    let store = t.store.lock().unwrap();
    assert!(!store.keys().any(|k| k.contains("project=p/")));
    assert!(store.keys().any(|k| k.contains("project=p-2/")));
    assert!(!crate::purge::copy_pending(t.root(), "p"));
}

/// D-285. A backup put back names the files that a later rewrite replaced.
#[test]
fn a_cold_day_rewritten_since_the_backup_is_still_read() {
    let t = Tier::new();
    t.cold();
    let backup = fs::read(t.marker()).unwrap();
    assert_eq!(t.erase("bob").unwrap(), 1);
    let now = on_s3(&t.store, t.old);
    fs::write(t.marker(), &backup).unwrap();
    // Neither an erasure nor an export stops there.
    assert_eq!(t.erase("bob").unwrap(), 0);
    assert_eq!(marked(t.root(), "p", t.old).unwrap(), now);
    fs::write(t.marker(), &backup).unwrap();
    t.restore().unwrap();
    assert_eq!(t.rows(), 1);
}

#[test]
fn a_cold_day_without_one_of_its_files_does_not_come_back() {
    let t = Tier::new();
    t.cold();
    let first = on_s3(&t.store, t.old);
    put_events(t.root(), &[event(t.old, "carl", 3)]);
    t.sync().unwrap();
    assert_eq!(t.offload(), 1);
    let gone = format!("prod/{}/{}", rel("p", t.old), first.first().unwrap());
    let kept = t.store.lock().unwrap().remove(&gone).unwrap();
    assert!(t.restore().is_err(), "carl's file alone is not the day");
    assert_eq!(cold_days(t.root()), [("p".to_owned(), t.old)]);
    t.store.lock().unwrap().insert(gone, kept);
    t.restore().unwrap();
    assert_eq!(t.rows(), 3);
}

#[test]
fn a_day_comes_back_without_the_people_forgotten_meanwhile() {
    let t = Tier::new();
    t.cold();
    // The hourly pass did not erase bob from the cold days yet.
    t.meta.forget("p", &["bob".to_owned()]).unwrap();
    t.restore().unwrap();
    assert_eq!(t.rows(), 1);
    assert!(cold_days(t.root()).is_empty());
    t.sync().unwrap();
    assert_eq!(on_s3(&t.store, t.old), on_disk(t.root(), t.old));
}

/// D-285. An erasure deletes the tables of a day with events on the disk,
/// here one that came late, and no table is made for a cold day.
#[test]
fn a_cold_day_that_lost_its_tables_stays_on_the_disk_until_they_are_made() {
    let t = Tier::new();
    t.cold();
    put_events(t.root(), &[event(t.old, "carl", 3)]);
    fs::remove_dir_all(t.root().join("rollups")).unwrap();
    assert_eq!(t.erase("bob").unwrap(), 1);
    assert!(cold_days(t.root()).is_empty());
    assert_eq!(t.rows(), 2, "ann and carl, the whole day");
    t.sync().unwrap();
    assert_eq!(on_s3(&t.store, t.old), on_disk(t.root(), t.old));
    assert_eq!(t.offload(), 0);
    put_rollup(t.root(), t.old);
    assert_eq!(t.offload(), 1);
}

#[test]
fn a_bucket_that_refuses_to_delete_does_not_fill_the_disk() {
    let t = Tier::new();
    let days = [t.old, t.old + chrono::Duration::days(1)];
    left_by_0_19_0(&t, &days);
    t.meta.forget("p", &["bob".to_owned()]).unwrap();
    t.refuse_deletes(true);
    let order = || put_in_order(&t.cfg, t.root(), &t.meta);
    assert!(order().is_err());
    assert!(t.erase("bob").is_err());
    assert_eq!(t.rows(), 0, "S3 has the new files: none stays here");
    // The first day came back, and the pass ended there.
    let settled = |day| read_marker(t.root(), "p", day).unwrap().unwrap().settled;
    assert!(!days.iter().any(|d| settled(*d)));
    assert_eq!(on_s3(&t.store, days[1]).len(), 2);
    t.refuse_deletes(false);
    assert_eq!(order().unwrap(), 2);
    for day in days {
        assert_eq!(on_s3(&t.store, day).len(), 1);
        assert!(settled(day));
    }
}

#[test]
fn a_day_waiting_for_its_old_objects_to_go_is_read_from_s3_once() {
    let t = Tier::new();
    two_versions(&t, t.old);
    t.sync().unwrap();
    t.refuse_deletes(true);
    let mark = t.root().join(rel("p", t.old)).join(MARK);
    assert_eq!(t.offload(), 0);
    assert!(!mark.exists(), "read, to be sent again");
    assert!(t.sync().is_err());
    assert_eq!(t.offload(), 0);
    assert!(mark.exists(), "not read again");
    t.refuse_deletes(false);
    t.sync().unwrap();
    assert_eq!(t.offload(), 1);
}

#[test]
fn days_that_cannot_go_back_to_s3_are_few_on_the_disk() {
    let t = Tier::new();
    let days: Vec<NaiveDate> = (0..=IN_ORDER_PER_PASS as i64)
        .map(|n| t.old - chrono::Duration::days(n))
        .collect();
    left_by_0_19_0(&t, &days);
    t.store
        .lock()
        .unwrap()
        .insert("__refuse__".into(), b"date=".to_vec());
    for _ in 0..2 {
        assert_eq!(put_in_order(&t.cfg, t.root(), &t.meta).unwrap(), 0);
        let back = days
            .iter()
            .filter(|d| t.root().join(rel("p", **d)).is_dir());
        assert_eq!(back.count(), IN_ORDER_PER_PASS);
    }
}
