/**
 * What is taken out of a recorder event before it is buffered (D-289).
 *
 * rrweb masks the texts and the values typed, and has no option for the
 * attributes: `title`, `alt` or a link's address would be recorded as they
 * are. They are rewritten here, in the full snapshots and in the changes,
 * so nothing unmasked waits in memory or leaves the page. What draws the
 * page stays: classes, styles, sizes, the addresses of images and
 * stylesheets.
 *
 * One pass over the attributes of the elements just serialized; the page
 * itself is asked only about an element that has something to mask.
 *
 * No DOM of its own here, so it is tested under Node.
 */
import { pageAddress } from "./route";

/** The part of an element this module reads (a DOM `Element` fits). */
export interface El {
  tagName: string;
  closest(selector: string): unknown;
  getAttribute(name: string): string | null;
}

type Attrs = Record<string, unknown>;

/** A serialized node. */
interface SNode {
  id?: number;
  tagName?: string;
  attributes?: Attrs;
  childNodes?: SNode[];
}

/** The fields of an rrweb event read here, whatever its type. */
export interface RecEvent {
  type: number;
  timestamp: number;
  data?: unknown;
}
interface Data {
  /** Meta: the page's address. */
  href?: unknown;
  source?: number;
  /** Full snapshot: the document. */
  node?: SNode;
  /** Changes: the nodes added, and the attributes set. */
  adds?: { node: SNode }[];
  attributes?: { id: number; attributes: Attrs }[];
  /** Input: the field's value. */
  text?: unknown;
}

/** Did the app mark this part as safe to show? */
function shown(el: El | null | undefined): boolean {
  return !!el?.closest("[data-openlens-unmask]") && !el.closest("[data-openlens-mask]");
}

const stars = (text: string) => text.replace(/\S/g, "*");

/** `text` as it is where the app says it is safe to show, else masked. */
export function mask(text: string, el: El | null | undefined): string {
  return shown(el) ? text : stars(text);
}

/** Attributes a person reads or hears: texts like the others. */
const TEXTS = new Set([
  "title",
  "alt",
  "placeholder",
  "label",
  "summary",
  "abbr",
  "content",
  "download",
  "aria-label",
  "aria-description",
  "aria-placeholder",
  "aria-roledescription",
  "aria-valuetext",
]);
/** Addresses that draw nothing. */
const ADDRESSES = new Set(["action", "formaction", "cite", "ping"]);
/** The app's own attributes: they may hold anything. */
const OWN = /^(data-|x-|wire:)/;
/** What a style can select in them (`data-state="open"`): one short word. */
const WORD = /^(?!.*\d{7})[\w.:%-]{0,40}$/;

/** Rewrite the attributes `a` of one element: `tag` in lowercase, `find`
 * gives the element itself, `here` is the page's address when it has a
 * query string. */
function attributes(a: Attrs, tag: string, find: () => El | null | undefined, here: string): void {
  // An attribute of the element, which a change may not list.
  const of = (name: string) => String(a[name] ?? find()?.getAttribute(name) ?? "").toLowerCase();
  for (const name of Object.keys(a)) {
    const v = a[name];
    // Removed (null), a style's changes, or rrweb's own numbers.
    if (typeof v !== "string" || !v) continue;
    if (name === "srcdoc") {
      // A page in an attribute. Its frame is recorded like any other.
      delete a[name];
    } else if (name === "value") {
      // rrweb masks what is typed, not what a hidden field, a choice or a
      // button holds. A gauge needs its value to be drawn.
      if (tag === "input" && /^(submit|button|reset)$/.test(of("type"))) a[name] = mask(v, find());
      else if (!/^(progress|meter|li)$/.test(tag)) a[name] = stars(v);
    } else if (TEXTS.has(name)) {
      a[name] = mask(v, find());
    } else if (ADDRESSES.has(name)) {
      a[name] = "#";
    } else if (/^(xlink:)?href$/.test(name) && (tag === "a" || tag === "area" || (tag === "link" && !/style|preload/.test(of("rel"))))) {
      a[name] = "#";
    } else if (name === "rr_src") {
      // Another site's frame: which one, not its parameters.
      a[name] = pageAddress(v);
    } else if (name !== "data-feature" && OWN.test(name) && !WORD.test(v)) {
      a[name] = mask(v, find());
    } else if (here && v.startsWith(here)) {
      // `#gradient`, which rrweb completes with the page's address.
      a[name] = v.slice(here.length);
    }
  }
}

/** Rewrite `e` in place. `find` gives the element of an rrweb id; `href`
 * is the address of the page. */
export function scrub(e: RecEvent, find: (id: number) => El | null | undefined, href: string): void {
  const d = e.data as Data | undefined;
  if (!d) return;
  const page = href.split("#")[0] ?? "";
  const here = page.includes("?") ? page : "";
  const nodes = (root: SNode) => {
    const todo = [root];
    for (let n = todo.pop(); n; n = todo.pop()) {
      const { id = -1, tagName } = n;
      if (n.attributes && tagName) attributes(n.attributes, tagName.toLowerCase(), () => find(id), here);
      for (const c of n.childNodes ?? []) todo.push(c);
    }
  };
  if (e.type === 4) {
    if (typeof d.href === "string") d.href = pageAddress(d.href);
  } else if (e.type === 2) {
    if (d.node) nodes(d.node);
  } else if (e.type === 3 && d.source === 0) {
    for (const x of d.adds ?? []) nodes(x.node);
    for (const x of d.attributes ?? []) attributes(x.attributes, find(x.id)?.tagName.toLowerCase() ?? "", () => find(x.id), here);
  } else if (e.type === 3 && d.source === 5) {
    // rrweb leaves the value of a checkbox or a radio button as it is.
    if (typeof d.text === "string") d.text = stars(d.text);
  }
}
