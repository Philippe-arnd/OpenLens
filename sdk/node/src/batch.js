// Events as the server reads them, written when they are captured. One value
// that it cannot store costs its property, never the events sent with it.

/** Most events and bytes in one request: the server takes 1,000 and 1 MiB. */
export const MAX_BATCH = 500;
export const MAX_BODY = 900_000;
/** Deepest value the server stores, as `depthOf` counts. */
const MAX_DEPTH = 10;
/** Most bytes the server stores of one event's properties. */
const MAX_PROPERTIES = 64 * 1024;
/** Properties it stores apart: they do not count in that size. */
const APART = new Set(["$current_url", "$pathname", "$feature", "$role", "$account", "$plan", "$environment", "$release", "$flags"]);
/** Events whose long texts it cuts itself. */
const CUT = new Set(["$feedback", "$mood", "$mood_shown", "$ai_outcome", "$search", "invite_sent", "invite_accepted"]);

/**
 * One event as JSON. A property that cannot be written (a circular
 * reference, a `toJSON` that throws, lists too deep) is taken out of `ev`
 * and reported to `onError`; a BigInt is written as a number, or as text
 * when a number would round it. `undefined`, and a report, for an event that
 * the server would refuse for its size.
 */
export function encodeEvent(ev, onError) {
  const line = write(ev, onError);
  if (Buffer.byteLength(line) <= MAX_PROPERTIES || CUT.has(ev.event) || sizeOf(ev.properties) <= MAX_PROPERTIES) return line;
  onError(new Error(`OpenLens: event "${ev.event}" dropped: its properties pass 64 KB`));
  return undefined;
}

function write(ev, onError) {
  try {
    const json = JSON.stringify(ev);
    // The properties are two levels down.
    if (depthOf(json) <= MAX_DEPTH + 2) return wellFormed(json);
  } catch {
    // one property at a time, below
  }
  const kept = {};
  for (const [key, value] of Object.entries(ev.properties)) {
    try {
      const json = JSON.stringify(value, plain);
      if (json === undefined) continue; // a function: JSON has no such value
      if (depthOf(json) > MAX_DEPTH) throw new Error("too deep");
      kept[key] = JSON.parse(json);
    } catch {
      onError(new Error(`OpenLens: property "${key}" of "${ev.event}" left out: it cannot be written as JSON, or nests too deep`));
    }
  }
  ev.properties = kept;
  return wellFormed(JSON.stringify(ev));
}

/** The bytes of the properties that the server counts. */
function sizeOf(properties) {
  const apart = ([key, value]) => APART.has(key) && ["string", "number", "boolean"].includes(typeof value);
  return Buffer.byteLength(wellFormed(JSON.stringify(Object.fromEntries(Object.entries(properties).filter((p) => !apart(p))))));
}

function plain(_key, value) {
  if (typeof value !== "bigint") return value;
  return Number.isSafeInteger(Number(value)) ? Number(value) : String(value);
}

/** Half of a character (a text cut in the middle of an emoji) is written
 * `\ud83d`, which the server's parser refuses with the whole body. */
function wellFormed(json) {
  if (!json.includes("\\ud")) return json;
  // Escapes are read one by one, so that `\\ud83d`, a backslash and a word, stays.
  return json.replace(/\\(?:ud[89a-f][0-9a-f]{2}|[^])/g, (m) => (m.length > 2 ? "\ufffd" : m));
}

/** How deep a JSON text nests, as the server counts: 1 for a text or a
 * number, and 1 more for each list or object around it. */
function depthOf(json) {
  let depth = 1;
  let most = 1;
  let quoted = false;
  for (let i = 0; i < json.length; i++) {
    const c = json[i];
    if (c === '"') quoted = !quoted;
    else if (quoted) {
      if (c === "\\") i++;
    } else if (c === "{" || c === "[") {
      depth++;
      // An empty one holds nothing deeper.
      if (json[i + 1] !== "}" && json[i + 1] !== "]") most = Math.max(most, depth);
    } else if (c === "}" || c === "]") depth--;
  }
  return most;
}
