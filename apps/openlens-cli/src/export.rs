//! `openlens-cli export`: the raw events of a range of days in one JSONL
//! file, a day at a time. A day is written as it arrives: it can be far
//! larger than what [`Client::call`] reads, and take the server longer.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::time::Duration;

use openlens_agentkit::query_value;
use serde_json::{Value, json};

use crate::{Client, api_error, days_between, out};

/// The largest day read, in bytes: the server stops at 500,000 events.
const MAX_DAY: u64 = 64 << 30;
/// The longest a day may take: the server reads for 2 minutes at most,
/// the rest is the transfer.
const TIMEOUT: Duration = Duration::from_secs(1_800);
/// The longest refusal read, in bytes.
const MAX_ERROR: u64 = 1 << 20;

fn parse(d: &str) -> Result<(i32, u32, u32), String> {
    let p: Vec<u32> = d.split('-').filter_map(|x| x.parse().ok()).collect();
    match p.as_slice() {
        [y, m, dd] if (1..=12).contains(m) && (1..=31).contains(dd) => Ok((*y as i32, *m, *dd)),
        _ => Err(format!("{d} is not YYYY-MM-DD")),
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
    let days = days_between(parse(from)?, parse(to)?)?;
    let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let (mut rows, mut truncated) = (0usize, Vec::new());
    for day in days {
        let (n, cut) = one_day(c, project, &day, &mut file)?;
        rows += n;
        if cut {
            truncated.push(day);
        }
    }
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
