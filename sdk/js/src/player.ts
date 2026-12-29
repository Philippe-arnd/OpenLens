/**
 * Dashboard replay player, served at `/assets/player.js` on the replay page
 * only. Plays a recording with rrweb's Replayer (MIT) inside its sandboxed
 * iframe; recorded scripts never run. Controls are our own: play/pause,
 * ±10 s, a seek bar with the session's events as markers, speed, "skip
 * idle", keyboard shortcuts, and the list of events that follows the
 * playhead (click one to jump there).
 *
 * The seek bar and the times shown cover active time only: each idle gap
 * (see `gaps.ts`) is a "⏸ … idle" marker and playback jumps it (#404).
 * Positions handed to rrweb stay real offsets from the first event.
 *
 * Markup it expects: `<div id="ol-player" data-src="…events.json"
 * data-timeline="…timeline.json" data-at="time?" data-frictions="[…]?">`.
 * With the page's "What happened" panel (`#ol-story`, #1061), its moment
 * links jump the player in place and follow the playhead, the frictions
 * (`data-frictions`: dead clicks, U-turns, corrected fields) are marked
 * on the seek bar, and the panel stands in for the player's event list.
 */
import { Replayer } from "rrweb";

import { clockAt, type Ev, fmt, type Gap, gapAt, gaps, idleLabel, toActive, toReal } from "./gaps";
import { keepDrawn, needsFocus, pictureOf, takesKey } from "./player-rules";

const root = document.getElementById("ol-player");
const src = root?.dataset.src;

function el<K extends keyof HTMLElementTagNameMap>(tag: K, attrs: Record<string, string> = {}, text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  if (text) e.textContent = text;
  return e;
}

async function main(): Promise<void> {
  if (!root || !src) return;
  const data = await read<{ events?: unknown[]; truncated?: boolean }>(src);
  if (!data) {
    root.textContent = "This recording cannot be loaded.";
    return;
  }
  const events = (data.events ?? []) as ConstructorParameters<typeof Replayer>[0];
  if (events.length < 2) {
    root.textContent = "This recording is still empty: it fills in as the session goes on.";
    return;
  }
  const picture = root.dataset.heatmap ? pictureOf(events as unknown as Ev[], root.dataset.path ?? "") : 0;
  if (picture === undefined) {
    root.textContent = "This recording has no picture of this page, so its clicks are not drawn over another one. The click map is on the Heatmap page.";
    return;
  }
  const stage = el("div", { class: "ol-stage" });
  const bar = el("div", { class: "ol-controls" });
  const back = el("button", { type: "button", class: "ol-jump", "aria-label": "Back 10 seconds", title: "Back 10 s (J)" }, "−10 s");
  const play = el("button", { type: "button", class: "ol-play", "aria-label": "Play", title: "Play / pause (Space)" }, "▶");
  const fwd = el("button", { type: "button", class: "ol-jump", "aria-label": "Forward 10 seconds", title: "Forward 10 s (L)" }, "+10 s");
  const track = el("div", { class: "ol-track" });
  const seek = el("input", { type: "range", min: "0", step: "100", value: "0", "aria-label": "Position" });
  const marks = el("div", { class: "ol-marks" });
  track.append(seek, marks);
  const time = el("span", { class: "ol-time" });
  const speed = el("select", { "aria-label": "Speed", title: "Speed (+ / −)" });
  for (const s of ["0.5", "1", "2", "4", "8"]) speed.append(el("option", { value: s }, `${s}×`));
  speed.value = "1";
  const skipLabel = el("label", { class: "ol-skip" });
  const skip = el("input", { type: "checkbox", checked: "" });
  skipLabel.append(skip, " skip idle");
  const zoom = el("button", { type: "button", class: "ol-zoom", "aria-pressed": "false", title: "Actual size (Z)" }, "1:1");
  bar.append(back, play, fwd, track, time, speed, skipLabel, zoom);
  const info = el("p", { class: "ol-info", "aria-live": "polite" });
  const legend = el("ul", { class: "ol-legend", "aria-label": "Event types" });
  const log = el("ol", { class: "ol-log", "aria-label": "Events in this session" });
  const help = el("p", { class: "ol-help" }, "Space play/pause · ←/→ ±5 s · after a click in the player: J/L ±10 s, K play/pause, +/− speed, Z actual size · click an event to jump to it");
  const main = el("div", { class: "ol-main" });
  main.append(stage, bar, info, legend, help);
  root.replaceChildren(main, log);
  // A click anywhere in the player gives it the focus, and so its letter keys.
  root.tabIndex = -1;
  const say = (text: string) => main.prepend(el("p", { class: "ol-info", role: "status" }, text));

  if (data.truncated) say("This recording is too large to be played whole: this is its beginning.");

  keepDrawn(events as unknown as Ev[]);
  const rep = new Replayer(events, { root: stage, skipInactive: true, mouseTail: false, showWarning: false });
  // Named, and out of the Tab order: its links and fields do nothing.
  const recorded = stage.querySelector("iframe");
  recorded?.setAttribute("title", "The recorded page");
  recorded?.setAttribute("tabindex", "-1");
  const total = rep.getMetaData().totalTime;
  const idle = gaps(events as unknown as Ev[]);
  // Real offset -> position on the seek bar (active time).
  const pos = (t: number) => toActive(idle, t);
  const span = pos(total);
  seek.max = String(span);
  let playing = false;
  let items: { t: number; li: HTMLLIElement }[] = [];
  let current: HTMLLIElement | undefined;
  // The panel's moments, as links to `?t=<ms>` (#1061).
  const story = document.getElementById("ol-story");
  const steps = [...(story?.querySelectorAll<HTMLAnchorElement>("a[data-t]") ?? [])].map((a) => ({ t: Number(a.dataset.t) || 0, a }));
  let step0: HTMLAnchorElement | undefined;
  // The panel and the comments under the player read the time its clock
  // reads; their links keep the real offset.
  for (const a of document.querySelectorAll<HTMLElement>("#ol-story a[data-t], a.ol-c-at[data-t]")) {
    (a.querySelector(".at") ?? a).textContent = clockAt(idle, Number(a.dataset.t) || 0);
  }
  const show = () => {
    let t = rep.getCurrentTime();
    const gap = playing ? gapAt(idle, t) : undefined;
    if (gap) {
      // Playback reached an idle gap: jump it.
      t = Math.min(total, gap.end);
      rep.play(t);
    }
    seek.value = String(pos(t));
    seek.setAttribute("aria-valuetext", `${fmt(pos(t))} of ${fmt(span)}`);
    time.textContent = `${fmt(pos(t))} / ${fmt(span)}`;
    // The event list follows the playhead.
    const now = [...items].reverse().find((x) => x.t <= t + 250)?.li;
    if (now !== current) {
      current?.removeAttribute("aria-current");
      now?.setAttribute("aria-current", "true");
      if (now) log.scrollTop = now.offsetTop - log.offsetTop - log.clientHeight / 2;
      current = now;
    }
    const here = [...steps].reverse().find((x) => x.t <= t + 250)?.a;
    if (here !== step0) {
      step0?.removeAttribute("aria-current");
      here?.setAttribute("aria-current", "step");
      step0 = here;
    }
  };
  const setPlaying = (p: boolean) => {
    playing = p;
    play.textContent = p ? "❚❚" : "▶";
    play.setAttribute("aria-label", p ? "Pause" : "Play");
  };
  const go = (t: number) => {
    const at = Math.max(0, Math.min(total, t));
    if (playing) rep.play(at);
    else rep.pause(at);
    show();
  };
  // Move by `d` ms of active time.
  const step = (d: number) => go(toReal(idle, pos(rep.getCurrentTime()) + d));
  const toggle = () => {
    if (playing) rep.pause();
    else rep.play(rep.getCurrentTime() >= total ? 0 : rep.getCurrentTime());
    setPlaying(!playing);
  };
  play.addEventListener("click", toggle);
  back.addEventListener("click", () => step(-10_000));
  fwd.addEventListener("click", () => step(10_000));
  seek.addEventListener("input", () => go(toReal(idle, Number(seek.value))));
  const setSpeed = (v: string) => {
    speed.value = v;
    rep.setConfig({ speed: Number(v) });
  };
  speed.addEventListener("change", () => setSpeed(speed.value));
  addEventListener("keydown", (e) => {
    // The click map is one picture: the keys stay the page's.
    if (root.dataset.heatmap || e.ctrlKey || e.metaKey || e.altKey || takesKey(e.target as HTMLElement, e.key)) return;
    if (needsFocus(e.key) && !root.contains(e.target as Node)) return;
    const opts = [...speed.options].map((o) => o.value);
    const i = opts.indexOf(speed.value);
    const keys: Record<string, () => void> = {
      " ": toggle,
      k: toggle,
      j: () => step(-10_000),
      l: () => step(10_000),
      ArrowLeft: () => step(-5_000),
      ArrowRight: () => step(5_000),
      "+": () => setSpeed(opts[Math.min(opts.length - 1, i + 1)] ?? "1"),
      "-": () => setSpeed(opts[Math.max(0, i - 1)] ?? "1"),
      z: () => zoom.click(),
    };
    const f = keys[e.key];
    if (f) {
      e.preventDefault();
      f();
    }
  });
  skip.addEventListener("change", () => rep.setConfig({ skipInactive: skip.checked }));
  rep.on("finish", () => setPlaying(false));
  setInterval(show, 250);

  // Fit the recorded viewport into the room left on screen ("contain",
  // up to 2×), so the whole page and the controls show without scrolling;
  // the controls take the video's width. 1:1 shows actual size, scrolling
  // inside the stage. Heatmaps fit the width only (the page is tall).
  let actual = false;
  const widthOnly = Boolean(root.dataset.heatmap);
  const fit = () => {
    const wrapper = stage.querySelector<HTMLElement>(".replayer-wrapper");
    const frame = stage.querySelector("iframe");
    if (!wrapper || !frame) return;
    const w = Number(frame.getAttribute("width")) || 1;
    const h = Number(frame.getAttribute("height")) || 600;
    const room = main.clientWidth;
    const below = bar.offsetHeight + info.offsetHeight + 24;
    const top = Math.max(0, stage.getBoundingClientRect().top + scrollY);
    const tall = Math.max(240, innerHeight - Math.min(top, innerHeight / 3) - below);
    let scale = widthOnly ? Math.min(1, room / w) : Math.min(2, room / w, tall / h);
    if (actual) scale = 1;
    wrapper.style.transform = `scale(${scale})`;
    wrapper.style.transformOrigin = "0 0";
    const shownW = Math.min(room, w * scale);
    stage.style.width = `${shownW}px`;
    stage.style.height = `${actual ? Math.min(h, tall) : h * scale}px`;
    stage.style.overflow = actual ? "auto" : "hidden";
    root.style.setProperty("--ol-w", `${Math.max(shownW, Math.min(room, 320))}px`);
    const kind = w < 600 ? "Phone" : w < 1024 ? "Tablet" : "Desktop";
    info.textContent = `${kind} · ${w}×${h} · ${Math.round(scale * 100)} %`;
  };
  zoom.addEventListener("click", () => {
    actual = !actual;
    zoom.setAttribute("aria-pressed", String(actual));
    fit();
  });
  rep.on("resize", fit);
  addEventListener("resize", fit);
  if (typeof ResizeObserver !== "undefined") new ResizeObserver(() => fit()).observe(root);

  // data-at is a UTC timestamp ("2026-11-22 01:22:01.1"): start 3 s before it.
  if (root.dataset.heatmap) {
    help.hidden = true;
    await heatmapMode(rep, stage, bar, picture, root.dataset.heatmap, fit, say);
    return;
  }

  const first0 = (events[0] as { timestamp: number }).timestamp;
  const sc: Scale = { total, span, pos };
  if (root.dataset.timeline) {
    const told = await timeline(root.dataset.timeline, first0, sc, marks, legend, log, (t) => go(t - 1000));
    if (!told) say("The events of this session cannot be read now: the bar and the list do not show them.");
    items = told ?? [];
  }
  frictions(root.dataset.frictions, sc, marks, legend, (t) => go(t - 1000));
  for (const x of steps) {
    x.a.addEventListener("click", (e) => {
      e.preventDefault();
      go(Math.min(x.t, total));
    });
  }
  items = items
    .concat(comments(root.dataset.comments, sc, marks, (t) => go(t)))
    .concat(idleMarks(idle, sc, marks, (t) => go(t)))
    .sort((a, b) => a.t - b.t);
  for (const x of items) log.append(x.li);
  legend.hidden = !legend.childElementCount;
  // A panel that lists the moments tells the session: the list would say
  // it twice. A panel without them (digest not available) leaves it.
  if (!items.length || steps.length) log.hidden = true;
  // The comment form takes the moment the player is at (paused on focus).
  const form = document.getElementById("ol-comment") as HTMLFormElement | null;
  const atField = form?.querySelector<HTMLInputElement>("input[name=at]");
  form?.querySelector("textarea")?.addEventListener("focus", () => {
    if (playing) toggle();
  });
  form?.addEventListener("submit", () => {
    if (atField) atField.value = String(Math.round(rep.getCurrentTime()));
  });

  const at = root.dataset.at ? Date.parse(`${root.dataset.at.replace(" ", "T").slice(0, 23)}Z`) || 0 : 0;
  const first = (events[0] as { timestamp: number }).timestamp;
  const t0 = Number(root.dataset.t);
  const offset = root.dataset.t && t0 >= 0 ? Math.min(t0, total) : at > first ? Math.min(at - first - 3000, total) : 0;
  rep.pause(Math.max(0, offset));
  fit();
  show();
}

interface Mark {
  event: string;
  ms: number;
  feature?: string | null;
  path?: string | null;
  message?: string | null;
  rage?: boolean | null;
}

// Fixed order and colours (checked for colour-blind separation in light and
// dark); errors use the status colour and their own shape.
const KINDS: Record<string, string> = {
  page: "Page view",
  goal: "Success or custom event",
  submit: "Form sent",
  click: "Click",
  rage: "Rage click",
  error: "Error",
};

function kindOf(m: Mark): string {
  if (m.event === "$pageview") return "page";
  if (m.event === "$click") return m.rage ? "rage" : "click";
  if (m.event === "$submit") return "submit";
  if (m.event === "$error" || m.event === "$request_failed") return "error";
  return "goal";
}

function labelOf(m: Mark): string {
  switch (m.event) {
    case "$pageview":
      return m.path ?? "page";
    case "$click":
    case "$submit":
      return m.feature ? `${m.event === "$click" ? "click" : "submit"}: ${m.feature}` : `${m.event.slice(1)} on ${m.path ?? "the page"}`;
    case "$error":
      return `error: ${m.message ?? "unknown"}`;
    case "$request_failed":
      return `failed request on ${m.path ?? "the page"}`;
    case "$feature":
      return `feature: ${m.feature ?? ""}`;
    default:
      return m.event;
  }
}

/** Real offsets (what rrweb plays) and their place on the seek bar, which
 * covers active time only (#404). */
interface Scale {
  /** Real length of the recording, ms. */
  total: number;
  /** Active length, ms: the seek bar's range. */
  span: number;
  /** Real offset -> active time. */
  pos: (t: number) => number;
}

function left(sc: Scale, t: number): string {
  return `${sc.span ? (sc.pos(t) / sc.span) * 100 : 0}%`;
}

/** A "⏸ … idle" marker on the track and in the list for each gap; a click
 * goes to where activity resumes. */
function idleMarks(gs: readonly Gap[], sc: Scale, marks: HTMLElement, jump: (t: number) => void): { t: number; li: HTMLLIElement }[] {
  return gs.map((g) => {
    const label = `${idleLabel(g.end - g.start)} idle`;
    const at = fmt(sc.pos(g.start));
    const b = el("button", { type: "button", class: "ol-mark ol-gap k-idle", title: `${at} · ${label}`, "aria-label": `${at}, ${label}` }, "⏸");
    b.style.left = left(sc, g.start);
    b.addEventListener("click", () => jump(g.end));
    marks.append(b);
    const li = el("li", { class: "k-idle" });
    const go = el("button", { type: "button" });
    go.append(el("span", { class: "ol-at" }, at), el("span", { class: "ol-dot", "aria-hidden": "true" }), el("span", { class: "ol-what" }, `⏸ ${label}`));
    go.addEventListener("click", () => jump(g.end));
    li.append(go);
    return { t: g.start, li };
  });
}

/** Session events this long before the recording are not in it. */
const EARLIER_MS = 10_000;

/** The JSON at `url`; undefined when it cannot be read. */
async function read<T>(url: string): Promise<T | undefined> {
  try {
    const r = await fetch(url, { credentials: "same-origin" });
    return r.ok ? ((await r.json()) as T) : undefined;
  } catch {
    return undefined;
  }
}

/** Markers on the seek bar, a legend, and the list of events; undefined
 * when the events cannot be read. */
async function timeline(
  url: string,
  first: number,
  sc: Scale,
  marks: HTMLElement,
  legend: HTMLElement,
  log: HTMLElement,
  jump: (t: number) => void,
): Promise<{ t: number; li: HTMLLIElement }[] | undefined> {
  const data = await read<{ events?: Mark[] }>(url);
  if (!data) return undefined;
  const seen = new Set<string>();
  const out: { t: number; li: HTMLLIElement }[] = [];
  for (const m of data.events ?? []) {
    // A recording that starts mid-session (sent after an error or a rage
    // click, #327) has none of the session's earlier events. The page view
    // a few seconds before the recorder loaded still shows, at the start.
    if (m.ms < first - EARLIER_MS) continue;
    const t = Math.max(0, Math.min(sc.total, m.ms - first));
    const k = kindOf(m);
    seen.add(k);
    const label = labelOf(m);
    const b = el("button", { type: "button", class: `ol-mark k-${k}`, title: `${fmt(sc.pos(t))} · ${label}`, "aria-label": `${fmt(sc.pos(t))}, ${label}` });
    b.style.left = left(sc, t);
    b.addEventListener("click", () => jump(t));
    marks.append(b);
    const li = el("li", { class: `k-${k}` });
    const go = el("button", { type: "button" });
    go.append(el("span", { class: "ol-at" }, fmt(sc.pos(t))), el("span", { class: "ol-dot", "aria-hidden": "true" }), el("span", { class: "ol-what" }, label));
    go.addEventListener("click", () => jump(t));
    li.append(go);
    log.append(li);
    out.push({ t, li });
  }
  for (const [k, name] of Object.entries(KINDS)) {
    if (!seen.has(k)) continue;
    const li = el("li", { class: `k-${k}` });
    li.append(el("span", { class: "ol-dot", "aria-hidden": "true" }), name);
    legend.append(li);
  }
  return out;
}

// The digest's frictions the session's events do not carry (#1061).
const FRICTIONS: Record<string, [string, string]> = {
  dead_click: ["dead", "Dead click"],
  u_turn: ["uturn", "U-turn"],
  correction: ["fix", "Corrected field"],
  search_no_result: ["dead", "Search with no result"],
  help: ["uturn", "Help asked for"],
};

/** Dead clicks, U-turns and corrected fields from the session digest
 * (`data-frictions`): markers on the track, and their legend. */
function frictions(raw: string | undefined, sc: Scale, marks: HTMLElement, legend: HTMLElement, jump: (t: number) => void): void {
  let list: { ms: number; kind: string; label?: string | null }[] = [];
  try {
    list = JSON.parse(raw ?? "[]");
  } catch {
    return;
  }
  const seen = new Set<string>();
  for (const f of list) {
    const k = FRICTIONS[f.kind];
    if (!k) continue;
    seen.add(f.kind);
    const t = Math.max(0, Math.min(sc.total, f.ms));
    const label = f.label ? `${k[1]}: ${f.label}` : k[1];
    const b = el("button", { type: "button", class: `ol-mark k-${k[0]}`, title: `${fmt(sc.pos(t))} · ${label}`, "aria-label": `${fmt(sc.pos(t))}, ${label}` });
    b.style.left = left(sc, t);
    b.addEventListener("click", () => jump(t));
    marks.append(b);
  }
  for (const [kind, [cls, name]] of Object.entries(FRICTIONS)) {
    if (!seen.has(kind)) continue;
    const li = el("li", { class: `k-${cls}` });
    li.append(el("span", { class: "ol-dot", "aria-hidden": "true" }), name);
    legend.append(li);
  }
}

/** Comments pinned to moments (#213): markers on the track and entries in
 * the list, distinct from events. */
function comments(
  raw: string | undefined,
  sc: Scale,
  marks: HTMLElement,
  jump: (t: number) => void,
): { t: number; li: HTMLLIElement }[] {
  let list: { id: number; ms: number; body: string; author: string }[] = [];
  try {
    list = JSON.parse(raw ?? "[]");
  } catch {
    return [];
  }
  return list.map((c) => {
    const t = Math.max(0, Math.min(sc.total, c.ms));
    const label = `${c.author}: ${c.body}`;
    const b = el("button", { type: "button", class: "ol-mark k-note", title: `${fmt(sc.pos(t))} · ${label}`, "aria-label": `Comment at ${fmt(sc.pos(t))}, ${label}` });
    b.style.left = left(sc, t);
    b.addEventListener("click", () => jump(t));
    marks.append(b);
    const li = el("li", { class: "k-note" });
    const go = el("button", { type: "button" });
    go.append(el("span", { class: "ol-at" }, fmt(sc.pos(t))), el("span", { class: "ol-dot", "aria-hidden": "true" }), el("span", { class: "ol-what" }, `💬 ${label}`));
    go.addEventListener("click", () => jump(t));
    li.append(go);
    return { t, li };
  });
}

interface ClickMapJson {
  columns: number;
  row: number;
  map: { cells: [number, number, number, number][] };
}

/** Heatmap over the real page: show the recording at `picture`, where it
 * shows the page (`pictureOf`), stretch the frame to the whole page, and
 * draw the click density on it. */
async function heatmapMode(
  rep: Replayer,
  stage: HTMLElement,
  bar: HTMLElement,
  picture: number,
  url: string,
  fit: () => void,
  say: (text: string) => void,
): Promise<void> {
  bar.hidden = true;
  rep.pause(picture);
  const data = await read<ClickMapJson>(url);
  if (!data) {
    say("The clicks of this page cannot be read now.");
    return;
  }
  await new Promise((done) => setTimeout(done, 300));
  const frame = stage.querySelector("iframe");
  const wrapper = stage.querySelector<HTMLElement>(".replayer-wrapper");
  if (!frame || !wrapper) return;
  const doc = frame.contentDocument;
  const width = Number(frame.getAttribute("width")) || 1280;
  const height = Math.max(
    Number(frame.getAttribute("height")) || 0,
    doc?.documentElement?.scrollHeight ?? 0,
    doc?.body?.scrollHeight ?? 0,
  );
  frame.setAttribute("height", String(height));
  const layer = document.createElement("div");
  layer.className = "ol-heat";
  layer.style.width = `${width}px`;
  layer.style.height = `${height}px`;
  const max = Math.max(1, ...data.map.cells.map((c) => c[2]));
  const size = Math.max(18, (width / data.columns) * 1.8);
  for (const [cx, cy, n] of data.map.cells) {
    const dot = document.createElement("span");
    dot.style.left = `${((cx + 0.5) / data.columns) * width}px`;
    dot.style.top = `${cy * data.row + data.row / 2}px`;
    dot.style.width = dot.style.height = `${size}px`;
    dot.style.opacity = String(Math.min(1, 0.25 + (0.75 * n) / max));
    layer.append(dot);
  }
  wrapper.style.position = "relative";
  wrapper.append(layer);
  fit();
}

// A recording that rrweb cannot play says so, instead of loading for ever.
main().catch(() => {
  if (root) root.textContent = "This recording cannot be played.";
});
