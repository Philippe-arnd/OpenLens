// The trace filter (#959, D-157): which trace ids this process received in
// one 10-minute window, as a Bloom filter, so OpenLens can tell a request
// the browser saw fail that never reached the server (the network or the
// device) from one the server answered. Only trace ids, which are random:
// no URL, no user, no session.
//
// The algorithm, `ol-bloom-1`, is the same in every SDK and on the server
// (sdk/SERVER.md, docs/decisions/D-157.md); sdk/trace-filter-vector.json is
// the shared test vector.

/** Name of the algorithm, sent with each filter. */
export const FILTER_ALG = "ol-bloom-1";
/** Bits of one filter (16 KiB). */
export const FILTER_BITS = 1 << 17;
/** Bit positions per trace id. */
export const FILTER_HASHES = 7;
/** Trace ids one filter holds at most: past it, the filter is saturated
 * and no more ids go in, so its false-positive rate stays at its bound. */
export const FILTER_CAPACITY = 10000;
/** Length of one filter's window, whatever the stats window: fixed, like
 * runtime health, so a busy app sends 144 filters a day per process. */
export const FILTER_WINDOW_MS = 10 * 60 * 1000;
/** Open windows kept at most (a bound on memory: 16 KiB each). Every
 * flush (5 s) sends the closed ones, so more is a stalled timer. */
const MAX_OPEN = 3;

/** FNV-1a, 32 bits, over the char codes of `s` (ASCII here). */
export function fnv1a32(s) {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i) & 0xff;
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h >>> 0;
}

/** The bit positions of a trace id (32 lowercase hex digits): double
 * hashing of the top 17 bits of FNV-1a over the id and over the id
 * reversed, the second made odd. */
export function positions(traceId) {
  const reversed = traceId.split("").reverse().join("");
  const a = fnv1a32(traceId) >>> 15;
  const b = (fnv1a32(reversed) >>> 15) | 1;
  const out = [];
  for (let i = 0; i < FILTER_HASHES; i++) out.push((a + i * b) % FILTER_BITS);
  return out;
}

/** A W3C trace id: 32 lowercase hex digits, not all zero. */
export function validTraceId(id) {
  return typeof id === "string" && /^[0-9a-f]{32}$/.test(id) && !/^0+$/.test(id);
}

/** One window's filter. */
export class TraceFilter {
  constructor(start) {
    this.start = start;
    this.bits = new Uint8Array(FILTER_BITS / 8);
    this.n = 0;
    this.saturated = false;
  }

  /** Add a trace id; past the capacity, only mark the filter saturated. */
  add(traceId) {
    if (this.n >= FILTER_CAPACITY) {
      this.saturated = true;
      return;
    }
    for (const p of positions(traceId)) this.bits[p >> 3] |= 1 << (p & 7);
    this.n += 1;
  }

  /** Might `traceId` be in the filter? False means it surely is not. */
  has(traceId) {
    return positions(traceId).every((p) => (this.bits[p >> 3] & (1 << (p & 7))) !== 0);
  }

  /** The properties of its `$trace_filter` event. */
  props() {
    return {
      $window_s: FILTER_WINDOW_MS / 1000,
      $filter: FILTER_ALG,
      bits: Buffer.from(this.bits).toString("base64"),
      n: this.n,
      saturated: this.saturated,
    };
  }
}

/** The filters of one process, by window start. */
export class TraceFilters {
  constructor() {
    /** @type {Map<number, TraceFilter>} */
    this.open = new Map();
  }

  /** Note that a request with `traceId` was received at `now` (ms). Only
   * valid trace ids count; anything else is ignored. */
  note(traceId, now) {
    if (!validTraceId(traceId)) return;
    const start = now - (now % FILTER_WINDOW_MS);
    let f = this.open.get(start);
    if (!f) {
      // Never a filter that misses an id it should hold: past the bound,
      // the oldest window goes whole (no filter reads "unknown").
      if (this.open.size >= MAX_OPEN) {
        const oldest = Math.min(...this.open.keys());
        this.open.delete(oldest);
      }
      f = new TraceFilter(start);
      this.open.set(start, f);
    }
    f.add(traceId);
  }

  /** Take the filters of closed windows (all of them when `all`). */
  drain(now, all) {
    const out = [];
    for (const [start, f] of this.open) {
      if (!all && start + FILTER_WINDOW_MS > now) continue;
      this.open.delete(start);
      out.push(f);
    }
    return out;
  }
}
