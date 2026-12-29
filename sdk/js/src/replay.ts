/**
 * Session replay recorder, a separate bundle served at `/r.js`.
 *
 * The core SDK loads it lazily (after the page is idle, only with consent)
 * and hands over a bridge on `window.__openlensReplay`. This file records DOM
 * changes with rrweb (MIT) and sends them to `POST /r` in numbered chunks,
 * keyed by the same session id as the analytics events.
 *
 * The recorder pauses after two minutes without input and as soon as the
 * tab is hidden (#404): nothing is recorded or sent while paused. The next
 * input, or the tab coming back, resumes the same replay with a custom
 * `idle` event (the gap length) and a fresh full snapshot; after the
 * session gap the core SDK starts a new session, so a new replay.
 *
 * Sampling (#327, D-035): a session the core SDK did not draw for
 * recording keeps only a rolling buffer in memory (a full snapshot every
 * 60 s, the last one or two minutes kept), sent when an error or a rage
 * click happens; the session is recorded from then on. Nothing buffered
 * leaves the page without such a trigger. Withdrawing consent stops the
 * recorder and empties the buffer; giving it again starts from a fresh
 * full snapshot.
 *
 * A chunk the server could not take is sent again a few times, one a tick,
 * with its own number.
 *
 * Privacy defaults: every input value and every text is masked, in the
 * attributes too (`scrub.ts`, D-289), except text inside
 * `data-openlens-unmask` (and not inside `data-openlens-mask`) that the app
 * marks as safe to show; elements with `data-openlens-block` (and
 * `data-openlens-ignore`) are not recorded at all.
 */
import { record } from "rrweb";

// No input for IDLE_MS pauses the recorder; the player and the server's
// active time use the same delay.
import { IDLE_MS } from "./gaps";
import { pageAddress } from "./route";
import { type Item, chunks, size, trim } from "./sampling";
import { BLOCKED, type El, type RecEvent, mask, scrub } from "./scrub";

export interface Bridge {
  host: string;
  key: string;
  /** Current session and person, read at every event. */
  ids(): { sid: string; uid: string };
  /** False once consent is withdrawn, and in the anonymous mode (D-295). */
  allowed(): boolean;
  /** The page's own `fetch`, before the SDK wrapped it: the recorder's
   * requests stay out of the host app's error monitoring (#433). */
  fetch?: typeof fetch;
  /** Send while the page goes away, within the budget the core SDK shares
   * with its own last batch, or park it for the next visit (#433). */
  unload?: (url: string, body: string) => unknown;
  /** Input after a pause is activity: the core SDK refreshes the session
   * (a new one after its 30-minute gap) before the recorder resumes (#404). */
  touch?: () => void;
  /** Is the current session recorded (#327)? `undefined` while the rate
   * is not known yet. A core SDK without it records every session. */
  sampled?: () => boolean | undefined;
  /** Set by the recorder: the core SDK calls it after a trigger (error,
   * rage click) or a consent change, so the buffer goes out (or is
   * emptied) at once. */
  wake?: () => void;
}

declare global {
  interface Window {
    __openlensReplay?: Bridge;
  }
}

const FLUSH_MS = 10_000;
const MAX_EVENTS = 300;
/** About 30 KB of buffered events: the chunk sent as the page goes away
 * then fits the browsers' ~64 KB unload budget (#433). */
const MAX_CHARS = 30_000;
/** A session left out takes a full snapshot this often while buffering. */
const CHECKOUT_MS = 60_000;
/** Most characters the rolling buffer holds (about 1 MB of events). */
const BUFFER_CHARS = 1_000_000;
/** Times a chunk is sent again when the server is away or busy: with one
 * try a tick, a restart or an upgrade is over by then. */
const RETRIES = 6;
/** Most characters of chunks waiting to be sent again. */
const UNSENT_CHARS = 1_000_000;
/** Most of them handed over as the page goes away: half of what the core
 * SDK keeps for the next visit, so its events keep their place there. */
const LEAVING_CHARS = 128_000;
/** What counts as input. */
const INPUTS = ["mousemove", "mousedown", "pointerdown", "keydown", "wheel", "scroll", "touchstart"];

/** What is used of rrweb's `record`. */
export interface Recorder {
  (options: object): (() => void) | undefined;
  takeFullSnapshot(isCheckout?: boolean): void;
  mirror: { getNode(id: number): unknown };
}

/** Record this page. `rr` is rrweb's recorder (the tests bring their own). */
export function start(b: Bridge, rr: Recorder = record): void {
  let buf: Item[] = [];
  let chars = 0;
  // The session being recorded and whose it is. Signing out starts another
  // session: what is still buffered then goes out under these two, never
  // under the id of whoever signs in next.
  let { sid, uid } = b.ids();
  const sampled = () => !b.sampled || b.sampled() === true;
  // Recording live, or buffering until a trigger (#327).
  let live = sampled();
  const clear = () => {
    buf = [];
    chars = 0;
  };
  const url = `${b.host.replace(/\/$/, "")}/r?key=${encodeURIComponent(b.key)}`;

  // Chunk numbers are shared by the tabs of one session, so retries and
  // parallel tabs never overwrite each other.
  const nextSeq = (s: string): number => {
    const k = `openlens_rseq_${s}`;
    try {
      const n = Number(localStorage.getItem(k) || "0");
      localStorage.setItem(k, String(n + 1));
      return n;
    } catch {
      return Math.floor(Math.random() * 9000) + 1000;
    }
  };

  // Chunks to send again, with the tries each has left.
  let unsent: { body: string; left: number }[] = [];
  // Is a chunk lost? What follows it cannot be drawn without a new picture.
  let lost = false;
  const hold = (body: string, left: number) => {
    if (!b.allowed()) return;
    if (left) unsent.push({ body, left: left - 1 });
    else lost = true;
    let n = unsent.reduce((sum, x) => sum + x.body.length, 0);
    while (unsent.length > 1 && n > UNSENT_CHARS) {
      n -= unsent.shift()?.body.length ?? 0;
      lost = true;
    }
  };

  /** Send a chunk; `left` tries remain if the server cannot take it now. */
  const upload = (body: string, left: number, unloading: boolean, then?: () => void) => {
    const post = b.fetch ?? fetch;
    const keepalive = unloading && body.length < 60_000;
    // Compressing takes a moment: the person may have said no meanwhile, or
    // chosen the anonymous mode (D-295).
    const go = async (payload: BodyInit) =>
      b.allowed() &&
      post(url, { method: "POST", body: payload, keepalive, headers: { "content-type": "text/plain" } }).then(
        // The same answers as the events' queue: a chunk that is refused
        // (too large, not valid) would be refused again.
        (r) => {
          if (r.status >= 500 || r.status === 429) return hold(body, left);
          if (lost && r.status < 400) {
            lost = false;
            if (stop) rr.takeFullSnapshot(true);
          }
          then?.();
        },
        () => hold(body, left),
      );
    if (!unloading && typeof CompressionStream !== "undefined") {
      new Response(new Blob([body]).stream().pipeThrough(new CompressionStream("gzip")))
        .blob()
        .then(go, () => go(body));
    } else void go(body);
  };

  /** Send one chunk again, then the next ones as long as the server takes
   * them: a server that is down gets one request a tick, not all of them. */
  const resend = () => {
    const u = unsent.shift();
    if (u) upload(u.body, u.left, false, resend);
  };

  const send = (events: unknown[], s: string, who: string, unloading: boolean) => {
    if (!events.length || !b.allowed()) return;
    const body = JSON.stringify({ session_id: s.replace(/[^A-Za-z0-9_-]/g, ""), distinct_id: who, seq: nextSeq(s), events });
    if (unloading && b.unload) b.unload(url, body);
    else upload(body, RETRIES, unloading);
  };

  // The recorder's stop function; none while paused.
  let stop: (() => void) | undefined;
  let lastInput = Date.now();
  let pausedAt = 0;
  // The session the recorder paused in: resuming in it adds an idle event.
  let pausedIn = "";
  // Stopped because consent was withdrawn, until it is given again.
  let refused = false;

  /** Send what is buffered, and follow the core SDK into a new session. */
  const flush = (unloading = false) => {
    const cur = b.ids();
    if (cur.sid === sid) uid = cur.uid;
    // Buffering, nothing is sent; a buffer of an earlier session is dropped.
    if (live || cur.sid !== sid) {
      const events = buf;
      clear();
      if (live) for (const c of chunks(events, MAX_EVENTS, MAX_CHARS)) send(c, sid, uid, unloading);
    }
    if (cur.sid !== sid) {
      // A new session started: its recording needs its own full snapshot
      // (taken by the recorder itself when it resumes, if it is paused),
      // and its own draw.
      ({ sid, uid } = cur);
      live = sampled();
      if (stop) rr.takeFullSnapshot(true);
    }
  };

  const add = (e: RecEvent) => {
    const n = JSON.stringify(e).length;
    buf.push({ e, n });
    chars += n;
  };

  // The page's address, and as the recording names it.
  let href = "";
  let page = "";

  const keep = (e: RecEvent) => {
    if (!b.allowed()) return clear();
    const cur = b.ids();
    if (cur.sid === sid) uid = cur.uid;
    scrub(e, (id) => rr.mirror.getNode(id) as El | null, location.href);
    if (location.href !== href) {
      href = location.href;
      const next = pageAddress(href);
      // rrweb names the page with a full snapshot only: say when the app's
      // router changes it (the heatmap looks for a page's picture).
      if (next !== page && e.type !== 4) add({ type: 5, timestamp: e.timestamp, data: { tag: "page", payload: { href: next } } });
      page = next;
    }
    add(e);
    // Signed out, or the session is over: what follows is another recording.
    if (cur.sid !== sid) flush();
    else if (live) {
      if (buf.length >= MAX_EVENTS || chars >= MAX_CHARS) flush();
    } else if (e.type === 2) {
      // A full snapshot: keep from the one before it.
      buf = trim(buf, BUFFER_CHARS);
      chars = size(buf);
    }
  };

  /** Stop recording, until [`resume`]. */
  const halt = () => {
    if (!stop) return;
    stop();
    stop = undefined;
    pausedAt = Date.now();
    pausedIn = sid;
  };

  // A trigger, the rate arriving, another tab's trigger or new session, or
  // a change of consent: send the buffer and go live, or empty it.
  const wake = () => {
    if (!b.allowed()) {
      halt();
      clear();
      unsent = [];
      refused = true;
      return;
    }
    // Asked first: it also reads what the other tabs saved.
    const on = live || sampled();
    if (b.ids().sid !== sid) flush();
    else if (on && !live) {
      live = true;
      flush();
    }
    // What changed on the page meanwhile was not recorded: start afresh.
    if (refused && document.visibilityState !== "hidden") resume();
  };
  b.wake = wake;

  const rec = () => {
    const options: NonNullable<Parameters<typeof record<RecEvent>>[0]> = {
      emit: keep,
      maskAllInputs: true,
      // Tell the person's input from values the page sets itself (a form
      // filled on mount): the server's digest ignores the latter (#998).
      userTriggeredOnInput: true,
      // Every text is masked unless the app opts a part in with
      // data-openlens-unmask (data-openlens-mask inside it still wins).
      maskTextSelector: "*",
      maskTextFn: mask,
      blockSelector: BLOCKED,
      slimDOMOptions: "all",
      recordCanvas: false,
      collectFonts: false,
      inlineImages: false,
      sampling: { mousemove: 100, scroll: 150, media: 800, input: "last" },
    };
    return rr(options);
  };

  // Hidden or idle: stop recording and send what is buffered, through the
  // unload path when the tab is hidden (the page may never come back).
  const pause = (unloading: boolean) => {
    if (!stop) return;
    halt();
    flush(unloading);
  };

  const resume = () => {
    if (stop || !b.allowed()) return;
    refused = false;
    const now = Date.now();
    b.touch?.();
    // A new session is a new replay, with its own draw. The same one goes
    // on: mark the gap.
    if (b.ids().sid !== sid) flush();
    else if (sid === pausedIn) keep({ type: 5, timestamp: now, data: { tag: "idle", payload: { ms: now - pausedAt } } });
    lastInput = now;
    stop = rec();
  };

  const onInput = () => {
    lastInput = Date.now();
    if (!stop && document.visibilityState !== "hidden") resume();
  };
  for (const t of INPUTS) addEventListener(t, onInput, { capture: true, passive: true });

  if (document.visibilityState !== "hidden" && b.allowed()) stop = rec();
  setInterval(() => {
    wake();
    resend();
    if (!stop) return;
    if (Date.now() - lastInput >= IDLE_MS) pause(false);
    else flush();
    if (!live && chars > BUFFER_CHARS) {
      // Over the cap even from the latest snapshot: start again from a new one.
      clear();
      rr.takeFullSnapshot(true);
    }
  }, FLUSH_MS);
  // The checkouts of a buffering session (rrweb's checkoutEveryNms, but
  // only until the session goes live).
  setInterval(() => {
    if (!live && stop) rr.takeFullSnapshot(true);
  }, CHECKOUT_MS);
  addEventListener("visibilitychange", () => (document.visibilityState === "hidden" ? pause(true) : resume()));
  addEventListener("pagehide", () => {
    flush(true);
    // The last chance of the chunks that wait: what does not fit the
    // budget is parked for the next visit.
    const { unload } = b;
    if (!unload || !b.allowed()) return;
    let room = LEAVING_CHARS;
    unsent = unsent.filter(({ body }) => {
      if (body.length > room) return true;
      room -= body.length;
      unload(url, body);
      return false;
    });
  });
}

if (typeof window !== "undefined" && window.__openlensReplay) start(window.__openlensReplay);
