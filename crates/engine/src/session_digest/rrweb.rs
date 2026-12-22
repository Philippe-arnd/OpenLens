//! What the session digest reads of a recording (#961): the rrweb events
//! (an open format, see `docs/clean-room.md`) reduced to times, clicks,
//! the fields typed in and the page's own changes.
//!
//! Nothing a person wrote or read is kept. The recorder masks all text
//! and every input (`sdk/js/src/replay.ts`), and this reader does not
//! keep even the masked forms: text nodes, mutation texts and attribute
//! values other than an element's tag, `name`, `id`, `type`, `role`,
//! `data-feature`, `contenteditable` and `for` are skipped while parsing, and of
//! an input's value only its length is read, to tell a correction (it got
//! shorter) from typing.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer};
use serde_json::Value;
use serde_json::value::RawValue;

/// Elements remembered at once: a page this large is cut, its later
/// elements unnamed (their clicks still count, without a selector).
const MAX_NODES: usize = 100_000;
/// Ancestors walked up from a clicked element (a click on the text inside
/// a button lands on the text's element).
const MAX_DEPTH: usize = 8;
/// The longest field name or selector kept, in characters.
pub(crate) const MAX_NAME: usize = 60;
/// A 2nd click this many ms or less after the one before, on the same
/// spot, is a double-click: one gesture with it (#998).
pub(crate) const DOUBLE_MS: i64 = 500;
/// Clicks this many pixels apart or less are on the same spot.
const SPOT_PX: f64 = 16.0;

/// One click in the recording.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Click {
    /// When (ms since the epoch, the browser's clock).
    pub t: i64,
    /// The element clicked and its ancestors (closest first), as rrweb
    /// ids: a focus on one of them is the click's own, not a response.
    pub chain: Vec<i64>,
    /// The element or an ancestor is something people click on purpose
    /// (a link, a button, a submit input, `role=button`, `data-feature`).
    pub clickable: bool,
    /// The element clicked is a field the click puts the focus in (#1045):
    /// a typed field, a `<select>`, editable content, or the `<label>` of
    /// one. The click is its own answer, even with no event after it.
    pub field: bool,
    /// A selector naming it (`button#save`, `[data-feature=notes.save]`),
    /// when the page structure was read.
    pub selector: Option<String>,
    /// Where that element sits (#988): up to two of its ancestors,
    /// outermost first (`dialog > div`), when the page structure was read.
    pub within: Option<String>,
    /// Where it landed in the viewport, in pixels, when recorded.
    pub x: Option<f64>,
    /// See `x`.
    pub y: Option<f64>,
    /// The recording marks it the 2nd click of a double-click.
    pub double: bool,
    /// The 2nd click of a double-click (#998): one gesture with the click
    /// before it, within [`DOUBLE_MS`] and on the same spot (or marked a
    /// double-click by the recording).
    pub follows: bool,
}

/// One change of a form field by the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Input {
    /// When.
    pub t: i64,
    /// The field's rrweb id.
    pub node: i64,
    /// Its name or selector, when the page structure was read.
    pub field: Option<String>,
    /// Characters in the (masked) value: only compared, never shown.
    pub len: usize,
}

/// A recording, reduced.
#[derive(Debug, Clone, Default)]
pub(crate) struct Recording {
    /// The first event's time: the player's position 0.
    pub start: Option<i64>,
    /// The latest event's time.
    pub end: Option<i64>,
    /// Clicks, in time order.
    pub clicks: Vec<Click>,
    /// Fields typed in, in time order.
    pub inputs: Vec<Input>,
    /// Focus moves: (time, element).
    pub focuses: Vec<(i64, i64)>,
    /// Times the page answered: a DOM change, a scroll, a field change, a
    /// new page or a new snapshot. Sorted.
    pub responses: Vec<i64>,
    /// Times of the person's input (pointer, clicks, scroll, typing,
    /// touch). Sorted.
    pub activity: Vec<i64>,
    /// Events that could not be read at all.
    pub unread: usize,
    /// Page structures that could not be read (too deep): clicks and
    /// fields on them carry no name.
    pub unread_pages: usize,
}

/// The length of a string, read without keeping it.
#[derive(Debug, Default)]
struct Len(usize);

impl<'de> Deserialize<'de> for Len {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        Ok(Self(v.as_str().map_or(0, |s| s.chars().count())))
    }
}

/// The attributes read of an element; every other one is skipped.
#[derive(Debug, Default, Deserialize)]
struct Attrs {
    name: Option<Value>,
    id: Option<Value>,
    #[serde(rename = "type")]
    kind: Option<Value>,
    role: Option<Value>,
    #[serde(rename = "data-feature")]
    feature: Option<Value>,
    contenteditable: Option<Value>,
    #[serde(rename = "for")]
    label_for: Option<Value>,
}

/// A serialized DOM node (rrweb's snapshot format): its text is skipped.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    id: Option<i64>,
    tag_name: Option<String>,
    #[serde(default)]
    attributes: Option<Attrs>,
    #[serde(default)]
    child_nodes: Vec<Node>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Add {
    parent_id: Option<i64>,
    node: Node,
}

/// The fields of an event's `data` read here, whatever its type.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    source: Option<i64>,
    #[serde(rename = "type")]
    kind: Option<i64>,
    id: Option<i64>,
    node: Option<Node>,
    #[serde(default)]
    adds: Vec<Add>,
    #[serde(default)]
    removes: Vec<serde::de::IgnoredAny>,
    #[serde(default)]
    texts: Vec<serde::de::IgnoredAny>,
    #[serde(default)]
    attributes: Vec<serde::de::IgnoredAny>,
    text: Option<Len>,
    user_triggered: Option<bool>,
    x: Option<Value>,
    y: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: i64,
    timestamp: Option<f64>,
    #[serde(default)]
    data: Option<Data>,
}

/// Type and time only: an event whose data could not be read (a page
/// nested deeper than the JSON reader goes).
#[derive(Debug, Deserialize)]
struct Head {
    #[serde(rename = "type")]
    kind: i64,
    timestamp: Option<f64>,
}

/// What is kept of an element.
#[derive(Debug, Clone, Default)]
struct Element {
    parent: Option<i64>,
    tag: String,
    name: Option<String>,
    id: Option<String>,
    kind: Option<String>,
    button: bool,
    /// `role=dialog` or `role=alertdialog`.
    dialog: bool,
    feature: Option<String>,
    /// Its own `contenteditable`, when set: `false` only for `"false"`.
    editable: Option<bool>,
    /// A label's `for`: the id of its field.
    label_for: Option<String>,
}

/// An attribute value as short plain text: control characters dropped,
/// at most [`MAX_NAME`] characters.
fn short(v: Option<&Value>) -> Option<String> {
    let s: String = v?
        .as_str()?
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    let s = s.trim().to_owned();
    (!s.is_empty()).then_some(s)
}

/// rrweb's incremental sources.
const MUTATION: i64 = 0;
const MOUSE_MOVE: i64 = 1;
const MOUSE: i64 = 2;
const SCROLL: i64 = 3;
const INPUT: i64 = 5;
const TOUCH_MOVE: i64 = 6;
/// rrweb's mouse interactions.
const CLICK: i64 = 2;
const DBL_CLICK: i64 = 4;
const FOCUS: i64 = 5;
/// rrweb's event types.
const FULL_SNAPSHOT: i64 = 2;
const INCREMENTAL: i64 = 3;
const META: i64 = 4;

#[derive(Default)]
struct Dom {
    nodes: HashMap<i64, Element>,
}

impl Dom {
    /// Remember `root` and its descendants, `parent` being `root`'s.
    fn add(&mut self, root: Node, parent: Option<i64>) {
        let mut stack = vec![(root, parent)];
        while let Some((n, parent)) = stack.pop() {
            let id = n.id;
            // Every node is kept for its parent (a click lands on the text
            // inside a button); only elements have a tag and attributes.
            if let Some(id) = id
                && self.nodes.len() < MAX_NODES
            {
                let a = n.attributes.unwrap_or_default();
                let tag: String = n
                    .tag_name
                    .as_deref()
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .take(20)
                    .collect::<String>()
                    .to_ascii_lowercase();
                self.nodes.insert(
                    id,
                    Element {
                        parent,
                        tag,
                        name: short(a.name.as_ref()),
                        id: short(a.id.as_ref()),
                        kind: short(a.kind.as_ref()).map(|k| k.to_ascii_lowercase()),
                        button: a.role.as_ref().and_then(Value::as_str) == Some("button"),
                        dialog: matches!(
                            a.role.as_ref().and_then(Value::as_str),
                            Some("dialog" | "alertdialog")
                        ),
                        feature: short(a.feature.as_ref()),
                        editable: a.contenteditable.as_ref().map(|v| {
                            v.as_str()
                                .is_none_or(|s| !s.trim().eq_ignore_ascii_case("false"))
                        }),
                        label_for: short(a.label_for.as_ref()),
                    },
                );
            }
            for c in n.child_nodes {
                stack.push((c, id));
            }
        }
    }

    /// `id` and its ancestors, closest first.
    fn chain(&self, id: i64) -> Vec<i64> {
        let mut out = vec![id];
        let mut at = self.nodes.get(&id).and_then(|e| e.parent);
        while let Some(p) = at {
            if out.len() > MAX_DEPTH || out.contains(&p) {
                break;
            }
            out.push(p);
            at = self.nodes.get(&p).and_then(|e| e.parent);
        }
        out
    }

    fn clickable(e: &Element) -> bool {
        matches!(e.tag.as_str(), "a" | "button" | "summary")
            || e.button
            || e.feature.is_some()
            || (e.tag == "input"
                && matches!(
                    e.kind.as_deref(),
                    Some("submit" | "button" | "reset" | "image")
                ))
    }

    /// A field people type in or pick from (#1045): a `<textarea>`, a
    /// `<select>`, or an `<input>` with no type or a text or date/time
    /// type. A checkbox, radio, range, file, color or hidden input is not
    /// one: a click on it is answered by its own change, if any.
    fn typed(e: &Element) -> bool {
        match e.tag.as_str() {
            "textarea" | "select" => true,
            "input" => matches!(
                e.kind.as_deref(),
                None | Some(
                    "text"
                        | "search"
                        | "email"
                        | "url"
                        | "tel"
                        | "password"
                        | "number"
                        | "date"
                        | "time"
                        | "datetime-local"
                        | "month"
                        | "week"
                )
            ),
            _ => false,
        }
    }

    /// A field a click puts the focus in (#1045): a [`Self::typed`] field,
    /// or the `<label>` of one. A click on a label moves the focus to its
    /// field, and gives no event when the field already had it, so it
    /// counts as a click in the field. Only a label known to have a field
    /// counts: its `for` names an element on the page, or it wraps a typed
    /// field. A label people click as a control (`data-feature`,
    /// `role=button`) never counts, nor does a label with no field: a click
    /// on them nothing answers is dead.
    fn is_field(&self, id: i64, e: &Element) -> bool {
        if e.tag != "label" {
            return Self::typed(e);
        }
        if e.feature.is_some() || e.button {
            return false;
        }
        let names_one = e
            .label_for
            .as_deref()
            .is_some_and(|f| self.nodes.values().any(|n| n.id.as_deref() == Some(f)));
        names_one
            || self
                .nodes
                .iter()
                .any(|(n, el)| Self::typed(el) && self.chain(*n).contains(&id))
    }

    /// Is a click on `chain` (closest first) a click in a field? Its
    /// closest element is a field, or sits in one (the text inside a
    /// label), or in editable content, below the closest clickable
    /// element: a click on a `data-feature` form around an input is in
    /// the input, a click on a button in a label is on the button.
    fn in_field(&self, chain: &[i64]) -> bool {
        for (id, e) in chain
            .iter()
            .filter_map(|i| self.nodes.get(i).map(|e| (*i, e)))
        {
            if e.tag.is_empty() {
                continue;
            }
            if let Some(editable) = e.editable {
                return editable;
            }
            if self.is_field(id, e) {
                return true;
            }
            if Self::clickable(e) {
                return false;
            }
        }
        false
    }

    /// The selector of an element: `[data-feature=…]`, else `tag#id` or
    /// `tag[name=…]`, else its tag.
    fn selector(e: &Element) -> String {
        if let Some(f) = &e.feature {
            return format!("[data-feature={f}]");
        }
        match (&e.id, &e.name) {
            (Some(id), _) => format!("{}#{id}", e.tag),
            (None, Some(n)) => format!("{}[name={n}]", e.tag),
            _ => e.tag.clone(),
        }
    }

    /// One step of where an element sits: `dialog` for a dialog, else
    /// its selector.
    fn step(e: &Element) -> String {
        if e.dialog || e.tag == "dialog" {
            "dialog".to_owned()
        } else {
            Self::selector(e)
        }
    }

    /// A clicked element: is it (or an ancestor) clickable, how to name
    /// the closest one that is, and where that one sits: up to two of its
    /// ancestors below `body`, outermost first, stopping at one with an
    /// id or at a dialog, at most [`MAX_NAME`] characters (#988).
    fn click(&self, chain: &[i64]) -> (bool, Option<String>, Option<String>) {
        let named: Vec<&Element> = chain
            .iter()
            .filter_map(|i| self.nodes.get(i))
            .filter(|e| !e.tag.is_empty())
            .collect();
        let hit = named.iter().position(|e| Self::clickable(e));
        let at = hit.unwrap_or(0);
        let Some(e) = named.get(at) else {
            return (false, None, None);
        };
        let mut steps: Vec<String> = Vec::new();
        for a in named.iter().skip(at + 1) {
            if steps.len() >= 2 || matches!(a.tag.as_str(), "body" | "html") {
                break;
            }
            let s = Self::step(a);
            let last = a.id.is_some() || s == "dialog";
            steps.push(s);
            if last {
                break;
            }
        }
        steps.reverse();
        let within = steps.join(" > ");
        let n = within.chars().count();
        let within: String = within.chars().skip(n.saturating_sub(MAX_NAME)).collect();
        (
            hit.is_some(),
            Some(Self::selector(e)),
            (!within.is_empty()).then_some(within),
        )
    }

    /// A field's name: its `name`, else its selector.
    fn field(&self, id: i64) -> Option<String> {
        let e = self.nodes.get(&id).filter(|e| !e.tag.is_empty())?;
        Some(e.name.clone().unwrap_or_else(|| Self::selector(e)))
    }
}

/// Reduce a recording, as [`openlens_replay::load`] returns it (one JSON
/// array of rrweb events). An event that cannot be read is counted and
/// skipped; a recording that is not an array reads as empty.
pub(crate) fn parse(json: &str) -> Recording {
    let mut rec = Recording::default();
    let Ok(events) = serde_json::from_str::<Vec<&RawValue>>(json) else {
        rec.unread = 1;
        return rec;
    };
    let mut dom = Dom::default();
    for raw in events {
        let ev = match serde_json::from_str::<Event>(raw.get()) {
            Ok(e) => e,
            Err(_) => match serde_json::from_str::<Head>(raw.get()) {
                Ok(h) => {
                    if h.kind == FULL_SNAPSHOT {
                        rec.unread_pages += 1;
                    }
                    Event {
                        kind: h.kind,
                        timestamp: h.timestamp,
                        data: None,
                    }
                }
                Err(_) => {
                    rec.unread += 1;
                    continue;
                }
            },
        };
        let Some(t) = ev.timestamp.filter(|t| t.is_finite()).map(|t| t as i64) else {
            rec.unread += 1;
            continue;
        };
        rec.start.get_or_insert(t);
        rec.end = Some(rec.end.map_or(t, |e| e.max(t)));
        read(&mut rec, &mut dom, ev, t);
    }
    rec.responses.sort_unstable();
    rec.activity.sort_unstable();
    rec.clicks.sort_by_key(|c| c.t);
    let follows: Vec<bool> = std::iter::once(false)
        .chain(rec.clicks.windows(2).map(|w| match w {
            [a, b] => double(a, b),
            _ => false,
        }))
        .collect();
    for (c, f) in rec.clicks.iter_mut().zip(follows) {
        c.follows = f;
    }
    rec.inputs.sort_by_key(|i| i.t);
    rec
}

/// Is `b` the 2nd click of a double-click whose 1st is `a`?
fn double(a: &Click, b: &Click) -> bool {
    let near = match (a.x, a.y, b.x, b.y) {
        (Some(ax), Some(ay), Some(bx), Some(by)) => (bx - ax).hypot(by - ay) <= SPOT_PX,
        _ => false,
    };
    b.t.saturating_sub(a.t) <= DOUBLE_MS && (b.double || near)
}

/// Read one event at `t`.
fn read(rec: &mut Recording, dom: &mut Dom, ev: Event, t: i64) {
    match ev.kind {
        FULL_SNAPSHOT => {
            // A new page (or a fresh snapshot of it): ids start over.
            dom.nodes.clear();
            rec.responses.push(t);
            if let Some(node) = ev.data.and_then(|d| d.node) {
                dom.add(node, None);
            }
        }
        META => rec.responses.push(t),
        INCREMENTAL => {
            let Some(d) = ev.data else { return };
            match d.source {
                Some(MUTATION) => {
                    let changed = !d.adds.is_empty()
                        || !d.removes.is_empty()
                        || !d.texts.is_empty()
                        || !d.attributes.is_empty();
                    if changed {
                        rec.responses.push(t);
                    }
                    for a in d.adds {
                        dom.add(a.node, a.parent_id);
                    }
                }
                Some(MOUSE) => {
                    rec.activity.push(t);
                    match (d.kind, d.id) {
                        (Some(CLICK), Some(id)) => {
                            let chain = dom.chain(id);
                            let (clickable, selector, within) = dom.click(&chain);
                            let field = dom.in_field(&chain);
                            rec.clicks.push(Click {
                                t,
                                chain,
                                clickable,
                                field,
                                selector,
                                within,
                                x: d.x
                                    .as_ref()
                                    .and_then(Value::as_f64)
                                    .filter(|v| v.is_finite()),
                                y: d.y
                                    .as_ref()
                                    .and_then(Value::as_f64)
                                    .filter(|v| v.is_finite()),
                                double: false,
                                follows: false,
                            });
                        }
                        // Fired after the 2nd click of a double-click.
                        (Some(DBL_CLICK), _) => {
                            if let Some(c) = rec.clicks.last_mut()
                                && (0..=DOUBLE_MS).contains(&t.saturating_sub(c.t))
                            {
                                c.double = true;
                            }
                        }
                        (Some(FOCUS), Some(id)) => rec.focuses.push((t, id)),
                        _ => {}
                    }
                }
                Some(SCROLL) => {
                    rec.activity.push(t);
                    rec.responses.push(t);
                }
                Some(INPUT) => {
                    // A change the page made itself is not the person's.
                    if d.user_triggered == Some(false) {
                        rec.responses.push(t);
                        return;
                    }
                    rec.activity.push(t);
                    rec.responses.push(t);
                    if let Some(id) = d.id {
                        rec.inputs.push(Input {
                            t,
                            node: id,
                            field: dom.field(id),
                            len: d.text.map_or(0, |l| l.0),
                        });
                    }
                }
                Some(MOUSE_MOVE | TOUCH_MOVE) => rec.activity.push(t),
                _ => {}
            }
        }
        _ => {}
    }
}
