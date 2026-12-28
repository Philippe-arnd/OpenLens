//! Every argument a tool reads is in its input schema (#1188): an agent
//! only knows the ones listed. Each tool is called with and without words
//! it does not declare; a request that changes with one reads it. The
//! words are the string literals of this crate, where the name of every
//! argument read is written, so a new one is covered by itself.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use openlens_mcp::Tools;
use serde_json::{Map, Value, json};

use crate::{Api, Body, OpenLensTools, Profile};

/// Tools that send their arguments on as they are: the server's input
/// says what is read there.
const FORWARDS: &[&str] = &[
    "record_feedback",
    "record_release",
    "record_ticket",
    "set_goal",
];

/// Records each request: method, path and body.
#[derive(Default)]
struct Requests(Mutex<Vec<String>>);

impl Api for Requests {
    fn call(&self, method: &str, path: &str, body: Option<Body>) -> Result<(u16, Value), String> {
        let body = match body {
            Some(Body::Json(v)) => v.to_string(),
            Some(Body::Text(t) | Body::Raw(t)) => t,
            None => String::new(),
        };
        self.0
            .lock()
            .unwrap()
            .push(format!("{method} {path} {body}"));
        Ok((200, json!({})))
    }
}

type Args = Map<String, Value>;

/// The requests `tool` makes with `args`, and its error if it has one.
fn requests(
    tools: &OpenLensTools<Requests>,
    tool: &str,
    args: &Args,
) -> (Vec<String>, Option<String>) {
    tools.client.0.lock().unwrap().clear();
    let error = tools.call(tool, &Value::Object(args.clone())).err();
    let made = std::mem::take(&mut *tools.client.0.lock().unwrap());
    (made, error)
}

/// The words between two quotes in this crate's source.
fn words() -> BTreeSet<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = BTreeSet::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let source = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        out.extend(
            source
                .split('"')
                .filter(|w| {
                    !w.is_empty()
                        && w.bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                })
                .map(str::to_owned),
        );
    }
    out
}

/// A value `schema` accepts.
fn sample(schema: &Value) -> Value {
    if let Some(first) = schema["enum"].get(0) {
        return first.clone();
    }
    let kind = schema["type"]
        .as_str()
        .or_else(|| schema["type"][0].as_str())
        .unwrap_or("string");
    let least = || schema.get("minimum").cloned().unwrap_or_else(|| json!(1));
    match kind {
        "integer" | "number" => least(),
        "boolean" => json!(true),
        "array" => json!([sample(&schema["items"])]),
        "object" => Value::Object(required(schema)),
        _ => json!("a"),
    }
}

/// The required properties of the object `schema`, each with a sample.
fn required(schema: &Value) -> Args {
    schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|k| (k.to_owned(), sample(&schema["properties"][k])))
        .collect()
}

/// Arguments that take the tool through its branches: the required ones,
/// all of them, and each one alone with each of its values on both.
fn variants(schema: &Value) -> Vec<Args> {
    let props = schema["properties"].as_object().unwrap();
    let least = required(schema);
    let all: Args = props.iter().map(|(k, s)| (k.clone(), sample(s))).collect();
    let mut out = vec![least.clone(), all.clone()];
    for (k, s) in props {
        let values = s["enum"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| vec![sample(s)]);
        for v in values {
            for base in [&least, &all] {
                let mut args = base.clone();
                args.insert(k.clone(), v.clone());
                out.push(args);
            }
        }
    }
    out
}

/// The words of `unlisted` that change what `tool` asks the server when
/// one is added to `args` as `value`. One refused by its name is not read
/// in silence.
fn read(
    tools: &OpenLensTools<Requests>,
    tool: &str,
    args: &Args,
    unlisted: &[&String],
    value: &Value,
) -> Vec<String> {
    let (before, _) = requests(tools, tool, args);
    let with = |words: &[&String]| {
        let mut args = args.clone();
        args.extend(words.iter().map(|w| ((*w).clone(), value.clone())));
        requests(tools, tool, &args)
    };
    if with(unlisted).0 == before {
        return Vec::new();
    }
    unlisted
        .iter()
        .filter(|w| {
            let (after, error) = with(&[**w]);
            after != before && !error.is_some_and(|e| e.contains(w.as_str()))
        })
        .map(|w| (*w).clone())
        .collect()
}

#[test]
fn every_argument_a_tool_reads_is_in_its_schema() {
    let dir = tempfile::tempdir().unwrap();
    let tools =
        OpenLensTools::new(Requests::default(), dir.path(), dir.path(), Profile::All).unwrap();
    let words = words();
    assert!(words.contains("env") && words.contains("idle_days"));
    let kinds = [
        json!("a"),
        json!(1),
        json!(true),
        json!(["a"]),
        json!({ "a": "a" }),
    ];
    let mut undeclared: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut silent = Vec::new();
    for t in tools.list() {
        if FORWARDS.contains(&t.name) {
            continue;
        }
        let props = t.input_schema["properties"].as_object().unwrap();
        let unlisted: Vec<&String> = words.iter().filter(|w| !props.contains_key(*w)).collect();
        let mut asked = false;
        for (i, args) in variants(&t.input_schema).iter().enumerate() {
            asked |= !requests(&tools, t.name, args).0.is_empty();
            // Every kind of value on the first two, a text on the others.
            let tried = if i < 2 { &kinds[..] } else { &kinds[..1] };
            for value in tried {
                let found = read(&tools, t.name, args, &unlisted, value);
                if !found.is_empty() {
                    undeclared.entry(t.name).or_default().extend(found);
                }
            }
        }
        if !asked {
            silent.push(t.name);
        }
    }
    assert!(
        undeclared.is_empty(),
        "read but not in the input schema, so no agent knows them: {undeclared:?}"
    );
    // It asks the server nothing: any other tool here is not checked.
    assert_eq!(silent, ["lint_feature_map"], "give them usable samples");
}
