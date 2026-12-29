/**
 * What the dashboard player decides without the page: whose key it is, and
 * where a recording shows a page.
 *
 * No DOM here, so it is tested under Node.
 */
import type { Ev } from "./gaps";
import { routeOf } from "./route";

/** The part of a focused element [`takesKey`] reads. */
export interface Focused {
  tagName?: string;
  type?: string;
  isContentEditable?: boolean;
}

/** Does the focused element use this key itself (typing, choosing, a
 * button pressed with Space)? The player then leaves it alone. The seek
 * bar is the player's own. */
export function takesKey(t: Focused, key: string): boolean {
  if (t.tagName === "INPUT") return t.type !== "range";
  if (t.tagName === "BUTTON" || t.tagName === "SUMMARY") return key === " ";
  return t.tagName === "TEXTAREA" || t.tagName === "SELECT" || !!t.isContentEditable;
}

/** Does this key work only while the focus is in the player? One that types
 * a character does (WCAG 2.1.4): somebody who speaks to their computer
 * sends letters to the page. Space and the arrows work on the whole page. */
export function needsFocus(key: string): boolean {
  return key.length === 1 && key !== " ";
}

/** Time a page gets to draw itself before its picture is taken, ms. */
const SETTLE_MS = 800;

/** The address of the page shown from this event on, when it says so: a
 * full snapshot's (rrweb's Meta event), or a route the recorder saw change
 * (its `page` event, since 0.19.1). */
function address(e: Ev): string | undefined {
  const d = e.data as { href?: unknown; tag?: unknown; payload?: { href?: unknown } } | undefined;
  const href = e.type === 4 ? d?.href : e.type === 5 && d?.tag === "page" ? d.payload?.href : undefined;
  return typeof href === "string" ? href : undefined;
}

/** When a recording shows the page `path`, in ms from its first event:
 * the first visit long enough for the page to draw itself, else the
 * longest one. Undefined when it shows it nowhere. */
export function pictureOf(events: readonly Ev[], path: string): number | undefined {
  const pages = events.flatMap((e) => {
    const href = address(e);
    return href === undefined ? [] : [{ t: e.timestamp, here: routeOf(href) === path }];
  });
  let best: { t: number; stay: number } | undefined;
  for (const [i, p] of pages.entries()) {
    if (!p.here) continue;
    // The last page is shown until the recording ends.
    const next = pages[i + 1];
    const stay = next ? Math.min(SETTLE_MS, Math.max(0, next.t - p.t - 1)) : SETTLE_MS;
    if (!best || stay > best.stay) best = { t: p.t, stay };
  }
  return best && Math.max(0, best.t + best.stay - (events[0]?.timestamp ?? 0));
}

/** An element as a recording holds it. */
interface Drawn {
  attributes?: Record<string, unknown> | null;
  childNodes?: unknown;
}

/** Attributes with no use in a picture: the page inside a frame is recorded
 * apart, and a header is for a page that runs. */
const UNUSED = new Set(["srcdoc", "http-equiv"]);

function trim(attributes: unknown): void {
  if (typeof attributes !== "object" || attributes === null) return;
  const a = attributes as Record<string, unknown>;
  for (const name of Object.keys(a)) {
    const n = name.toLowerCase();
    const sheet = n === "rel" && /^\s*(alternate\s+)?stylesheet\s*$/i.test(String(a[name]));
    if (UNUSED.has(n) || (n === "rel" && !sheet)) delete a[name];
  }
}

/** Keep of each recorded page what draws it: of its links, the style
 * sheets. Changes `events` in place. */
export function keepDrawn(events: readonly Ev[]): void {
  for (const e of events) {
    const d = e?.data as { node?: unknown; adds?: unknown; attributes?: unknown } | null | undefined;
    if (!d || (e.type !== 2 && e.type !== 3)) continue;
    const todo: unknown[] = [d.node];
    if (Array.isArray(d.adds)) for (const x of d.adds) todo.push((x as { node?: unknown } | null)?.node);
    if (Array.isArray(d.attributes)) for (const x of d.attributes) trim((x as { attributes?: unknown } | null)?.attributes);
    // A list, not a recursion: a page can be nested very deep.
    while (todo.length) {
      const n = todo.pop() as Drawn | null | undefined;
      if (typeof n !== "object" || n === null) continue;
      trim(n.attributes);
      if (Array.isArray(n.childNodes)) for (const c of n.childNodes) todo.push(c);
    }
  }
}
