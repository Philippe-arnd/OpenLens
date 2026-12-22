/**
 * The mood check (#1083, D-177), a separate bundle served at `/m.js`: one
 * question, "How's it going today?", with three answers, asked after a
 * success event or at a calm moment, at most once every 30 days in a
 * browser. The core SDK loads it only while the project has it on and the
 * browser is due, and hands it `window.__openlensMood`.
 *
 * Two events at most: `$mood_shown` when it shows, `$mood` when the person
 * answers (`$level` 1 to 3; after *not great*, an optional `$text`, held
 * until it is sent, the prompt closed or the page left). Closing it sends
 * nothing more. The card lives in a shadow root styled by a constructed
 * sheet (no inline style, for strict CSPs), is left out of replays and of
 * click capture, and has no motion for people who ask for less.
 */
import { type MoodBridge, WORDS, calm, due, lang } from "./mood-rules";

declare global {
  interface Window {
    __openlensMood?: MoodBridge;
  }
}

const HOST_ID = "openlens-mood";

const STYLE = `
:host { all: initial; }
.card { position: fixed; right: 20px; bottom: 20px; z-index: 2147483000; box-sizing: border-box;
  width: min(360px, calc(100vw - 40px)); padding: 14px 16px;
  background: #fff; color: #17161f; border: 1px solid #e9e6e0; border-radius: 14px;
  box-shadow: 0 10px 30px rgba(23,22,31,.15); font: 14px/1.4 system-ui, -apple-system, "Segoe UI", sans-serif; }
@media (prefers-color-scheme: dark) {
  .card { background: #15151c; color: #ecebf5; border-color: #262532; }
  .x, .hint { color: #a9a6b8; }
}
@media (prefers-reduced-motion: no-preference) {
  .card { animation: rise .18s ease-out; }
  @keyframes rise { from { opacity: 0; transform: translateY(6px); } }
}
.q { font-weight: 600; margin: 0 28px 10px 0; }
.x { position: absolute; top: 6px; right: 8px; width: 28px; height: 28px; border: 0; border-radius: 6px;
  background: none; color: #5f5c6e; font-size: 18px; line-height: 1; cursor: pointer; }
.row { display: flex; gap: 6px; }
.row button, .send { flex: 1; border: 1px solid #d9d5ce; background: transparent; color: inherit;
  border-radius: 999px; padding: 7px 10px; cursor: pointer; font: inherit; }
.row button:hover, .send:hover { border-color: #6d5efc; }
button:focus-visible, textarea:focus-visible { outline: 2px solid #6d5efc; outline-offset: 2px; }
label { display: block; margin: 0 0 6px; }
.hint { color: #5f5c6e; }
textarea { display: block; width: 100%; box-sizing: border-box; min-height: 64px; padding: 8px; resize: vertical;
  border: 1px solid #d9d5ce; border-radius: 9px; background: transparent; color: inherit; font: inherit; }
.send { flex: none; margin-top: 8px; }
.thanks { margin: 0; }
`;

const b = window.__openlensMood;
if (b && !b.seen) watch(b);

/** The stored key of the last time this browser was asked. */
function storeKey(m: MoodBridge): string {
  return `${m.key}_mood`;
}

/** The browser is due; false when the store cannot be read (the cap could
 * not be kept). */
function isDue(m: MoodBridge, now: number): boolean {
  try {
    return due(localStorage.getItem(storeKey(m)), now);
  } catch {
    return false;
  }
}

/** A field that takes typing has focus. */
function typing(): boolean {
  const a = document.activeElement;
  return (
    a instanceof HTMLInputElement ||
    a instanceof HTMLTextAreaElement ||
    a instanceof HTMLSelectElement ||
    (a instanceof HTMLElement && a.isContentEditable)
  );
}

/** Watch the page for a calm moment, then ask once. */
function watch(m: MoodBridge): void {
  const since = Date.now();
  let lastInput = since;
  let inputs = 0;
  let success: number | undefined;
  let after: string | undefined;
  const opts = { capture: true, passive: true };
  const counted = () => {
    lastInput = Date.now();
    inputs++;
  };
  const moved = () => {
    lastInput = Date.now();
  };
  addEventListener("pointerdown", counted, opts);
  addEventListener("keydown", counted, opts);
  addEventListener("scroll", moved, opts);
  m.seen = (event) => {
    if (m.after.includes(event)) {
      success = Date.now();
      after = event;
    }
  };
  const timer = setInterval(() => {
    const now = Date.now();
    if (!m.allowed() || !isDue(m, now)) {
      clearInterval(timer);
      return;
    }
    if (m.busy() || document.getElementById(HOST_ID)) return;
    const moment = { now, lastInput, since, inputs, success, typing: typing(), hidden: document.visibilityState === "hidden" };
    if (!calm(moment)) return;
    clearInterval(timer);
    removeEventListener("pointerdown", counted, opts);
    removeEventListener("keydown", counted, opts);
    removeEventListener("scroll", moved, opts);
    show(m, after);
  }, 1000);
}

/** Show the prompt; `after` is the success event it follows, if any. */
function show(m: MoodBridge, after: string | undefined): void {
  const w = WORDS[lang(document.documentElement.lang)];
  const host = document.createElement("div");
  host.id = HOST_ID;
  host.setAttribute("data-openlens-block", "");
  host.setAttribute("data-openlens-ignore", "");
  const root = host.attachShadow({ mode: "open" });
  try {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(STYLE);
    root.adoptedStyleSheets = [sheet];
  } catch {
    // No constructed sheets: an unstyled card would not be ours to show.
    return;
  }
  const now = Date.now();
  try {
    localStorage.setItem(storeKey(m), String(now));
  } catch {
    return;
  }
  const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = ""): HTMLElementTagNameMap[K] => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text) e.textContent = text;
    return e;
  };
  const extra = after ? { $after: after } : {};
  const card = el("div", "card");
  card.setAttribute("role", "dialog");
  card.setAttribute("aria-labelledby", "q");
  const q = el("p", "q", w.question);
  q.id = "q";
  const x = el("button", "x", "×");
  x.type = "button";
  x.setAttribute("aria-label", w.close);
  const row = el("div", "row");
  /** Not great, held until sent, closed or the page is left. */
  let held = false;
  let done = false;
  const answer = (level: number, text?: string, beacon = false) => {
    if (done) return;
    done = true;
    m.track("$mood", text ? { ...extra, $level: level, $text: text } : { ...extra, $level: level });
    m.flush(beacon);
  };
  const leave = () => held && answer(1, undefined, true);
  const close = (thanks: boolean) => {
    removeEventListener("pagehide", leave);
    clearInterval(guard);
    m.open = false;
    if (!thanks) return host.remove();
    card.replaceChildren(el("p", "thanks", w.thanks));
    setTimeout(() => host.remove(), 1200);
  };
  x.onclick = () => {
    if (held) answer(1);
    close(held);
  };
  card.addEventListener("keydown", (e) => {
    if (e.key === "Escape") x.click();
  });
  w.levels.forEach((label, i) => {
    const btn = el("button", "", label);
    btn.type = "button";
    btn.onclick = () => {
      if (i > 0) {
        answer(i + 1);
        return close(true);
      }
      held = true;
      const area = el("textarea");
      area.id = "why";
      area.maxLength = 1000;
      const lab = el("label", "", `${w.why} `);
      lab.htmlFor = "why";
      lab.append(el("span", "hint", w.optional));
      const send = el("button", "send", w.send);
      send.type = "button";
      send.onclick = () => {
        answer(1, area.value.trim().slice(0, 1000) || undefined);
        close(true);
      };
      row.replaceWith(lab, area, send);
      area.focus();
    };
    row.append(btn);
  });
  card.append(x, q, row);
  root.append(card);
  // Consent withdrawn while it is open: it goes, and nothing is sent.
  const guard = setInterval(() => {
    if (m.allowed()) return;
    held = false;
    done = true;
    close(false);
  }, 1000);
  addEventListener("pagehide", leave);
  m.open = true;
  m.track("$mood_shown", extra);
  document.body.append(host);
}

export {};
