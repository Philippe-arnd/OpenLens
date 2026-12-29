//! Web Vitals explained (#408, #467): worst pages, heaviest part,
//! guilty elements and actions over seeded `$vital` events.

use super::*;

/// `(name, value, extra properties)` of one `$vital`.
type Sent<'a> = (&'a str, f64, &'a str);

/// Ten visits of each page; each visit sends every `$vital` of its page.
fn seed(pages: &[(&str, &[Sent<'_>])]) -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut evs = Vec::new();
    for i in 0..10 {
        for (path, vitals) in pages {
            for (name, v, extra) in *vitals {
                let user = format!("u{i}");
                let props = format!(r#"{{"$name":"{name}","$value":{v}{extra}}}"#);
                let mut e = mk(
                    &E {
                        user: &user,
                        role: "member",
                        session: &user,
                        event: "$vital",
                        mins_ago: 10 + i,
                        feature: None,
                        release: "v1",
                        props: &props,
                    },
                    evs.len(),
                );
                e.path = Some((*path).into());
                evs.push(e);
            }
        }
    }
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

/// An old SDK: `/slow` has a poor LCP mostly spent waiting for the first
/// byte; `/fast` is fine. No attribution at all, so the first byte is named
/// without a cause behind it (#1007).
#[tokio::test]
async fn vitals_rank_the_worst_page_and_lead_with_its_cause() {
    let (_d, q) = seed(&[
        ("/slow", &[("LCP", 7000.0, ""), ("TTFB", 5000.0, "")]),
        ("/fast", &[("LCP", 1200.0, ""), ("TTFB", 200.0, "")]),
    ]);
    let v = openlens_engine::vitals(&q, "p", &Filters::default(), None)
        .await
        .unwrap();
    let lcp = v.iter().find(|r| r.name == "LCP").unwrap();
    assert_ne!(lcp.rating, "good");
    assert_eq!(lcp.worst_pages[0].path, "/slow");
    assert!(lcp.worst_pages[0].p75 > lcp.worst_pages.last().unwrap().p75);
    let h = lcp.heaviest_part.as_ref().unwrap();
    assert_eq!((h.part, h.check, h.pages), ("ttfb", "first_byte", 1));
    assert!(h.share > 0.5);
    // Nothing to attribute: no element, no device, the part still named.
    assert!(lcp.elements.is_empty() && lcp.devices.is_empty());
    assert!(lcp.where_time_goes.is_some());
    // The pages rank by their slow measurements.
    assert_eq!(lcp.worst_pages[0].over_good, lcp.worst_pages[0].samples);
    assert_eq!(lcp.worst_pages.last().unwrap().over_good, 0);
    // FCP is not measured: still explained, without pages.
    let fcp = v.iter().find(|r| r.name == "FCP").unwrap();
    assert!(fcp.p75.is_none() && fcp.worst_pages.is_empty() && !fcp.actions.is_empty());

    // The board explains the same vital, with the same first action.
    let b = board(&q, "p", &Filters::default(), None).await.unwrap();
    let why = b
        .detail
        .vitals_why
        .iter()
        .find(|r| r.name == "LCP")
        .unwrap();
    assert_eq!(why.first_action(), lcp.first_action());
    assert!(b.detail.vitals_why.iter().all(|r| r.rating != "good"));
    // Its p75 is compared with the public limit of poor.
    let on = b.comparisons();
    let c = on
        .iter()
        .find(|c| c.kind == "vital" && c.subject == "LCP")
        .unwrap();
    let p75 = b.vitals.iter().find(|v| v.name == "LCP").unwrap().p75;
    assert_eq!((c.a.value, c.b.value), (p75, 4000.0), "{c:?}");
}

/// A new SDK: `/pricing`'s hero image starts downloading late (the server
/// answers fast). The board names the page, the image and preloading it
/// first, even though the TTFB share alone would not single it out.
#[tokio::test]
async fn a_late_hero_image_is_named_with_preload_first() {
    let hero = r#","$el":"main#hero > img.cover","$el_type":"image","$res":"/img/hero.jpg","$ttfb":300,"$load_delay":3600,"$load_time":300,"$render_delay":300,"$device":"phone""#;
    let fine = r#","$el":"h1.title","$el_type":"text","$ttfb":200,"$load_delay":0,"$load_time":0,"$render_delay":1000,"$device":"desktop""#;
    let (_d, q) = seed(&[
        ("/pricing", &[("LCP", 4500.0, hero), ("TTFB", 300.0, "")]),
        ("/docs", &[("LCP", 1200.0, fine), ("TTFB", 200.0, "")]),
    ]);
    let b = board(&q, "p", &Filters::default(), None).await.unwrap();
    let lcp = b
        .detail
        .vitals_why
        .iter()
        .find(|r| r.name == "LCP")
        .unwrap();
    assert_eq!(lcp.worst_pages[0].path, "/pricing");
    let top = &lcp.elements[0];
    assert_eq!(
        (top.element.as_str(), top.path.as_str()),
        ("main#hero > img.cover", "/pricing")
    );
    assert!(
        lcp.elements.iter().all(|c| c.path != "/docs"),
        "a good page's element is not blamed"
    );
    let first = lcp.first_action().unwrap();
    assert!(
        first.contains("Preload") && first.contains("fetchpriority"),
        "{first}"
    );
    let h = lcp.heaviest_part.as_ref().unwrap();
    assert_eq!((h.part, h.check), ("load_delay", "load"));
    assert!(h.share > 0.5 && h.samples > 0);
    let likely = lcp.where_time_goes.as_deref().unwrap();
    assert!(
        likely.contains("img.cover") && likely.contains("/pricing"),
        "{likely}"
    );
    // Phones are slower than desktops here.
    assert_eq!(lcp.devices[0].device, "phone");
    assert!(lcp.devices[0].p75 > lcp.devices.last().unwrap().p75);
}

/// Half the LCPs carry no device class (#1008): they get an `unknown` row
/// rather than vanishing, and the split adds up to the vital's samples.
#[tokio::test]
async fn measurements_without_a_device_class_get_an_unknown_row() {
    let phone = r#","$device":"phone""#;
    let (_d, q) = seed(&[
        ("/a", &[("LCP", 5000.0, phone)]),
        ("/b", &[("LCP", 3000.0, "")]),
    ]);
    let v = openlens_engine::vitals(&q, "p", &Filters::default(), None)
        .await
        .unwrap();
    let lcp = v.iter().find(|r| r.name == "LCP").unwrap();
    let names: Vec<&str> = lcp.devices.iter().map(|d| d.device.as_str()).collect();
    assert_eq!(names, ["phone", "unknown"]);
    let split: i64 = lcp.devices.iter().map(|d| d.samples).sum();
    assert_eq!(split, lcp.samples);
}

/// A tab opened in the background and painted only when shown, 14 minutes
/// later (#956), sent by an SDK from before the fix: its FCP and LCP do not
/// move the p75 of either, nor the release report's or the worst pages'.
#[tokio::test]
async fn a_page_painted_only_when_shown_does_not_move_the_p75() {
    let lcp = r#","$el":"h1.title","$el_type":"text","$ttfb":300,"$load_delay":0,"$load_time":0,"$render_delay":900"#;
    let late = r#","$el":"h1.title","$el_type":"text","$ttfb":1259,"$load_delay":0,"$load_time":0,"$render_delay":861345"#;
    let seen: &[Sent<'_>] = &[("LCP", 1200.0, lcp), ("FCP", 1100.0, "")];
    let (_a, alone) = seed(&[("/a", seen)]);
    let (_b, with) = seed(&[
        ("/a", seen),
        (
            "/b",
            &[
                ("LCP", 862_604.0, late),
                ("FCP", 862_604.0, ""),
                ("TTFB", 1259.0, ""),
            ],
        ),
    ]);
    let p75 = |v: &[openlens_engine::VitalReport], n: &str| {
        v.iter().find(|r| r.name == n).and_then(|r| r.p75)
    };
    let f = Filters::default();
    let before = openlens_engine::vitals(&alone, "p", &f, None)
        .await
        .unwrap();
    let after = openlens_engine::vitals(&with, "p", &f, None).await.unwrap();
    for n in ["LCP", "FCP"] {
        assert!(p75(&before, n).is_some(), "{n} measured");
        assert_eq!(p75(&before, n), p75(&after, n), "{n}");
    }
    let lcp = after.iter().find(|r| r.name == "LCP").unwrap();
    assert!(lcp.worst_pages.iter().all(|p| p.path != "/b"), "{lcp:?}");
    // The first byte of that load was a real wait: still counted.
    assert!(p75(&after, "TTFB").is_some());
}

/// Slow first bytes spent setting up cold connections (#958): the largest
/// part is the connection, and the board says it with its numbers. An older
/// SDK without the parts gets no part at all, only "unknown".
#[tokio::test]
async fn a_slow_first_byte_on_cold_connections_is_not_blamed_on_the_app() {
    let cold = r#","$wait":5,"$dns":300,"$connect":2100,"$tls":900,"$server":20,"$nav_type":"navigate","$network":"4g","$rtt":50"#;
    let (_d, q) = seed(&[("/", &[("TTFB", 2500.0, cold), ("LCP", 3000.0, "")])]);
    let v = openlens_engine::vitals(&q, "p", &Filters::default(), None)
        .await
        .unwrap();
    let ttfb = v.iter().find(|r| r.name == "TTFB").unwrap();
    let h = ttfb.heaviest_part.as_ref().unwrap();
    assert_eq!((h.part, h.check), ("connection", "connection"));
    assert_eq!(h.samples, ttfb.samples);
    // LCP, mostly that first byte, agrees with TTFB's breakdown (#1007).
    let lcp = v.iter().find(|r| r.name == "LCP").unwrap();
    assert_eq!(lcp.heaviest_part.as_ref().unwrap().check, "connection");
    let b = ttfb.ttfb.as_ref().unwrap();
    assert_eq!(b.networks[0].network, "4g");
    assert_eq!(b.median_rtt_ms, Some(50.0));
    let b = board(&q, "p", &Filters::default(), None).await.unwrap();
    let why = b
        .detail
        .vitals_why
        .iter()
        .find(|r| r.name == "TTFB")
        .unwrap();
    let said = why.ttfb.as_ref().unwrap().sentence();
    assert!(said.contains("connection setup"), "{said}");

    let (_o, old) = seed(&[("/", &[("TTFB", 2500.0, "")])]);
    let v = openlens_engine::vitals(&old, "p", &Filters::default(), None)
        .await
        .unwrap();
    let ttfb = v.iter().find(|r| r.name == "TTFB").unwrap();
    assert!(ttfb.heaviest_part.is_none());
    assert!(
        ttfb.where_time_goes.as_deref().unwrap().contains("unknown"),
        "{ttfb:?}"
    );
}

/// Requests the visitor or the OS interrupted (#958) do not fire a rule on
/// failed requests; the same number of real failures does.
#[tokio::test]
async fn interrupted_requests_do_not_fire_a_rule_on_failed_requests() {
    let spike = |props: &'static str| async move {
        let evs: Vec<_> = (0..6)
            .map(|i| {
                let user = format!("u{i}");
                mk(
                    &E {
                        user: &user,
                        role: "member",
                        session: &user,
                        event: "$request_failed",
                        mins_ago: 2,
                        feature: None,
                        release: "v1",
                        props,
                    },
                    i,
                )
            })
            .collect();
        let rule =
            serde_json::json!({"measure": "failed_requests", "value": 4, "window_minutes": 15});
        let c = crate::alert_rules::check_of(evs, rule, Utc::now()).await;
        c.outcome == openlens_engine::rules::pass::Outcome::Firing
    };
    let failed =
        r#"{"$method":"GET","$path":"/api/tasks","$status":0,"$hidden":false,"$aborted":false}"#;
    let hidden =
        r#"{"$method":"GET","$path":"/api/tasks","$status":0,"$hidden":true,"$aborted":false}"#;
    let aborted =
        r#"{"$method":"GET","$path":"/api/tasks","$status":0,"$hidden":false,"$aborted":true}"#;
    assert!(spike(failed).await);
    assert!(!spike(hidden).await);
    assert!(!spike(aborted).await);
}

/// Per page (#971): a page whose slow first bytes go setting up cold
/// connections and one whose go in the server get different parts, read
/// from the typed columns; files written before them say the same from
/// their text.
#[tokio::test]
async fn each_page_gets_the_cause_of_its_own_slow_first_bytes() {
    let cold = r#","$wait":5,"$dns":300,"$connect":2100,"$tls":900,"$server":20,"$network":"4g","$rtt":50"#;
    let busy =
        r#","$wait":5,"$dns":10,"$connect":30,"$tls":20,"$server":2400,"$network":"4g","$rtt":50"#;
    let (d, q) = seed(&[
        ("/docs", &[("TTFB", 2500.0, cold)]),
        ("/report", &[("TTFB", 2500.0, busy)]),
    ]);
    let breakdown = |q: QueryEngine| async move {
        let v = openlens_engine::vitals(&q, "p", &Filters::default(), None)
            .await
            .unwrap();
        v.into_iter()
            .find(|r| r.name == "TTFB")
            .and_then(|r| r.ttfb)
            .unwrap()
    };
    let new = breakdown(q).await;
    let side = |path: &str| {
        new.pages
            .iter()
            .find(|p| p.path == path)
            .and_then(|p| p.breakdown.leading())
    };
    assert_eq!(side("/docs"), Some("connection"), "{new:#?}");
    assert_eq!(side("/report"), Some("server"), "{new:#?}");
    assert!(
        new.pages.iter().all(|p| !p.pooled),
        "no route stats: no comparison"
    );

    // Old files: without the #971 columns nor `facts_version`.
    let dropped = [
        "ttfb_wait",
        "ttfb_dns",
        "ttfb_connect",
        "ttfb_tls",
        "ttfb_server",
        "net_rtt",
        "net_type",
        "request_interrupted",
        "facts_version",
    ];
    rewrite(d.path(), |b| {
        let cols: Vec<usize> = (0..b.num_columns())
            .filter(|&i| !dropped.contains(&b.schema().field(i).name().as_str()))
            .collect();
        b.project(&cols).unwrap()
    });
    let old = breakdown(QueryEngine::new(d.path(), Limits::default())).await;
    assert_eq!(
        serde_json::to_string(&old).unwrap(),
        serde_json::to_string(&new).unwrap(),
        "the text alone"
    );
}

/// Rewrite every stored file of `dir` through `f`.
pub(crate) fn rewrite(
    dir: &std::path::Path,
    f: impl Fn(&arrow::array::RecordBatch) -> arrow::array::RecordBatch,
) {
    use parquet::arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder};
    let mut todo = vec![dir.join("events")];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "parquet") {
                let r = ParquetRecordBatchReaderBuilder::try_new(std::fs::File::open(&p).unwrap())
                    .unwrap()
                    .build()
                    .unwrap();
                let out: Vec<_> = r.map(|b| f(&b.unwrap())).collect();
                let mut w =
                    ArrowWriter::try_new(std::fs::File::create(&p).unwrap(), out[0].schema(), None)
                        .unwrap();
                for b in &out {
                    w.write(b).unwrap();
                }
                w.close().unwrap();
            }
        }
    }
}

/// What the board and the Web Vitals page say about the vitals, as JSON.
async fn told(q: &QueryEngine) -> String {
    let b = board(q, "p", &Filters::default(), None).await.unwrap();
    let page = openlens_engine::vitals(q, "p", &Filters::default(), None)
        .await
        .unwrap();
    serde_json::to_string(&(&b.vitals, &b.detail.vitals_why, &page)).unwrap()
}

/// Files written before the typed columns (#449) have none: the board and
/// the Web Vitals page say the same on them as on new files. And on new
/// files they read only the typed columns: emptying `properties` changes
/// nothing.
#[tokio::test]
async fn old_files_without_typed_columns_and_new_ones_say_the_same() {
    let hero = r#","$el":"main#hero > img.cover","$el_type":"image","$res":"/img/hero.jpg","$ttfb":300,"$load_delay":3600,"$load_time":300,"$render_delay":300,"$device":"phone""#;
    let tap = r#","$el":"button.buy","$input":"pointer","$input_delay":40,"$processing":400,"$presentation":60,"$device":"tablet""#;
    let (d, q) = seed(&[
        (
            "/pricing",
            &[
                ("LCP", 4500.0, hero),
                ("INP", 520.0, tap),
                ("TTFB", 300.0, ""),
            ],
        ),
        (
            "/docs",
            &[("LCP", 1200.0, ""), ("CLS", 0.3, r#","$el":"div.ad""#)],
        ),
    ]);
    let new = told(&q).await;
    assert!(
        new.contains("img.cover") && new.contains("button.buy"),
        "{new}"
    );

    let keep = |b: &arrow::array::RecordBatch, drop: &dyn Fn(&str) -> bool| {
        let cols: Vec<usize> = (0..b.num_columns())
            .filter(|&i| !drop(b.schema().field(i).name()))
            .collect();
        b.project(&cols).unwrap()
    };
    // New files whose text says nothing: the typed columns alone.
    let typed = tempfile::tempdir().unwrap();
    copy(d.path(), typed.path());
    rewrite(typed.path(), |b| {
        let i = b.schema().index_of("properties").unwrap();
        let mut cols = b.columns().to_vec();
        cols[i] = std::sync::Arc::new(arrow::array::StringArray::from(vec!["{}"; b.num_rows()]));
        arrow::array::RecordBatch::try_new(b.schema(), cols).unwrap()
    });
    let q = QueryEngine::new(typed.path(), Limits::default());
    assert_eq!(told(&q).await, new, "the typed columns alone");

    // Old files: the text alone.
    rewrite(d.path(), |b| keep(b, &|n| n.starts_with("vital_")));
    let q = QueryEngine::new(d.path(), Limits::default());
    assert_eq!(told(&q).await, new, "the text alone");
}

pub(crate) fn copy(from: &std::path::Path, to: &std::path::Path) {
    for e in std::fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let dst = to.join(p.file_name().unwrap());
        if p.is_dir() {
            std::fs::create_dir_all(&dst).unwrap();
            copy(&p, &dst);
        } else {
            std::fs::copy(&p, &dst).unwrap();
        }
    }
}
