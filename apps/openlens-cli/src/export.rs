//! `openlens-cli export`: the raw events of a range of days in one JSONL
//! file, a day at a time. A day is written as it arrives: it can be far
//! larger than what [`Client::call`] reads, and take the server longer.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::time::Duration;

use chrono::NaiveDate;
use openlens_agentkit::query_value;
use serde_json::{Value, json};

use crate::{Client, api_error, out};

/// The largest day read, in bytes: the server stops at 500,000 events.
const MAX_DAY: u64 = 64 << 30;
/// The longest a day may take: the server reads for 2 minutes at most,
/// the rest is the transfer.
const TIMEOUT: Duration = Duration::from_secs(1_800);
/// The longest refusal read, in bytes.
const MAX_ERROR: u64 = 1 << 20;

/// Days exported at once, at most.
const MAX_DAYS: i64 = 366;

/// Every day from `from` to `to`, both included, as YYYY-MM-DD.
fn days(from: &str, to: &str) -> Result<Vec<String>, String> {
    let day = |d: &str| {
        NaiveDate::parse_from_str(d, "%Y-%m-%d")
            .map_err(|_| format!("{d} is not a day (YYYY-MM-DD)"))
    };
    let (first, last) = (day(from)?, day(to)?);
    if last < first {
        return Err(format!("--from {from} is after --to {to}"));
    }
    if (last - first).num_days() >= MAX_DAYS {
        return Err(format!("export at most {MAX_DAYS} days at a time"));
    }
    let days = first.iter_days().take_while(|d| *d <= last);
    Ok(days.map(|d| d.to_string()).collect())
}

/// Create the file `path` with `write`, once all of it is written: until
/// then it is `path.part`, and the file that was there stays.
fn replace<T>(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> Result<T, String>,
) -> Result<T, String> {
    let create = |p: &Path| {
        std::fs::File::create(p).map_err(|e| format!("cannot write {}: {e}", p.display()))
    };
    let old = std::fs::metadata(path).ok();
    // `/dev/stdout`, a named pipe: nothing to keep.
    if old.as_ref().is_some_and(|m| !m.is_file()) {
        return write(&mut create(path)?);
    }
    // The file of a link, so that the link stays.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut part = path.clone().into_os_string();
    part.push(".part");
    let part = Path::new(&part);
    let written = create(part).and_then(|mut file| {
        if let Some(m) = old {
            file.set_permissions(m.permissions())
                .map_err(|e| e.to_string())?;
        }
        write(&mut file)
    });
    match written {
        Ok(done) => std::fs::rename(part, &path).map(|()| done).map_err(|e| {
            format!(
                "the export is complete, in {}: it cannot replace {}: {e}",
                part.display(),
                path.display()
            )
        }),
        Err(e) => {
            let _ = std::fs::remove_file(part);
            Err(e)
        }
    }
}

/// `GET /api/projects/{project}/export`, day by day, into `path`.
pub(crate) fn run(
    c: &Client,
    project: &str,
    from: &str,
    to: &str,
    path: &Path,
) -> Result<bool, String> {
    let days = days(from, to)?;
    let (rows, truncated) = replace(path, |file| {
        let (mut rows, mut truncated) = (0usize, Vec::new());
        for day in days {
            let (n, cut) = one_day(c, project, &day, file)?;
            rows += n;
            if cut {
                truncated.push(day);
            }
        }
        Ok((rows, truncated))
    })?;
    out(&json!({ "rows": rows, "file": path.display().to_string(), "days_truncated": truncated }));
    Ok(true)
}

/// Write one day's events to `to`: how many, and whether the server left
/// some out.
fn one_day(
    c: &Client,
    project: &str,
    day: &str,
    to: &mut impl Write,
) -> Result<(usize, bool), String> {
    let project = query_value(project);
    let url = format!(
        "{}{}",
        c.server,
        format_args!("/api/projects/{project}/export?date={day}")
    );
    let resp = c
        .agent
        .get(&url)
        .header("authorization", &format!("Bearer {}", c.token))
        .header("x-openlens-client", &c.client_header())
        .config()
        .timeout_global(Some(TIMEOUT))
        .build()
        .call()
        .map_err(|e| format!("cannot reach {url}: {e}"))?;
    let status = resp.status().as_u16();
    let cut = resp
        .headers()
        .get("x-openlens-truncated")
        .is_some_and(|v| v.as_bytes() == b"true");
    let body = resp.into_body().into_with_config().limit(MAX_DAY).reader();
    if status != 200 {
        let mut text = String::new();
        body.take(MAX_ERROR)
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        let v = serde_json::from_str(&text).unwrap_or(Value::String(text));
        return Err(format!("export of {day} failed: {}", api_error(status, &v)));
    }
    let mut body = BufReader::new(body);
    let (mut rows, mut line) = (0, Vec::new());
    loop {
        line.clear();
        let n = body
            .read_until(b'\n', &mut line)
            .map_err(|e| format!("export of {day} stopped: {e}"))?;
        if n == 0 {
            return Ok((rows, cut));
        }
        if line.last() != Some(&b'\n') {
            line.push(b'\n');
        }
        if line.len() > 1 {
            if !line.starts_with(b"{") {
                return Err(format!(
                    "export of {day} failed: the answer is not JSON lines: is there a login page \
                     or a proxy in front of the server?"
                ));
            }
            rows += 1;
            to.write_all(&line).map_err(|e| e.to_string())?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that answers one request with `body`.
    fn once(status: &str, head: &str, body: Vec<u8>) -> Client {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}", l.local_addr().unwrap());
        let head = format!(
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n{head}\r\n",
            body.len()
        );
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut request = BufReader::new(s.try_clone().unwrap()).lines();
            while request.next().is_some_and(|l| !l.unwrap().is_empty()) {}
            s.write_all(head.as_bytes()).unwrap();
            s.write_all(&body).unwrap();
        });
        Client::new(Some(server), Some("t".into())).unwrap()
    }

    #[test]
    fn a_day_larger_than_an_api_answer_is_written_whole() {
        let line = format!("{{\"event\":\"{}\"}}\n", "e".repeat(1_000));
        let body = line.repeat(20_000);
        assert!(body.len() > 16 << 20, "more than `Client::call` reads");
        let c = once(
            "200 OK",
            "x-openlens-truncated: true\r\n",
            body.clone().into(),
        );
        let mut got = Vec::new();
        assert_eq!(
            one_day(&c, "p", "2026-12-01", &mut got).unwrap(),
            (20_000, true)
        );
        assert!(got == body.as_bytes());
    }

    #[test]
    fn a_range_of_days_is_checked() {
        assert_eq!(days("2026-12-01", "2026-12-01").unwrap(), ["2026-12-01"]);
        assert_eq!(
            days("2028-02-28", "2028-03-01").unwrap(),
            ["2028-02-28", "2028-02-29", "2028-03-01"]
        );
        assert_eq!(days("2026-01-01", "2027-01-01").unwrap().len(), 366);
        for (from, to, why) in [
            ("2026-12-10", "2026-12-01", "is after"),
            ("2026-12-01", "2026-12-32", "2026-12-32 is not a day"),
            ("2026-02-01", "2026-02-30", "2026-02-30 is not a day"),
            ("yesterday", "2026-12-01", "yesterday is not a day"),
            ("2026-01-01", "2027-01-02", "at most 366 days"),
        ] {
            let e = days(from, to).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
    }

    /// An export that fails, here with an expired token, leaves the one
    /// before as it was.
    #[test]
    fn a_failed_export_keeps_the_file_that_was_there() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("events.jsonl");
        std::fs::write(&file, "old").unwrap();
        let day = "2026-12-01";
        let c = once("401 Unauthorized", "", br#"{"error":"token"}"#.to_vec());
        assert!(run(&c, "p", day, day, &file).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old");
        let c = once("200 OK", "", b"<html>\nSign in\n</html>\n".to_vec());
        let e = run(&c, "p", day, day, &file).unwrap_err();
        assert!(e.contains("login page"), "{e}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old");

        let c = once("200 OK", "", b"{\"event\":\"a\"}\n".to_vec());
        assert!(run(&c, "p", day, day, &file).unwrap());
        let new = std::fs::read_to_string(&file).unwrap();
        assert_eq!(new, "{\"event\":\"a\"}\n");
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "nothing is left next to it"
        );
    }

    /// The rows are about people: a file that only its owner may read stays
    /// so.
    #[cfg(unix)]
    #[test]
    fn an_export_keeps_who_may_read_its_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("events.jsonl");
        std::fs::write(&file, "old").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        replace(&file, |f| f.write_all(b"new").map_err(|e| e.to_string())).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_refused_day_says_why() {
        let c = once(
            "400 Bad Request",
            "",
            br#"{"error":"no such day"}"#.to_vec(),
        );
        let e = one_day(&c, "p", "2026-12-01", &mut Vec::new()).unwrap_err();
        assert!(e.contains("2026-12-01") && e.contains("no such day"), "{e}");
    }
}
