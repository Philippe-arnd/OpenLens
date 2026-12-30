//! Import any per-event export (#233): CSV or JSON lines with their own
//! column names, mapped onto OpenLens events. `--map` names the columns
//! that hold the event, the user, the time and the page; every other
//! column becomes a property. Imported events carry `$backfill: true`.

use serde_json::{Map, Value, json};

/// Which source column feeds each OpenLens field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    pub event: String,
    pub distinct_id: String,
    pub timestamp: String,
    pub url: Option<String>,
    pub referrer: Option<String>,
    pub session_id: Option<String>,
}

impl Default for Mapping {
    fn default() -> Self {
        Self {
            event: "event".into(),
            distinct_id: "distinct_id".into(),
            timestamp: "timestamp".into(),
            url: None,
            referrer: None,
            session_id: None,
        }
    }
}

/// Parse `event=name,distinct_id=user,timestamp=time,url=page,...`.
pub fn mapping(spec: &str) -> Result<Mapping, String> {
    let mut m = Mapping::default();
    for pair in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (k, v) = pair
            .split_once('=')
            .ok_or_else(|| format!("`{pair}`: use field=column"))?;
        let v = v.trim().to_owned();
        match k.trim() {
            "event" => m.event = v,
            "distinct_id" | "user" => m.distinct_id = v,
            "timestamp" | "time" => m.timestamp = v,
            "url" => m.url = Some(v),
            "referrer" => m.referrer = Some(v),
            "session_id" | "session" => m.session_id = Some(v),
            other => {
                return Err(format!(
                    "`{other}`: map event, distinct_id, timestamp, url, referrer or session_id"
                ));
            }
        }
    }
    Ok(m)
}

/// Split CSV text into records (RFC 4180: quotes, doubled quotes,
/// newlines inside quotes).
///
/// # Errors
/// A quote that does not end where its cell ends: all the rows from it to
/// the next quote, or to the end of the file, would be read as one cell.
pub fn csv(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    // The row and the column of the last quote opened.
    let mut opened = (0, 0);
    let stray = |(row, column): (usize, usize)| {
        format!(
            "row {row}, column {column}: its quote is not closed at the end of the cell \
             (inside quotes, a quote is written twice). Nothing was imported"
        )
    };
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            ('"', true) => {
                if !matches!(chars.peek(), None | Some(',' | '\r' | '\n' | ' ')) {
                    return Err(stray(opened));
                }
                quoted = false;
            }
            ('"', false) if cell.is_empty() => {
                quoted = true;
                opened = (rows.len() + 1, row.len() + 1);
            }
            (',', false) => row.push(std::mem::take(&mut cell)),
            ('\r', false) => {}
            ('\n', false) => {
                row.push(std::mem::take(&mut cell));
                if !(row.len() == 1 && row[0].is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            (c, _) => cell.push(c),
        }
    }
    if quoted {
        return Err(stray(opened));
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

/// A time as RFC 3339, and whether it says its offset: without one it is
/// read as UTC. RFC 3339 stays as it is written, as the text of a chunk
/// says that it was already imported. `None` when it cannot be read.
fn time(raw: &str) -> Option<(String, bool)> {
    use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
    let raw = raw.trim();
    // Unix seconds or milliseconds are accepted too.
    if let Ok(n) = raw.parse::<i64>() {
        let secs = if n > 100_000_000_000 { n / 1000 } else { n };
        return DateTime::from_timestamp(secs, 0).map(|d| (d.to_rfc3339(), true));
    }
    if DateTime::parse_from_rfc3339(raw).is_ok() {
        return Some((raw.to_owned(), true));
    }
    let (local, utc) = match raw.strip_suffix("UTC") {
        Some(t) => (t.trim_end(), true),
        None => (raw, false),
    };
    for form in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(t) = NaiveDateTime::parse_from_str(local, form) {
            return Some((t.and_utc().to_rfc3339(), utc));
        }
        // `+01`, `+0100` and `+01:00`.
        if let Ok(t) = DateTime::parse_from_str(raw, &format!("{form}%#z")) {
            return Some((t.with_timezone(&Utc).to_rfc3339(), true));
        }
    }
    let day = NaiveDate::parse_from_str(local, "%Y-%m-%d").ok()?;
    Some((day.and_hms_opt(0, 0, 0)?.and_utc().to_rfc3339(), utc))
}

/// Turn one source record into an OpenLens import line, and say whether its
/// time has an offset.
fn event(m: &Mapping, rec: &Map<String, Value>) -> Result<(String, bool), String> {
    let s = |k: &str| match rec.get(k) {
        Some(Value::String(v)) => Some(v.clone()),
        Some(Value::Null) | None => None,
        Some(v) => Some(v.to_string()),
    };
    let ev = s(&m.event)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("no `{}`", m.event))?;
    let id = s(&m.distinct_id)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("no `{}`", m.distinct_id))?;
    let ts = s(&m.timestamp)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("no `{}`", m.timestamp))?;
    // A time that cannot be read goes as it is written, and the server
    // refuses the line, as it does without `--format`. Left out here, the row
    // would move every line after it: a file that 0.19.0 imported, which sent
    // it, would come in other chunks, and its events be counted twice.
    let (ts, offset) = time(&ts).unwrap_or((ts, true));
    let mut props = Map::new();
    let used: Vec<&str> = [
        Some(m.event.as_str()),
        Some(m.distinct_id.as_str()),
        Some(m.timestamp.as_str()),
        m.url.as_deref(),
        m.referrer.as_deref(),
        m.session_id.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect();
    for (k, v) in rec {
        if !used.contains(&k.as_str()) && !v.is_null() && v != "" {
            props.insert(k.clone(), v.clone());
        }
    }
    if let Some(u) = m.url.as_ref().and_then(|k| s(k)) {
        let path = u
            .split("://")
            .nth(1)
            .and_then(|r| r.find('/').map(|i| r[i..].to_owned()))
            .unwrap_or_else(|| {
                if u.starts_with('/') {
                    u.clone()
                } else {
                    "/".into()
                }
            });
        // An empty address stays, with `/`: the server knows that it is no
        // page. Without them, a file imported by 0.19.0 would be sent as
        // another text, and its events counted twice.
        props.insert("$current_url".into(), Value::String(u));
        props.insert(
            "$pathname".into(),
            Value::String(path.split(['?', '#']).next().unwrap_or("/").to_owned()),
        );
    }
    if let Some(r) = m
        .referrer
        .as_ref()
        .and_then(|k| s(k))
        .filter(|r| !r.is_empty())
    {
        props.insert("$referrer".into(), Value::String(r));
    }
    let mut line = json!({ "event": ev, "distinct_id": id, "timestamp": ts, "properties": props });
    if let Some(sid) = m.session_id.as_ref().and_then(|k| s(k)) {
        line["session_id"] = Value::String(sid);
    }
    Ok((line.to_string(), offset))
}

/// What an export gives.
#[derive(Default)]
pub struct Converted {
    /// OpenLens import lines.
    pub lines: Vec<String>,
    /// Why the other rows gave none.
    pub errors: Vec<String>,
    /// Lines whose time says no offset: it was read as UTC.
    pub no_offset: usize,
}

impl Converted {
    /// Keep what the row `place` gave.
    fn add(&mut self, place: &str, event: Result<(String, bool), String>) {
        match event {
            Ok((line, offset)) => {
                self.lines.push(line);
                self.no_offset += usize::from(!offset);
            }
            Err(e) => self.errors.push(format!("{place}: {e}")),
        }
    }
}

/// Convert an export to OpenLens import lines.
pub fn convert(text: &str, format: &str, m: &Mapping) -> Result<Converted, String> {
    let mut out = Converted::default();
    match format {
        "csv" => {
            // Before the first cell is read: a quote after the mark would not
            // open it.
            let rows = csv(text.trim_start_matches('\u{feff}'))?;
            let Some((head, body)) = rows.split_first() else {
                return Ok(out);
            };
            let head: Vec<String> = head.iter().map(|h| h.trim().to_owned()).collect();
            for (i, r) in body.iter().enumerate() {
                let rec: Map<String, Value> = head
                    .iter()
                    .zip(r.iter())
                    .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                    .collect();
                out.add(&format!("row {}", i + 2), event(m, &rec));
            }
        }
        "jsonl" => {
            for (i, l) in text
                .lines()
                .enumerate()
                .filter(|(_, l)| !l.trim().is_empty())
            {
                let given = match serde_json::from_str::<Value>(l) {
                    Ok(Value::Object(rec)) => event(m, &rec),
                    _ => Err("not a JSON object".to_owned()),
                };
                out.add(&format!("line {}", i + 1), given);
            }
        }
        other => return Err(format!("`{other}`: the format is csv or jsonl")),
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn maps_a_csv_export_onto_events() {
        let text = "\u{feff}event_name,user_id,time,page_url,ref,plan,note\r\n\
                    page_view,u1,1732350000,https://app.example.com/pricing?x=1,https://news.example.org/,pro,\"a, \"\"quoted\"\" note\"\n\
                    signup,u2,2026-11-20T10:00:00Z,/start,,free,\"two\nlines\"\n\
                    ,u3,2026-11-20T10:00:00Z,,,,\n";
        let m = mapping(
            "event=event_name,distinct_id=user_id,timestamp=time,url=page_url,referrer=ref",
        )
        .unwrap();
        let Converted {
            lines,
            errors,
            no_offset,
        } = convert(text, "csv", &m).unwrap();
        assert_eq!((lines.len(), no_offset), (2, 0));
        assert_eq!(errors, vec!["row 4: no `event_name`".to_owned()]);
        let a: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(a["event"], "page_view");
        assert_eq!(a["timestamp"], "2024-11-23T08:20:00+00:00");
        assert_eq!(a["properties"]["$pathname"], "/pricing");
        assert_eq!(a["properties"]["$referrer"], "https://news.example.org/");
        assert_eq!(a["properties"]["note"], "a, \"quoted\" note");
        assert_eq!(a["properties"]["plan"], "pro");
        assert!(a["properties"].get("user_id").is_none());
        let b: Value = serde_json::from_str(&lines[1]).unwrap();
        assert_eq!(b["properties"]["note"], "two\nlines");
        assert_eq!(b["properties"]["$pathname"], "/start");
    }

    /// Excel and others start a file with a byte order mark, and quote every
    /// header.
    #[test]
    fn a_byte_order_mark_does_not_hide_a_quoted_header() {
        let rows = "\"event\",\"distinct_id\",\"timestamp\",\"plan, now\"\n\
                    \"saved\",\"u1\",\"1732350000\",\"pro\"\n";
        let plain = convert(rows, "csv", &Mapping::default()).unwrap();
        let marked = format!("\u{feff}{rows}");
        let marked = convert(&marked, "csv", &Mapping::default()).unwrap();
        assert!(marked.errors.is_empty(), "{:?}", marked.errors);
        assert_eq!(marked.lines.len(), 1);
        assert_eq!(marked.lines, plain.lines);
        assert!(marked.lines[0].contains("\"plan, now\":\"pro\""));
    }

    #[test]
    fn maps_json_lines_with_their_own_names() {
        let text = "{\"name\":\"click\",\"uid\":\"u1\",\"ts\":1732350000123,\"button\":\"buy\"}\nnot json\n";
        let m = mapping("event=name,user=uid,time=ts").unwrap();
        let Converted { lines, errors, .. } = convert(text, "jsonl", &m).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(errors.len(), 1);
        let a: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(a["properties"]["button"], "buy");
        assert_eq!(a["timestamp"], "2024-11-23T08:20:00+00:00");
        assert!(mapping("colour=x").is_err());
        assert!(convert("", "xml", &m).is_err());
    }

    /// A time is read here, or its row goes as 0.19.0 sent it: the server
    /// refuses it, and the other rows keep their place in the file.
    #[test]
    fn times_are_read_or_left_to_the_server() {
        let utc = "2024-11-23T08:20:00+00:00";
        for (raw, read, offset) in [
            // As it was written, whatever the form of RFC 3339.
            ("2024-11-23T08:20:00Z", "2024-11-23T08:20:00Z", true),
            (
                "2024-11-23T09:20:00.5+01:00",
                "2024-11-23T09:20:00.5+01:00",
                true,
            ),
            ("1732350000", utc, true),
            ("1732350000123", utc, true),
            ("2024-11-23T08:20:00", utc, false),
            ("2024-11-23 08:20:00", utc, false),
            ("2024-11-23 08:20", utc, false),
            ("2024-11-23 08:20:00.000", utc, false),
            ("2024-11-23 08:20:00 UTC", utc, true),
            ("2024-11-23 09:20:00+01", utc, true),
            ("2024-11-23T09:20:00+0100", utc, true),
            ("2024-11-23 09:20:00 +0100", utc, true),
            ("2024-11-23", "2024-11-23T00:00:00+00:00", false),
        ] {
            assert_eq!(time(raw), Some((read.to_owned(), offset)), "{raw}");
        }
        for raw in [
            "yesterday",
            "11/23/2024",
            "2024-02-30 10:00:00",
            "2024-11-23 08:20:00 PST",
            "99999999999999999",
        ] {
            assert_eq!(time(raw), None, "{raw}");
        }
        let text = "event,distinct_id,timestamp\n\
                    a,u1,2024-11-23 08:20:00\n\
                    b,u1,23 Nov 2024\n";
        let c = convert(text, "csv", &Mapping::default()).unwrap();
        assert_eq!((c.lines.len(), c.no_offset), (2, 1));
        assert!(c.lines[0].contains(utc), "{}", c.lines[0]);
        let sent: Value = serde_json::from_str(&c.lines[1]).unwrap();
        assert_eq!(sent["timestamp"], "23 Nov 2024");
        assert!(c.errors.is_empty(), "{:?}", c.errors);
    }

    /// The rows after a stray quote do not vanish into one cell.
    #[test]
    fn a_quote_that_is_not_closed_is_an_error() {
        let head = "event,distinct_id,timestamp\na,\"u1\",1732350000\n";
        assert_eq!(csv(head).unwrap().len(), 2);
        for rest in [
            "a,\"u2,1732350000\na,u3,1732350000\n",
            // Closed by the first quote of another cell.
            "a,\"u2,1732350000\na,\"u3\",1732350000\n",
        ] {
            let e = convert(&format!("{head}{rest}"), "csv", &Mapping::default())
                .err()
                .unwrap();
            assert!(e.starts_with("row 3, column 2: "), "{e}");
        }
        let fine = csv("\"a\",\"b \"\"c\"\"\" ,\"\"\r\n\"d\"").unwrap();
        assert_eq!(fine, [vec!["a", "b \"c\" ", ""], vec!["d"]]);
    }
}
