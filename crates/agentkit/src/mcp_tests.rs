//! Tests of the MCP tools in `mcp.rs`, kept apart for the file length limit (#307).
use super::*;

/// #667: a value an agent passes reaches the server as itself. `+`,
/// spaces, `&`, `#`, `?`, `/` and `%` used to be stripped or misread
/// (a release `1.4.0+build.7` became `1.4.0 build.7`).
#[test]
fn values_reach_the_url_unchanged() {
    fn decode(e: &str) -> Vec<u8> {
        let b = e.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' {
                out.push(u8::from_str_radix(&e[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        out
    }
    for v in [
        "1.4.0+build.7",
        "v2 beta",
        "a&b=c#d?e",
        "p/flags/x?",
        "é%2F",
        "",
    ] {
        let e = enc(v);
        assert!(
            e.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.~%".contains(&b)),
            "{e} has a character with a meaning in a URL"
        );
        assert_eq!(decode(&e), v.as_bytes(), "{v} round-trips");
    }
}

#[test]
fn every_tool_call_handles_is_listed_for_agents() {
    let dir = tempfile::tempdir().unwrap();
    let client = crate::Offline;
    let tools = OpenLensTools::new(client, dir.path(), dir.path(), Profile::All).unwrap();
    let listed: Vec<&str> = tools.list().iter().map(|t| t.name).collect();
    // Parse the dispatch arms of `call` from this file, so a new arm
    // without a ToolSpec fails here.
    let src = include_str!("mcp.rs");
    let body = &src[src.find("fn call(&self").unwrap()..src.find("#[cfg(test)]").unwrap()];
    let mut checked = 0;
    for line in body.lines().map(str::trim) {
        if !line.ends_with("=> {") && !line.contains("\" =>") {
            continue;
        }
        let arm = line.split("=>").next().unwrap_or("");
        for name in arm.split('|').map(|n| n.trim().trim_matches('"')) {
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                assert!(
                    listed.contains(&name),
                    "tool `{name}` is handled but not listed"
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 12, "parsed only {checked} dispatch names");
}

#[test]
fn files_outside_the_read_root_are_refused_even_when_they_exist() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("app");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("ok.yaml"), "x").unwrap();
    std::fs::write(dir.path().join("secret.txt"), "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path().join("secret.txt"), root.join("link.txt")).unwrap();
    let client = crate::Offline;
    let tools = OpenLensTools::new(client, &root, &root, Profile::All).unwrap();
    assert!(crate::mcp_files::readable(tools.read_root.as_deref(), "ok.yaml").is_ok());
    assert!(crate::mcp_files::readable(tools.read_root.as_deref(), "../secret.txt").is_err());
    #[cfg(unix)]
    assert!(
        crate::mcp_files::readable(tools.read_root.as_deref(), "link.txt").is_err(),
        "a symlink cannot point out of the root"
    );
}

/// GHSA-cw55-f4wj-33cv: a file under the read root is read once, bounded,
/// and never through a link that leads out of the root.
#[test]
fn files_under_the_read_root_are_bounded_and_never_read_through_a_link_out() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("app");
    std::fs::create_dir(&root).unwrap();
    let map = "features:\n  - key: home\n    name: Home\n    entry: { routes: ['/'] }\n";
    std::fs::write(root.join("openlens.features.yaml"), map).unwrap();
    let limit = usize::try_from(crate::mcp_files::MAX_FILE).unwrap();
    std::fs::write(root.join("big.yaml"), "x".repeat(limit + 1)).unwrap();
    std::fs::write(dir.path().join("secret.txt"), "secret").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path().join("secret.txt"), root.join("link.yaml")).unwrap();
    let tools = OpenLensTools::new(crate::Offline, &root, &root, Profile::All).unwrap();
    let read = |file: &str| {
        crate::mcp_files::map_text(tools.read_root.as_deref(), &json!({ "file": file }))
    };
    assert_eq!(read("openlens.features.yaml").unwrap(), map);
    let err = read("big.yaml").unwrap_err();
    assert!(err.contains("4 MiB"), "{err}");
    #[cfg(unix)]
    assert!(read("link.yaml").is_err(), "a link leads out of the root");
}

#[test]
fn sql_returns_at_most_the_row_cap_and_says_it_cut() {
    let rows = |n: usize| (0..n).map(|i| json!({ "n": i })).collect::<Vec<_>>();
    let answer = |n: usize, truncated: bool| SqlRows {
        rows: rows(n),
        truncated,
    };
    let cut = capped_rows(answer(10_000, false), &json!({}));
    assert_eq!(cut["truncated"], true);
    let shown = cut["rows"].as_array().unwrap().len();
    assert!(shown < 10_000);
    assert_eq!(cut["shown"], shown);
    assert_eq!(cut["total"], 10_000);
    assert!(cut.get("total_is_a_minimum").is_none(), "10,000 is all");
    let asked = capped_rows(answer(10_000, false), &json!({ "limit": 1_000_000 }));
    assert!(
        asked["rows"].as_array().unwrap().len() < 10_000,
        "the maximum holds"
    );
    assert!(
        asked["rows"].as_array().unwrap().len() > shown,
        "a larger limit gives more"
    );
    let small = capped_rows(answer(3, false), &json!({}));
    assert_eq!(
        small,
        json!({ "rows": rows(3) }),
        "a small result is unchanged"
    );
}

/// The server stops at a number of rows and says so: whoever reads them
/// must not take that number for the count.
#[test]
fn sql_says_when_the_server_itself_cut_the_answer() {
    struct Cut;
    impl Api for Cut {
        fn call(&self, _: &str, _: &str, _: Option<Body>) -> Result<(u16, Value), String> {
            let rows = vec![json!({ "id": "a" }); 300];
            Ok((200, json!({ "rows": rows, "truncated": true })))
        }
    }
    let read = Cut.sql("app", "SELECT DISTINCT distinct_id AS id FROM events");
    let read = read.unwrap();
    assert!(read.truncated && read.rows.len() == 300);
    // As `openlens-cli sql` prints it.
    let printed = read.to_json();
    assert_eq!(printed["truncated"], true);
    assert!(printed["hint"].as_str().unwrap().contains("300 rows"));
    let tools = OpenLensTools::without_files(Cut, Profile::All);
    for args in [
        json!({ "query": "SELECT 1" }),
        json!({ "query": "SELECT 1", "limit": 1000 }),
    ] {
        let v = tools.call("sql", &args).unwrap();
        assert_eq!(v["truncated"], true, "{args}");
        assert_eq!(v["total_is_a_minimum"], true, "{args}");
        assert!(v["note"].as_str().unwrap().contains("count(*)"), "{args}");
    }
}

/// Records the paths asked for, each with its JSON body.
#[derive(Default)]
struct Paths(std::sync::Mutex<Vec<String>>);

impl Api for Paths {
    fn call(&self, _: &str, path: &str, body: Option<Body>) -> Result<(u16, Value), String> {
        let sent = match body {
            Some(Body::Json(v)) => format!("{path} {v}"),
            _ => path.to_owned(),
        };
        self.0.lock().unwrap().push(sent);
        Ok((200, json!({})))
    }
}

/// An argument in a tool's schema reaches the server: one that is dropped
/// answers for the whole project, as if the agent had not asked.
#[test]
fn listed_filters_reach_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let tools = OpenLensTools::new(Paths::default(), dir.path(), dir.path(), Profile::All).unwrap();
    let args = json!({ "project": "a/b", "env": "staging", "role": "owner", "release": "1.4",
        "limit": 7, "idle_days": 8, "window": "7d", "since": "1.3", "from": "2026-12-01",
        "to": "2026-12-02", "sort": "sessions" });
    for (tool, parts) in [
        (
            "errors",
            &[
                "env=staging",
                "role=owner",
                "release=1.4",
                "sort=sessions",
                "window=7d",
                "since=1.3",
                "from=2026-12-01",
                "to=2026-12-02",
            ][..],
        ),
        ("vitals", &["env=staging", "role=owner", "release=1.4"]),
        ("recurring_revenue", &["env=staging", "limit=7"]),
        ("people", &["env=staging", "role=owner", "release=1.4"]),
        ("churn", &["env=staging", "role=owner", "release=1.4"]),
        (
            "create_winback_flag",
            &[
                r#""env":"staging""#,
                r#""role":"owner""#,
                r#""release":"1.4""#,
                r#""idle_days":8"#,
            ],
        ),
        ("digest", &[]),
    ] {
        tools.call(tool, &args).unwrap();
        let path = tools.client.0.lock().unwrap().last().cloned().unwrap();
        assert!(path.starts_with("/api/projects/a%2Fb/"), "{tool}: {path}");
        for part in parts {
            assert!(path.contains(part), "{tool} dropped {part}: {path}");
        }
    }
}
