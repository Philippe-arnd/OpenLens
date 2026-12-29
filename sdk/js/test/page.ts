// A small fake page for the tests of the SDK's core (`src/index.ts`), under
// `node --test`: the browser globals it reads, elements that answer the few
// selectors it asks, and what it sent. Each `open` runs a fresh copy of the
// SDK (`scripts/test.mjs` bundles it as `sdk.mjs`), as a page load does;
// the storage outlives it when it is passed on.

type Listener = { f: (e: never) => void; capture: boolean; once: boolean };
type Attrs = Record<string, string>;
export type Sdk = typeof import("../src/index");
export type Sent = { event: string; distinct_id: string; session_id?: string; uuid: string; properties: Record<string, unknown> };

class Target {
  listeners: Record<string, Listener[]> = {};
  addEventListener = (type: string, f: Listener["f"], o?: boolean | { capture?: boolean; once?: boolean }) => {
    const opts = typeof o === "object" ? o : { capture: o };
    (this.listeners[type] ??= []).push({ f, capture: !!opts.capture, once: !!opts.once });
  };
  hear(type: string, e: unknown, capture: boolean) {
    for (const l of [...(this.listeners[type] ?? [])]) {
      if (l.capture !== capture) continue;
      if (l.once) this.listeners[type] = this.listeners[type]!.filter((x) => x !== l);
      l.f.call(this as never, e as never);
    }
  }
}

export class FakeElement extends Target {
  parentNode: FakeElement | null = null;
  children: (FakeElement | string)[] = [];
  /** A field of a form named `id` hides the form's own `id`. */
  [key: string]: unknown;
  constructor(tag: string, readonly attrs: Attrs = {}) {
    super();
    this.tagName = tag.toUpperCase();
  }
  declare tagName: string;
  get id(): unknown {
    return this.attrs.id ?? "";
  }
  get parentElement() {
    return this.parentNode;
  }
  get textContent(): string {
    return this.children.map((c) => (typeof c === "string" ? c : c.textContent)).join(" ");
  }
  getAttribute = (n: string) => this.attrs[n] ?? null;
  hasAttribute = (n: string) => n in this.attrs;
  /** Lists of `tag`, `[name]` and `tag[name=value]`: all the SDK asks. */
  matches = (selector: string) =>
    selector.split(",").some((one) => {
      const m = /^([a-z]*)(?:\[([\w-]+)(?:="?([^\]"]*)"?)?\])?$/.exec(one.trim());
      if (!m) throw new Error(`selector not known to the fake page: ${one}`);
      const [, tag, name, value] = m;
      return (!tag || tag === this.tagName.toLowerCase()) && (!name || (name in this.attrs && (value === undefined || this.attrs[name] === value)));
    });
  querySelector = (selector: string): FakeElement | null => {
    for (const c of this.children) {
      if (typeof c === "string") continue;
      const hit = c.matches(selector) ? c : c.querySelector(selector);
      if (hit) return hit;
    }
    return null;
  };
}
class HTMLInputElement extends FakeElement {}
class HTMLTextAreaElement extends FakeElement {}
class HTMLSelectElement extends FakeElement {}
class HTMLFormElement extends FakeElement {}
class HTMLAnchorElement extends FakeElement {}
const CLASSES: Record<string, typeof FakeElement> = {
  input: HTMLInputElement,
  textarea: HTMLTextAreaElement,
  select: HTMLSelectElement,
  form: HTMLFormElement,
  a: HTMLAnchorElement,
};

/** An element with its attributes and children. */
export function el(tag: string, attrs: Attrs = {}, ...children: (FakeElement | string)[]): FakeElement {
  const e = new (CLASSES[tag] ?? FakeElement)(tag, attrs);
  e.children = children;
  for (const c of children) if (typeof c !== "string") c.parentNode = e;
  return e;
}

/** The `localStorage` of a browser: its keys are its own properties. */
export function storage(data: Attrs = {}): Attrs & Storage {
  const s = { ...data } as Attrs & Storage;
  const own = (name: string, value: unknown) => Object.defineProperty(s, name, { value, enumerable: false });
  own("getItem", (k: string) => (Object.keys(s).includes(k) ? s[k] : null));
  own("setItem", (k: string, v: string) => void (s[k] = String(v)));
  own("removeItem", (k: string) => void delete s[k]);
  return s;
}

export interface Options {
  url?: string;
  referrer?: string;
  /** What the browser keeps from one page load to the next. */
  kept?: Attrs & Storage;
  navigator?: Record<string, unknown>;
  /** The server's answer, by request; `/flags` and `/capture` say yes. */
  answer?: (url: string, body?: string) => Response | Promise<Response> | undefined;
}

let copies = 0;

/** The open channels of each browser, known by its storage. */
const browsers = new WeakMap<object, Set<Channel>>();

/** `BroadcastChannel`: the tabs of one browser hear each other, later. */
class Channel {
  onmessage: ((e: { data: unknown }) => void) | null = null;
  constructor(readonly name: string, readonly tabs: Set<Channel>) {
    tabs.add(this);
  }
  postMessage(data: unknown) {
    const copy = structuredClone(data);
    for (const t of this.tabs) if (t !== this && t.name === this.name) setImmediate(() => this.tabs.has(t) && t.onmessage?.({ data: copy }));
  }
  close() {
    this.tabs.delete(this);
  }
}

export interface Page {
  sdk: Sdk;
  kept: Attrs & Storage;
  /** Every request made, by the SDK and by the app. */
  requests: { url: string; body?: string; headers?: Headers }[];
  /** The addresses asked at `/flags`. */
  flags(): URL[];
  /** Every event that reached `/capture`, after a flush. */
  events(name?: string): Promise<Sent[]>;
  /** An event on `target`, heard as the browser would. */
  fire(type: string, target?: FakeElement, more?: Record<string, unknown>): void;
  root: FakeElement;
  window: Record<string, unknown>;
}

/** Let the answers arrive. */
export const settled = () => new Promise((r) => setImmediate(() => setImmediate(r)));

/** A page that has loaded the SDK and not called `init` yet. */
export async function open(o: Options = {}): Promise<Page> {
  const requests: Page["requests"] = [];
  const kept = o.kept ?? storage();
  if (!browsers.has(kept)) browsers.set(kept, new Set());
  const tabs = browsers.get(kept)!;
  const win = new Target();
  const doc = new Target();
  const root = Object.assign(el("html"), { scrollHeight: 600, clientHeight: 600, scrollTop: 0 });
  const location = new URL(o.url ?? "https://app.example.com/");
  const go = (_s: unknown, _t: string, url?: string) => {
    if (url) location.href = new URL(url, location.href).href;
  };
  const page: Record<string, unknown> = {
    addEventListener: win.addEventListener,
    location,
    history: { state: null, pushState: go, replaceState: go },
    navigator: { userAgent: "Mozilla/5.0", language: "en", onLine: true, ...o.navigator },
    screen: { width: 1280, height: 800 },
    innerWidth: 1000,
    innerHeight: 600,
    localStorage: kept,
    sessionStorage: storage(),
    fetch: async (input: unknown, init?: { body?: string; headers?: Headers }) => {
      const url = String((input as { url?: string }).url ?? input);
      requests.push({ url, body: init?.body, headers: init?.headers });
      return (await o.answer?.(url, init?.body)) ?? new Response("{}");
    },
    document: Object.assign(doc, {
      documentElement: root,
      scrollingElement: root,
      visibilityState: "visible",
      readyState: "complete",
      referrer: o.referrer ?? "",
      head: { appendChild() {} },
      createElement: (tag: string) => el(tag),
      querySelector: () => null,
      querySelectorAll: () => [],
      elementFromPoint: () => root,
    }),
    getComputedStyle: (e: FakeElement) => ({ overflowY: e.attrs.scrolls === undefined ? "visible" : "auto" }),
    XMLHttpRequest: class {
      open() {}
    },
    Element: FakeElement,
    HTMLInputElement,
    HTMLTextAreaElement,
    HTMLSelectElement,
    HTMLFormElement,
    HTMLAnchorElement,
    ShadowRoot: class {},
    MouseEvent: class {},
    ErrorEvent: class {},
    PerformanceObserver: undefined,
    BroadcastChannel: class extends Channel {
      constructor(name: string) {
        super(name, tabs);
      }
    },
    __openlensReplay: undefined,
    __openlensMood: undefined,
  };
  page.window = globalThis;
  for (const [k, value] of Object.entries(page)) {
    Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
  }
  const sdk = (await import(new URL(`./sdk.mjs?${++copies}`, import.meta.url).href)) as Sdk;
  return {
    sdk,
    kept,
    requests,
    root,
    window: globalThis as unknown as Record<string, unknown>,
    flags: () => requests.filter((r) => r.url.includes("/flags?")).map((r) => new URL(r.url)),
    async events(name) {
      sdk.flush();
      await settled();
      const all = requests.filter((r) => r.url.includes("/capture?")).flatMap((r) => (JSON.parse(r.body!) as { batch: Sent[] }).batch);
      return all.filter((e) => !name || e.event === name);
    },
    fire(type, target, more = {}) {
      const path: Target[] = [];
      for (let n: FakeElement | null = target ?? null; n; n = n.parentNode) path.push(n);
      const e = { type, target: target ?? doc, timeStamp: 0, composedPath: () => [...path, doc, win], ...more };
      win.hear(type, e, true);
      doc.hear(type, e, true);
      doc.hear(type, e, false);
      win.hear(type, e, false);
    },
  };
}

/** The configuration most tests use: no replay, no automatic capture. */
export const CONFIG = { host: "https://lens.example.com", key: "pk_t", release: "v1", replay: false, autocapture: false } as const;
