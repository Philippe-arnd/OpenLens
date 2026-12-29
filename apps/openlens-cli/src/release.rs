//! `openlens-cli release` (#521, part 4 of #237, D-066): record a release
//! from the deploy step with its commit range, upload its source maps, and
//! wait for the finding on it when asked. Also `openlens-cli sourcemaps`, the
//! upload on its own.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::{Body, Client, api_error, out, query_value};

/// How `--wait` polls for the finding.
struct Polling {
    /// For how long.
    total: Duration,
    /// Time between two polls.
    every: Duration,
}

const POLLING: Polling = Polling {
    total: Duration::from_secs(30 * 60),
    every: Duration::from_secs(30),
};

/// Upload every `*.map` file under `dir` for `release`.
pub(crate) fn sourcemaps(
    c: &Client,
    project: &str,
    release: &str,
    dir: &Path,
) -> Result<bool, String> {
    let (v, ok) = upload(c, project, release, dir)?;
    out(&v);
    Ok(ok)
}

/// The text of the source maps `files`, which have the same name. The server
/// keeps one per name: when they are not the same, a position read from one
/// would be wrong for the errors of the others.
fn one_map(files: &[&Path]) -> Result<String, String> {
    let mut kept: Option<String> = None;
    for p in files {
        let text =
            std::fs::read_to_string(p).map_err(|e| format!("cannot read {}: {e}", p.display()))?;
        if kept.as_ref().is_some_and(|k| *k != text) {
            return Err(
                "another file of this build has the same name and another source map, and only \
                 one is kept per name: give the bundles names of their own, with a hash for example"
                    .to_owned(),
            );
        }
        kept = Some(text);
    }
    kept.ok_or_else(|| "no file".to_owned())
}

/// Upload every `*.map` file under `dir` for `release`: what was uploaded
/// and what failed, and whether at least one was and none failed. When the
/// server cannot be reached, the maps after that are in `not_sent`.
fn upload(c: &Client, project: &str, release: &str, dir: &Path) -> Result<(Value, bool), String> {
    let mut maps = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let entries =
            std::fs::read_dir(&d).map_err(|e| format!("cannot read {}: {e}", d.display()))?;
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "map") {
                maps.push(p);
            }
        }
    }
    let rel: String = release
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || "-_.@+".contains(ch) {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let (mut uploaded, mut failed, mut not_sent) = (Vec::new(), Vec::new(), Vec::new());
    let mut by_name: BTreeMap<&str, Vec<&Path>> = BTreeMap::new();
    for p in &maps {
        match p.file_stem().and_then(|s| s.to_str()) {
            Some(bundle) => by_name.entry(bundle).or_default().push(p),
            None => failed.push(json!({
                "file": p.display().to_string(), "error": "its name is not UTF-8",
            })),
        }
    }
    let mut reached = true;
    for (bundle, files) in by_name {
        if !reached {
            not_sent.push(bundle.to_owned());
            continue;
        }
        let path = format!(
            "/api/projects/{}/sourcemaps/{rel}/{}",
            query_value(project),
            query_value(bundle)
        );
        let sent = one_map(&files).map(|text| c.call("PUT", &path, Some(Body::Text(text))));
        let error = match sent {
            Ok(Ok((200, _))) => {
                uploaded.push(bundle.to_owned());
                continue;
            }
            Ok(Ok((_, v))) => v["error"].clone(),
            // The next ones would wait as long, for nothing.
            Ok(Err(e)) => {
                reached = false;
                json!(e)
            }
            Err(e) => json!(e),
        };
        for p in files {
            failed.push(json!({ "file": p.display().to_string(), "error": error }));
        }
    }
    let good = failed.is_empty() && !maps.is_empty();
    let mut report = json!({ "release": rel, "uploaded": uploaded, "failed": failed });
    if !not_sent.is_empty() {
        report["not_sent"] = json!(not_sent);
    }
    Ok((report, good))
}

/// What `openlens-cli release` was given.
pub(crate) struct Args<'a> {
    pub(crate) project: &'a str,
    pub(crate) name: &'a str,
    pub(crate) commit: Option<&'a str>,
    pub(crate) from: Option<&'a str>,
    pub(crate) env: &'a str,
    pub(crate) sourcemaps: Option<&'a Path>,
    pub(crate) wait: bool,
}

/// `openlens-cli release`, from its command line.
pub(crate) fn run(c: &Client, cmd: &crate::commands::Command) -> Result<bool, String> {
    let crate::commands::Command::Release {
        name,
        project,
        commit,
        from,
        env,
        sourcemaps,
        wait,
    } = cmd
    else {
        return Err("not the release command".to_owned());
    };
    let args = Args {
        project,
        name,
        commit: commit.as_deref(),
        from: from.as_deref(),
        env,
        sourcemaps: sourcemaps.as_deref(),
        wait: *wait,
    };
    let (report, ok) = release(c, &args, &POLLING)?;
    out(&report);
    Ok(ok)
}

/// Record the release (`releases.record`), upload its source maps, and
/// with `wait` poll the releases list until someone, a person or an agent,
/// recorded a finding on it (#1145). Returns the report, and false when an
/// upload failed, the finding says it regressed, or none was read in time.
/// Once the release is recorded, nothing loses the report (#1187): what
/// fails after that is said in it.
///
/// With a commit, it first asks the server where the range starts (unless
/// `--from` says it), then reads from the local git history when the
/// range's first commit was made, the start of the lead time (#633), and
/// records the impact of the range's files against the commit (#1089).
fn release(c: &Client, a: &Args<'_>, polling: &Polling) -> Result<(Value, bool), String> {
    let path = format!("/api/projects/{}/releases", query_value(a.project));
    let body = |from: Option<&str>, first: Option<i64>, dry_run: bool| {
        json!({
            "release": a.name,
            "commit": a.commit,
            "from": from,
            "environment": a.env,
            "first_commit_at": first,
            "dry_run": dry_run,
        })
    };
    let mut from = a.from.map(str::to_owned);
    let mut lead_note = None;
    let mut first = None;
    if let Some(commit) = a.commit {
        if from.is_none() {
            let (status, v) = c.call("POST", &path, Some(Body::Json(body(None, None, true))))?;
            if status != 200 {
                return Err(format!(
                    "the release was not recorded: {}",
                    api_error(status, &v)
                ));
            }
            from = v["from"].as_str().map(str::to_owned);
        }
        match from.as_deref() {
            Some(f) => match first_commit_time(f, commit) {
                Ok(t) => first = Some(t),
                Err(e) => lead_note = Some(e),
            },
            None => {
                lead_note = Some(
                    "lead time unknown: the range has no start yet (first release recorded \
                     here; pass --from to give one)"
                        .to_owned(),
                );
            }
        }
    }
    let (status, recorded) = c.call(
        "POST",
        &path,
        Some(Body::Json(body(from.as_deref(), first, false))),
    )?;
    if status != 200 {
        return Err(format!(
            "the release was not recorded: {}",
            api_error(status, &recorded)
        ));
    }
    if recorded["duplicate"].as_bool() == Some(true) {
        // On stderr: stdout stays one JSON document (#1003).
        eprintln!(
            "duplicate, already recorded: release {} of commit {} in {}",
            recorded["release"].as_str().unwrap_or(a.name),
            recorded["commit"].as_str().unwrap_or("-"),
            recorded["environment"].as_str().unwrap_or(a.env),
        );
    }
    let mut report = json!({ "recorded": recorded });
    if let Some(n) = lead_note {
        report["lead_time_note"] = json!(n);
    }
    // The guardrails this release lists first (#1089), from the range the
    // server kept.
    if let (Some(from), Some(commit)) = (recorded["from"].as_str(), recorded["commit"].as_str()) {
        let env = recorded["environment"].as_str().unwrap_or(a.env);
        report["impact"] = crate::impact::arm(c, a.project, from, commit, env);
    }
    let mut ok = true;
    if let Some(dir) = a.sourcemaps {
        let (v, good) =
            upload(c, a.project, a.name, dir).unwrap_or_else(|e| (json!({ "error": e }), false));
        report["sourcemaps"] = v;
        ok &= good;
    }
    if a.wait {
        // The name and environment as the server kept them.
        let name = recorded["release"].as_str().unwrap_or(a.name);
        let env = recorded["environment"].as_str().unwrap_or(a.env);
        let later = format!(
            "Read it later with MCP `releases` (or GET /api/projects/{}/releases).",
            a.project
        );
        match wait_for_finding(c, a.project, name, env, polling) {
            Ok(Some(f)) => {
                ok &= !regressed(&f);
                report["finding"] = f;
            }
            Ok(None) => {
                ok = false;
                report["finding"] = Value::Null;
                report["note"] = json!(format!(
                    "no finding on it after {} minutes: OpenLens gives no verdict, a person or an \
                     agent records it (MCP `release_report`, then `record_finding`). {later}",
                    polling.total.as_secs() / 60
                ));
            }
            Err(e) => {
                ok = false;
                report["finding"] = Value::Null;
                report["note"] = json!(format!(
                    "the release is recorded, but whether it has a finding could not be read: \
                     {e}. {later}"
                ));
            }
        }
    }
    Ok((report, ok))
}

/// Commits of a range read from git at most: past it the range is too
/// long to be one release.
const MAX_RANGE_COMMITS: &str = "10000";

/// When the oldest commit of `from..commit` was written (author time,
/// Unix seconds), from the git checkout in the current directory, or why
/// it cannot be read.
fn first_commit_time(from: &str, commit: &str) -> Result<i64, String> {
    let hex = |c: &str| (7..=64).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_hexdigit());
    if !hex(from) || !hex(commit) {
        return Err("lead time unknown: the range's commits are not commit hashes".to_owned());
    }
    let out = std::process::Command::new("git")
        .args([
            "log",
            "--no-merges",
            "--format=%at",
            "--max-count",
            MAX_RANGE_COMMITS,
        ])
        .arg(format!("{from}..{commit}"))
        .arg("--")
        .output()
        .map_err(|e| format!("lead time unknown: cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "lead time unknown: git cannot read {from}..{commit} here (run in the app's checkout, \
             with its history: actions/checkout needs fetch-depth: 0): {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    oldest(&String::from_utf8_lossy(&out.stdout))
        .ok_or_else(|| format!("lead time unknown: no commit in {from}..{commit}"))
}

/// The smallest Unix time in `git log --format=%at` output.
fn oldest(log: &str) -> Option<i64> {
    log.lines().filter_map(|l| l.trim().parse().ok()).min()
}

/// Poll the project's releases until `name` in `env` has a finding, or the
/// time is up. A network error or a 5xx passes (a restart, a deploy of
/// OpenLens itself), so it is tried again (#1187); any other refusal does
/// not, and stops the wait.
fn wait_for_finding(
    c: &Client,
    project: &str,
    name: &str,
    env: &str,
    polling: &Polling,
) -> Result<Option<Value>, String> {
    let path = format!(
        "/api/projects/{}/releases?env={}",
        query_value(project),
        query_value(env)
    );
    let deadline = Instant::now() + polling.total;
    loop {
        let failed = match c.call("GET", &path, None) {
            Ok((200, v)) => {
                if let Some(f) = finding_of(&v, name, env) {
                    return Ok(Some(f));
                }
                None
            }
            Ok((status, v)) if status >= 500 => Some(api_error(status, &v)),
            Ok((status, v)) => return Err(api_error(status, &v)),
            Err(e) => Some(e),
        };
        if Instant::now() + polling.every > deadline {
            return failed.map_or(Ok(None), Err);
        }
        std::thread::sleep(polling.every);
    }
}

/// The finding on `name` in `env` in a releases list, once it has one.
fn finding_of(list: &Value, name: &str, env: &str) -> Option<Value> {
    list["releases"]
        .as_array()?
        .iter()
        .find(|r| r["release"] == name && r["environment"] == env)
        .map(|r| r["finding"].clone())
        .filter(|f| !conclusion(f).is_null())
}

/// What a finding concludes.
fn conclusion(f: &Value) -> &Value {
    &f["conclusion"]
}

/// Whether a finding says the release regressed.
fn regressed(f: &Value) -> bool {
    conclusion(f).as_str() == Some("regressed")
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::Cli;
    use crate::commands::Command;
    use crate::http_tests::scripted;

    /// `release v2 --wait` against scripted answers, the first being that
    /// of the recording.
    fn waited(
        total: Duration,
        polls: Vec<Option<(u16, String)>>,
        sourcemaps: Option<&Path>,
    ) -> (Value, bool) {
        let recorded = json!({ "release": "v2", "environment": "production" });
        let mut answers = vec![Some((200, recorded.to_string()))];
        answers.extend(polls);
        let (c, _) = scripted(answers);
        let args = Args {
            project: "p",
            name: "v2",
            commit: None,
            from: None,
            env: "production",
            sourcemaps,
            wait: true,
        };
        let every = Duration::from_millis(1);
        let got = release(&c, &args, &Polling { total, every }).unwrap();
        assert_eq!(got.0["recorded"], recorded, "never lost");
        got
    }

    fn healthy() -> Option<(u16, String)> {
        let list = json!({ "releases": [{ "release": "v2", "environment": "production",
            "finding": { "conclusion": "healthy" } }] });
        Some((200, list.to_string()))
    }

    #[test]
    fn the_wait_survives_failed_polls() {
        let down = Some((503, json!({ "code": "unavailable" }).to_string()));
        let polls = vec![None, down, healthy()];
        let (report, ok) = waited(Duration::from_secs(20), polls, None);
        assert!(ok, "{report}");
        assert_eq!(report["finding"]["conclusion"], "healthy");
        assert!(report.get("verdict").is_none(), "{report}");
    }

    #[test]
    fn a_wait_that_gives_up_still_reports_the_release() {
        let (report, ok) = waited(Duration::ZERO, vec![None], None);
        assert!(!ok);
        assert_eq!(report.get("finding"), Some(&Value::Null), "{report}");
        assert!(report.get("verdict").is_none(), "{report}");
        let note = report["note"].as_str().unwrap();
        assert!(note.contains("the release is recorded"), "{note}");

        // A refusal is not tried again.
        let no = json!({ "code": "forbidden", "message": "read scope" });
        let polls = vec![Some((403, no.to_string())), healthy()];
        let (report, ok) = waited(Duration::from_secs(20), polls, None);
        assert!(!ok);
        let note = report["note"].as_str().unwrap();
        assert!(note.contains("HTTP 403"), "{note}");
    }

    #[test]
    fn source_maps_that_cannot_be_read_do_not_lose_the_release() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let (report, ok) = waited(Duration::ZERO, vec![healthy()], Some(&gone));
        assert!(!ok);
        assert!(report["sourcemaps"]["error"].is_string(), "{report}");
        assert_eq!(report["finding"]["conclusion"], "healthy");
    }

    /// A build with a map for each name and content.
    fn build(maps: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in maps {
            let p = dir.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        dir
    }

    /// Two bundles of one name would share a map: neither is uploaded, and
    /// it is said. The same map twice is sent once.
    #[test]
    fn source_maps_of_one_name_do_not_replace_each_other() {
        let dir = build(&[
            ("admin/index.js.map", "{1}"),
            ("app/index.js.map", "{2}"),
            ("admin/vendor.js.map", "{3}"),
            ("app/vendor.js.map", "{3}"),
            ("app/main.js.map", "{4}"),
        ]);
        let stored = || Some((200, "{}".to_owned()));
        let (c, seen) = scripted(vec![stored(), stored()]);
        let (v, ok) = upload(&c, "p", "web/1.4.2", dir.path()).unwrap();
        assert!(!ok);
        assert_eq!(v["uploaded"], json!(["main.js", "vendor.js"]));
        let failed = v["failed"].as_array().unwrap();
        assert_eq!(failed.len(), 2, "{v}");
        for f in failed {
            assert!(f["file"].as_str().unwrap().ends_with("index.js.map"));
            assert!(f["error"].as_str().unwrap().contains("same name"));
        }
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen[0].starts_with("PUT /api/projects/p/sourcemaps/web_1.4.2/main.js "));
    }

    /// The server goes away in the middle: what it has is still listed.
    #[test]
    fn an_upload_that_stops_says_what_was_sent() {
        let dir = build(&[("a.js.map", "{}"), ("b.js.map", "{}"), ("c.js.map", "{}")]);
        let (c, _) = scripted(vec![Some((200, "{}".to_owned())), None]);
        let (v, ok) = upload(&c, "p", "v1", dir.path()).unwrap();
        assert!(!ok);
        assert_eq!(v["uploaded"], json!(["a.js"]));
        let failed = v["failed"].as_array().unwrap();
        assert_eq!(failed.len(), 1, "{v}");
        assert!(failed[0]["file"].as_str().unwrap().ends_with("b.js.map"));
        assert_eq!(v["not_sent"], json!(["c.js"]));
    }

    #[test]
    fn release_takes_its_range_source_maps_and_wait() {
        let cli = Cli::try_parse_from([
            "openlens-cli",
            "release",
            "v1.4.0",
            "--commit",
            "0123456789abcdef",
            "--from",
            "fedcba9876543210",
            "--env",
            "staging",
            "--sourcemaps",
            "dist",
            "--wait",
        ])
        .unwrap();
        let Command::Release {
            name,
            project,
            commit,
            from,
            env,
            sourcemaps,
            wait,
        } = cli.command
        else {
            panic!("not the release command");
        };
        assert_eq!(name, "v1.4.0");
        assert_eq!(project, "default");
        assert_eq!(commit.as_deref(), Some("0123456789abcdef"));
        assert_eq!(from.as_deref(), Some("fedcba9876543210"));
        assert_eq!(env, "staging");
        assert_eq!(sourcemaps, Some(std::path::PathBuf::from("dist")));
        assert!(wait);

        // Only the name is required; the range then starts at the
        // previous release, and nothing waits.
        let cli = Cli::try_parse_from(["openlens-cli", "release", "v2"]).unwrap();
        let Command::Release {
            env, from, wait, ..
        } = cli.command
        else {
            panic!("not the release command");
        };
        assert_eq!((env.as_str(), from, wait), ("production", None, false));
        assert!(Cli::try_parse_from(["openlens-cli", "release"]).is_err());
    }

    #[test]
    fn the_range_starts_at_its_oldest_commit_whatever_the_log_order() {
        let log = "1700000300\n1700000100\n\n1700000200\n";
        let first = oldest(log).unwrap();
        assert!(
            log.lines()
                .filter_map(|l| l.parse::<i64>().ok())
                .all(|t| t >= first)
        );
        assert_eq!(oldest(""), None);
        assert!(
            first_commit_time("--output=x", "0123456789abcdef")
                .unwrap_err()
                .contains("not commit hashes"),
            "an option is never passed to git"
        );
    }

    #[test]
    fn the_wait_stops_on_this_release_s_finding_only() {
        let list = json!({"releases": [
            {"release": "v2", "environment": "production"},
            {"release": "v2", "environment": "staging",
             "finding": {"conclusion": "healthy", "author": "agent"}},
            {"release": "v1", "environment": "production",
             "finding": {"conclusion": "regressed", "author": "agent"}},
        ]});
        assert_eq!(finding_of(&list, "v2", "production"), None, "not yet");
        assert_eq!(finding_of(&list, "v9", "production"), None, "not listed");
        let staged = finding_of(&list, "v2", "staging").unwrap();
        assert!(!regressed(&staged));
        let old = finding_of(&list, "v1", "production").unwrap();
        assert!(regressed(&old));
        assert_eq!(conclusion(&old), "regressed");
    }
}
