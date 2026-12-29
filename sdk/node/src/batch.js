// Events as the server reads them. One value that JSON cannot hold costs
// its property, never the events sent with it.

/** Most events and bytes in one request: the server takes 1,000 and 1 MiB. */
export const MAX_BATCH = 500;
export const MAX_BODY = 900_000;
/** Deepest lists and objects sent: the server refuses a whole body past 128. */
const MAX_DEPTH = 100;

/**
 * One event as JSON. A property that cannot be written (a circular
 * reference, a `toJSON` that throws, lists too deep) is taken out of `ev`
 * and reported to `onError`; a BigInt is written as a number, or as text
 * when a number would round it.
 */
export function encodeEvent(ev, onError) {
  try {
    const json = JSON.stringify(ev);
    if (depthOf(json) <= MAX_DEPTH) return wellFormed(json);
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
      onError(new Error(`OpenLens: property "${key}" of "${ev.event}" left out: it cannot be written as JSON`));
    }
  }
  ev.properties = kept;
  return wellFormed(JSON.stringify(ev));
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
  return json.replace(/\\(?:ud[89a-f][0-9a-f]{2}|[^])/g, (m) => (m.length > 2 ? "\\ufffd" : m));
}

/** How deep the lists and objects of a JSON text go. */
function depthOf(json) {
  let depth = 0;
  let most = 0;
  let quoted = false;
  for (let i = 0; i < json.length; i++) {
    const c = json[i];
    if (c === '"') quoted = !quoted;
    else if (quoted) {
      if (c === "\\") i++;
    } else if (c === "{" || c === "[") most = Math.max(most, ++depth);
    else if (c === "}" || c === "]") depth--;
  }
  return most;
}
