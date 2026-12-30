/**
 * What is taken out of a recorder event before it is buffered (D-289).
 *
 * rrweb masks the texts and the values typed, and has no option for the
 * attributes: `title`, `alt` or a link's address would be recorded as they
 * are. They are rewritten here, in the full snapshots and in the changes,
 * so nothing unmasked waits in memory or leaves the page. What draws the
 * page stays, and is named below, its addresses down to their host and path
 * (D-298); any other attribute is masked unless it
 * holds one short word. So are the texts rrweb misses in the changes,
 * those directly under a shadow root.
 *
 * One pass over the attributes of the elements just serialized; the page
 * itself is asked only about an element that has something to mask.
 *
 * No DOM of its own here, so it is tested under Node.
 */
import { fromHost, pageAddress } from "./route";

/** The part of an element this module reads (a DOM `Element` fits; a text
 * node or a document has neither `closest` nor attributes). */
export interface El {
  tagName: string;
  closest(selector: string): unknown;
  getAttribute(name: string): string | null;
  parentElement?: unknown;
  ownerSVGElement?: unknown;
  getRootNode?(): unknown;
  ownerDocument?: unknown;
}

/** What is read of a document, or of a shadow root for `host`. */
interface Root {
  URL?: string;
  baseURI?: string;
  host?: El;
  defaultView?: { frameElement?: El | null } | null;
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

/** The sources of the changes a script makes to a stylesheet: its rules, one
 * property of a rule, the sheets of a document or a shadow root. */
const STYLES = [8, 13, 15];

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
  /** Changes of a stylesheet: the element that holds it, if one does. */
  id?: number;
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

/** The element whose shadow root or frame holds `n`, if any. The frame the
 * recorded page itself is in belongs to another page. */
function host(n: El | null | undefined): El | null | undefined {
  const root = n?.getRootNode?.() as Root | undefined;
  const view = root?.defaultView;
  return root?.host ?? (view === (globalThis as unknown) ? undefined : view?.frameElement);
}

/** Is `el` in a part marked with `selector`? `closest` stops at the edge of
 * a shadow root or of a frame: this goes on from the element that holds it. */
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

/** An address, in quotes or not, down to what finds the picture: its host
 * and its path (D-298), and after `#` one short word (a part of a drawing) or
 * a time. The replay page loads nothing from another site: the drawing does
 * not need the rest. A `data:` address is the picture itself, and `#gradient`
 * alone is a part of the page. */
const bare = (address: string) =>
  /^["']?\s*data:/i.test(address)
    ? address
    : fromHost(address)
        .replace(/\?[^#]*?(?=["']?$|#)/, "")
        .replace(/([^\s"'])(#[^]*?)(?=["']?$)/, (all, before: string, part: string) => (WORD.test(part) || /^#t=[\d.,:]{0,20}$/.test(part) ? all : before));

/** The same for the addresses of a `srcset`, each up to a space or to the
 * comma that ends it. */
const bareSet = (set: string) => set.replace(/\S+?(?=,?(?:\s|$))/g, bare);

const QUOTED = `"[^"\\\\\n]*(?:\\\\[^][^"\\\\\n]*)*"?|'[^'\\\\\n]*(?:\\\\[^][^'\\\\\n]*)*'?`;
/** Where a style holds an address: `url(…)`, `@import "…"`. */
const URLS = new RegExp(`(url\\(\\s*|@import\\s*(?=["']))(${QUOTED}|(?:\\\\[^]|[^\\s"')\\\\])+)`, "gi");
const PARTS = new RegExp(`${QUOTED}|\\\\[^]|[()]`, "g");

/** The same for the addresses in quotes of each `image-set("a.png" 1x, …)`,
 * up to the parenthesis that ends it. */
function bareSets(css: string): string {
  let depth = 0;
  const cut = (part: string) => {
    if (depth && part === "(") depth++;
    else if (depth && part === ")") depth--;
    else if (depth && /^["']/.test(part)) return bare(part);
    return part;
  };
  return css
    .split(/(image-set\()/i)
    .map((s, i) => {
      if (i % 2) depth++;
      return i % 2 || !depth ? s : s.replace(PARTS, cut);
    })
    .join("");
}

/** Where an address may hold more than its host and its path. */
const MORE = /[?#@]/;

/** The same for the addresses in a style, or in the paint of a drawing. */
const bareStyle = (css: string) => (MORE.test(css) ? bareSets(css).replace(URLS, (_, at: string, address: string) => at + bare(address)) : css);

/** The same for what an animation goes through, between `;`. */
const bareSteps = (steps: string) => bareStyle(steps).replace(/[^;]+/g, (step) => (/url\(|image-set\(/i.test(step) ? step.replace(/\?[^#]*/g, "") : bare(step)));

/** An address and its query string, or who signs in to it, in any text. */
const QUERY = /\?[^\s"'?!)]|\/\/[^\s/]*@/;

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
  // A preload may be of anything (`as="fetch"`): only a style draws.
  const rel = (r: RegExp) => r.test(of("rel"));
  const sheet = () => tag === "style" || (tag === "link" && (rel(/style/) || (rel(/preload/) && of("as") === "style")));
  for (const name of Object.keys(a)) {
    const v = a[name];
    // The properties a script changed in a style.
    if (name === "style" && v && typeof v === "object") restyle(v, cut);
    // Removed (null), or rrweb's own numbers.
    if (typeof v !== "string" || !v) continue;
    // A gauge needs its numbers to be drawn.
    if (gauge && /^(value|min|max|low|high|optimum)$/.test(name)) continue;
    if (ANY.has(name)) {
      a[name] = name === "style" ? bareStyle(cut(v)) : cut(v);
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
      a[name] = (svg ? tag !== "a" : sheet()) ? bare(cut(v)) : "#";
    } else if (stays(name, tag, svg) || (name === "title" && sheet()) || (tag === "meta" && name === "content" && of("name") === "color-scheme")) {
      // The last two say which stylesheets apply together, and light or
      // dark: not texts.
      const to = /^(src|poster|background)$/.test(name) ? bare : /srcset$/.test(name) ? bareSet : /^(values|from|to|by)$/.test(name) ? bareSteps : bareStyle;
      a[name] = to(cut(v));
    } else if (TEXTS.has(name) || !WORD.test(v)) {
      a[name] = QUERY.test(v) ? stars(v) : mask(v, find());
    }
  }
}

/** Every text of a change of style: rules, properties, whole sheets. */
function restyle(change: object, cut: (v: string) => string): void {
  const all = change as Record<string, unknown>;
  for (const k of Object.keys(all)) {
    const v = all[k];
    if (typeof v === "string") all[k] = bareStyle(cut(v));
    else if (v && typeof v === "object") restyle(v, cut);
  }
}

/** Puts back the addresses rrweb completed with that of the page at `href`,
 * without its query string: `#gradient` becomes the page's address and
 * `#gradient`, and in a style `img.png` goes after the last `/`, even one of
 * the query. */
function cutter(href: string): (v: string) => string {
  const page = href.split("#")[0] ?? "";
  const query = page.indexOf("?") + 1;
  const start = query ? page.slice(0, query) : `${page}#`;
  const folder = page.slice(0, start.lastIndexOf("/") + 1);
  return (v) => {
    if (!v.includes(start)) return v;
    v = v.split(`${page}#`).join("#");
    if (!query) return v;
    for (let i = page.lastIndexOf("/"); i >= query; i = page.lastIndexOf("/", i - 1)) v = v.split(page.slice(0, i + 1)).join(folder);
    return v.split(page).join("");
  };
}

/** Rewrite `e` in place. `find` gives the node of an rrweb id; `href` is
 * the address of the page. */
export function scrub(e: RecEvent, find: (id: number) => El | null | undefined, href: string): void {
  const d = e.data as Data | undefined;
  if (!d) return;
  // One per document: a frame has its own address, and an empty one that of
  // the page around it as its base.
  const cuts = new Map<unknown, (v: string) => string>();
  const cutOf = (id: number | undefined) => {
    const n = find(id ?? -1);
    const doc = (n?.ownerDocument ?? n) as Root | null | undefined;
    let cut = cuts.get(doc);
    if (!cut) {
      const all = [...new Set([href, doc?.URL ?? href, doc?.baseURI ?? href])].map(cutter);
      cut = all.length > 1 ? (v) => all.reduce((s, f) => f(s), v) : all[0]!;
      cuts.set(doc, cut);
    }
    return cut;
  };
  const nodes = (root: SNode) => {
    // The frames of a document are not in its tree: each is added apart.
    const cut = cutOf(root.id);
    const todo = [root];
    for (let n = todo.pop(); n; n = todo.pop()) {
      const { id = -1, tagName } = n;
      if (n.attributes && tagName) attributes(n.attributes, tagName.toLowerCase(), !!n.isSVG, () => find(id), cut);
      if (typeof n.textContent === "string") n.textContent = bareStyle(cut(n.textContent));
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
      typeof v !== "string" ? v : find(id ?? -1)?.parentElement ? bareStyle(cutOf(id)(v)) : stars(v);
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
      attributes(x.attributes, tag, tag === "svg" || !!el?.ownerSVGElement, () => el, cutOf(x.id));
    }
    for (const x of d.texts ?? []) x.value = text(x.value, x.id);
  } else if (e.type === 3 && STYLES.includes(d.source ?? -1)) {
    restyle(d, cutOf(d.id));
  } else if (e.type === 3 && d.source === 5) {
    // rrweb leaves the value of a checkbox or a radio button as it is.
    if (typeof d.text === "string") d.text = stars(d.text);
  }
}
