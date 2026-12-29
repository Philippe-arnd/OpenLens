/**
 * What is taken out of a recorder event before it is buffered (D-289).
 *
 * rrweb masks the texts and the values typed, and has no option for the
 * attributes: `title`, `alt` or a link's address would be recorded as they
 * are. They are rewritten here, in the full snapshots and in the changes,
 * so nothing unmasked waits in memory or leaves the page. What draws the
 * page stays, and is named below; any other attribute is masked unless it
 * holds one short word. So are the texts rrweb misses in the changes,
 * those directly under a shadow root.
 *
 * One pass over the attributes of the elements just serialized; the page
 * itself is asked only about an element that has something to mask.
 *
 * No DOM of its own here, so it is tested under Node.
 */
import { pageAddress } from "./route";

/** The part of an element this module reads (a DOM `Element` fits; a text
 * node has neither `closest` nor attributes). */
export interface El {
  tagName: string;
  closest(selector: string): unknown;
  getAttribute(name: string): string | null;
  parentElement?: unknown;
  ownerSVGElement?: unknown;
  getRootNode?(): unknown;
}

type Attrs = Record<string, unknown>;
type Find = () => El | null | undefined;

/** A serialized node. */
interface SNode {
  type?: number;
  id?: number;
  tagName?: string;
  isSVG?: boolean;
  attributes?: Attrs;
  childNodes?: SNode[];
  textContent?: unknown;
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
  /** Changes: the nodes added, the attributes and the texts set. */
  adds?: { node: SNode }[];
  attributes?: { id: number; attributes: Attrs }[];
  texts?: { id: number; value: unknown }[];
  /** Input: the field's value. */
  text?: unknown;
}

/** What the app keeps out of the recordings. */
export const BLOCKED = "[data-openlens-block],[data-openlens-ignore]";

/** The element whose shadow root holds `n`, if any. */
const host = (n: El | null | undefined) => (n?.getRootNode?.() as { host?: El } | undefined)?.host;

/** Is `el` in a part marked with `selector`? `closest` stops at the edge of
 * a shadow root: this goes on from the element that holds it. */
function inside(el: El | null | undefined, selector: string): boolean {
  for (; el; el = host(el)) if (el.closest(selector)) return true;
  return false;
}

/** Did the app mark this part as safe to show? */
function shown(el: El | null | undefined): boolean {
  return !!el?.closest("[data-openlens-unmask]") && !inside(el, "[data-openlens-mask]");
}

const stars = (text: string) => text.replace(/\S/g, "*");

/** `text` as it is where the app says it is safe to show, else masked. */
export function mask(text: string, el: El | null | undefined): string {
  return shown(el) ? text : stars(text);
}

const names = (list: string) => new Set(list.split(/\s+/));

/** Attributes a person reads or hears: texts like the others, even when
 * they hold one word. */
const TEXTS = names(
  `title xlink:title alt placeholder label summary abbr content download datetime
  aria-label aria-description aria-placeholder aria-roledescription aria-valuetext
  aria-braillelabel aria-brailleroledescription`,
);
/** Addresses that draw nothing. */
const ADDRESSES = names("action formaction cite ping");

// What stays whatever it holds. On any element: how styles and the session
// digest find it.
const ANY = names("class id style slot part exportparts role data-feature");
/** On the elements of HTML and SVG. A custom element (`<user-card>`) gives
 * these names its own meaning. */
const HTML = names(
  `name type for rel media sizes src srcset imagesrcset imagesizes poster background
  integrity sandbox width height size face _cssText`,
);
/** On the elements of a drawing: shapes, paint, text layout, animations and
 * filters. */
const SVG = names(
  `d points x y x1 y1 x2 y2 cx cy r rx ry fx fy fr dx dy z offset path pathLength textLength startOffset
  rotate scale order radius transform transform-origin gradientTransform patternTransform viewBox
  preserveAspectRatio refX refY markerWidth markerHeight orient
  fill stroke color stop-color flood-color lighting-color opacity fill-opacity stroke-opacity stop-opacity
  flood-opacity stroke-width stroke-dasharray stroke-dashoffset stroke-miterlimit paint-order
  filter mask clip clip-path marker marker-start marker-mid marker-end enable-background
  font font-family font-size kerning letter-spacing word-spacing baseline-shift text-decoration
  values from to by begin end dur keyTimes keySplines keyPoints
  stdDeviation baseFrequency kernelMatrix kernelUnitLength tableValues seed bias divisor k1 k2 k3 k4
  slope intercept amplitude exponent specularExponent specularConstant diffuseConstant surfaceScale
  azimuth elevation limitingConeAngle pointsAtX pointsAtY pointsAtZ
  requiredExtensions systemLanguage`,
);
/** Anything else stays when it is what a style can select
 * (`data-state="open"`): one short word, with 6 digits at most. */
const WORD = /^(?=#?[\w.:%-]{0,40}$)(?!(?:\D*\d){7})/;

/** Does this attribute stay whatever it holds? */
function stays(name: string, tag: string, svg: boolean): boolean {
  return (HTML.has(name) && !tag.includes("-")) || (svg && SVG.has(name)) || /^(rr_|xmlns)/.test(name);
}

/** Rewrite the attributes `a` of one element: `tag` in lowercase, `svg` in
 * a drawing, `find` gives the element itself, `cut` takes the page's query
 * string out of an address. */
function attributes(a: Attrs, tag: string, svg: boolean, find: Find, cut: (v: string) => string): void {
  // An attribute of the element, which a change may not list.
  const of = (name: string) => String(a[name] ?? find()?.getAttribute(name) ?? "").toLowerCase();
  const gauge = /^(progress|meter|li)$/.test(tag);
  for (const name of Object.keys(a)) {
    const v = a[name];
    // Removed (null), a style's changes, or rrweb's own numbers.
    if (typeof v !== "string" || !v) continue;
    // A gauge needs its numbers to be drawn.
    if (gauge && /^(value|min|max|low|high|optimum)$/.test(name)) continue;
    if (ANY.has(name)) {
      a[name] = cut(v);
    } else if (name === "srcdoc" || (tag === "object" && name === "data") || (tag === "embed" && name === "src")) {
      // A page or a document in the page. A frame is recorded like any other.
      delete a[name];
    } else if (name === "value") {
      // rrweb masks what is typed, not what a hidden field, a choice or a
      // button holds.
      a[name] = tag === "input" && /^(submit|button|reset)$/.test(of("type")) ? mask(v, find()) : stars(v);
    } else if (ADDRESSES.has(name)) {
      a[name] = "#";
    } else if (name === "rr_src" || (tag === "base" && name === "href")) {
      // Another site's frame: which one, not its parameters.
      a[name] = pageAddress(v);
    } else if (/^(xlink:)?href$/.test(name)) {
      // A stylesheet, or a part of a drawing (`#gradient`, an icon).
      const draws = svg ? tag !== "a" : tag === "link" && /style|preload/.test(of("rel"));
      a[name] = draws ? cut(v) : "#";
    } else if (stays(name, tag, svg)) {
      a[name] = cut(v);
    } else if (TEXTS.has(name) || !WORD.test(v)) {
      a[name] = mask(v, find());
    }
  }
}

/** Takes the query string of the page at `href` out of the addresses rrweb
 * completed with it: `#gradient` becomes the page's address and `#gradient`,
 * and in a style `img.png` goes after the last `/`, even one of the query. */
function cutter(href: string): (v: string) => string {
  const page = href.split("#")[0] ?? "";
  const query = page.indexOf("?") + 1;
  if (!query) return (v) => v;
  const start = page.slice(0, query);
  const folder = page.slice(0, start.lastIndexOf("/") + 1);
  return (v) => {
    if (!v.includes(start)) return v;
    v = v.split(`${page}#`).join("#");
    for (let i = page.lastIndexOf("/"); i >= query; i = page.lastIndexOf("/", i - 1)) v = v.split(page.slice(0, i + 1)).join(folder);
    return v.split(page).join("");
  };
}

/** Rewrite `e` in place. `find` gives the node of an rrweb id; `href` is
 * the address of the page. */
export function scrub(e: RecEvent, find: (id: number) => El | null | undefined, href: string): void {
  const d = e.data as Data | undefined;
  if (!d) return;
  const cut = cutter(href);
  const nodes = (root: SNode) => {
    const todo = [root];
    for (let n = todo.pop(); n; n = todo.pop()) {
      const { id = -1, tagName } = n;
      if (n.attributes && tagName) attributes(n.attributes, tagName.toLowerCase(), !!n.isSVG, () => find(id), cut);
      if (typeof n.textContent === "string") n.textContent = cut(n.textContent);
      for (const c of n.childNodes ?? []) todo.push(c);
    }
  };
  if (e.type === 4) {
    if (typeof d.href === "string") d.href = pageAddress(d.href);
  } else if (e.type === 2) {
    if (d.node) nodes(d.node);
  } else if (e.type === 3 && d.source === 0) {
    // rrweb leaves out what changes in a blocked part (it keeps its empty
    // box), not in a shadow root that such a part holds.
    const recorded = (id: number | undefined) => !inside(host(find(id ?? -1)), BLOCKED);
    // And it masks a text by the element around it: directly under a shadow
    // root there is none.
    const text = (v: unknown, id: number | undefined) =>
      typeof v !== "string" ? v : find(id ?? -1)?.parentElement ? cut(v) : stars(v);
    d.adds = d.adds?.filter((x) => recorded(x.node.id));
    d.attributes = d.attributes?.filter((x) => recorded(x.id));
    d.texts = d.texts?.filter((x) => recorded(x.id));
    for (const { node } of d.adds ?? []) {
      nodes(node);
      if (node.type === 3) node.textContent = text(node.textContent, node.id);
    }
    for (const x of d.attributes ?? []) {
      const el = find(x.id);
      const tag = el?.tagName.toLowerCase() ?? "";
      attributes(x.attributes, tag, tag === "svg" || !!el?.ownerSVGElement, () => el, cut);
    }
    for (const x of d.texts ?? []) x.value = text(x.value, x.id);
  } else if (e.type === 3 && d.source === 5) {
    // rrweb leaves the value of a checkbox or a radio button as it is.
    if (typeof d.text === "string") d.text = stars(d.text);
  }
}
