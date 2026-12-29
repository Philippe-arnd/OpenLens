// What is taken out of a recording before it is buffered (S6, S59, D-289),
// under `node --test`.
import assert from "node:assert/strict";
import { test } from "node:test";

import { pageAddress, routeOf } from "../src/route";
import { type El, mask, scrub } from "../src/scrub";

type Attrs = Record<string, unknown>;

/** A fake element: its tag and attributes, inside `within` ("mask",
 * "unmask", "block" or several), in the shadow root of `host` if given. */
function el(tagName: string, attrs: Attrs = {}, within = "", host?: El): El {
  const marks = within.split(" ").map((m) => `[data-openlens-${m}]`);
  return {
    tagName: tagName.toUpperCase(),
    closest: (s) => (s.split(",").some((x) => marks.includes(x)) ? {} : null),
    getAttribute: (n) => (attrs[n] as string | undefined) ?? null,
    getRootNode: () => ({ host }),
  };
}
/** A fake text node in `parent`, or directly under the shadow root of `host`. */
const textIn = (parent: El | null, host?: El) => ({ parentElement: parent, getRootNode: () => ({ host }) }) as unknown as El;

const PAGE = "https://app.test/reset?token=s3cret";

/** The attributes of an element as recorded, in a full snapshot. */
function recorded(tagName: string, attributes: Attrs, within = "", isSVG?: true): Attrs {
  const of = el(tagName, { ...attributes }, within);
  const node = { type: 2, id: 2, tagName, attributes, isSVG, childNodes: [] };
  const e = { type: 2, timestamp: 1, data: { node: { type: 0, id: 1, childNodes: [node] }, initialOffset: {} } };
  scrub(e, (id) => (id === 2 ? of : null), PAGE);
  return node.attributes;
}

test("a recording names its page without the query string and the fragment", () => {
  const meta = (href: string) => {
    const e = { type: 4, timestamp: 1, data: { href, width: 1280, height: 800 } };
    scrub(e, () => null, href);
    return e.data;
  };
  assert.deepEqual(meta(PAGE), { href: "https://app.test/reset", width: 1280, height: 800 });
  assert.equal(meta("https://app.test/callback#access_token=abc&state=x").href, "https://app.test/callback");
  // A hash route is the page; what follows it is not.
  assert.equal(meta("https://app.test/?a=1#/notes/7?token=abc").href, "https://app.test/#/notes/7");
  assert.equal(meta("https://app.test/app#!/notes").href, "https://app.test/app#/notes");
  assert.equal(meta("https://jane:pa55@app.test/a@b?x=1").href, "https://app.test/a@b");
});

test("a recorded address gives the page the events name", () => {
  // As the core SDK's `route()`: the path, or the path and the hash route.
  assert.equal(routeOf("https://app.test/reports?tab=2#top"), "/reports");
  assert.equal(routeOf("https://app.test/#/notes"), "/notes");
  assert.equal(routeOf("https://app.test/app/#!/notes?x=1"), "/app/notes");
  assert.equal(routeOf("not an address"), undefined);
  for (const href of [PAGE, "https://app.test/#/notes?x", "https://app.test/app#!/a/b"]) {
    assert.equal(routeOf(pageAddress(href)), routeOf(href), "the same page once cut");
  }
});

test("attributes a person reads are masked, except where the app shows its text", () => {
  for (const name of ["title", "alt", "placeholder", "aria-label", "aria-valuetext", "label", "content", "xlink:title", "datetime"]) {
    assert.equal(recorded("div", { [name]: "Jane Doe" })[name], "**** ***", name);
    assert.equal(recorded("div", { [name]: "Save" }, "unmask")[name], "Save", name);
    assert.equal(recorded("div", { [name]: "Jane" }, "unmask mask")[name], "****", name);
  }
});

test("a link says that it is one, not where it goes", () => {
  assert.equal(recorded("a", { href: "https://app.test/customers/jane-doe" }).href, "#");
  assert.equal(recorded("a", { href: "https://app.test/customers/jane-doe" }, "unmask").href, "#");
  assert.equal(recorded("form", { action: "/reset?token=s3cret" }).action, "#");
  assert.equal(recorded("link", { rel: "canonical", href: PAGE }).href, "#");
  assert.deepEqual(recorded("link", { rel: "alternate", title: "Jane Doe" }), { rel: "alternate", title: "**** ***" });
  assert.equal(recorded("iframe", { rr_src: "https://pay.test/card?session=abc" }).rr_src, "https://pay.test/card");
  assert.ok(!("srcdoc" in recorded("iframe", { srcdoc: "<p>Dear Jane</p>" })));
  // Nor a document shown in the page, or where a custom element points.
  assert.deepEqual(recorded("object", { data: "https://app.test/invoices/jane.pdf", type: "application/pdf" }), { type: "application/pdf" });
  assert.deepEqual(recorded("embed", { src: "https://app.test/invoices/jane.pdf" }), {});
  assert.equal(recorded("app-link", { href: "https://app.test/customers/jane-doe" }).href, "#");
  assert.equal(recorded("a", { href: "https://app.test/customers/jane-doe" }, "", true).href, "#", "in a drawing too");
  assert.equal(recorded("base", { href: "https://app.test/app/?token=s3cret" }).href, "https://app.test/app/");
  // A preload is of anything: only a style draws the page.
  const preload = { rel: "preload", as: "fetch", href: "https://app.test/api/me?mail=jane", title: "Jane Doe" };
  const hidden = { ...preload, href: "#", title: "**** ***" };
  assert.deepEqual(recorded("link", { ...preload }), hidden);
  const later = { type: 2, id: 2, tagName: "link", attributes: { ...preload }, childNodes: [] };
  scrub({ type: 3, timestamp: 1, data: { source: 0, adds: [{ node: later }] } }, () => el("link", preload), PAGE);
  assert.deepEqual(later.attributes, hidden);
});

test("what draws the page stays", () => {
  const kept: [string, Attrs][] = [
    ["link", { rel: "stylesheet", href: "https://cdn.test/a.css" }],
    ["link", { rel: "preload", as: "style", href: "https://cdn.test/a.css" }],
    ["img", { src: "https://cdn.test/a.png", srcset: "https://cdn.test/a.png 2x", width: "20" }],
    // A picture written in the page is no address.
    ["img", { src: "data:image/svg+xml;utf8,<?xml version='1.0'?><svg/>", srcset: "data:image/svg+xml,%3C?xml%3E 2x" }],
    ["div", { style: `background: url("data:image/svg+xml;utf8,<?xml version=\\"1.0\\"?><svg/>")` }],
    ["div", { class: "card open", style: "color: red", id: "main", role: "dialog", "data-state": "open", "data-feature": "Save a note" }],
    ["progress", { value: "0.7", max: "12500000" }],
    ["style", { _cssText: ".a { color: red }", title: "Night" }],
    ["link", { rel: "alternate stylesheet", href: "https://cdn.test/n.css", title: "Night" }],
    ["meta", { name: "color-scheme", content: "light dark" }],
    ["div", { rr_scrollTop: 120, rr_width: "33.3333333px" }],
    ["input", { type: "text", name: "user[address][street]", id: "field 2026122901", "aria-invalid": "true", "aria-expanded": "false" }],
    ["source", { srcset: "https://cdn.test/a.webp 2x", media: "(min-width: 600px)", sizes: "(max-width: 600px) 50vw, 100vw" }],
    ["font", { color: "#ff0000", face: "Arial, sans-serif", size: "+1" }],
    ["iframe", { sandbox: "allow-scripts allow-same-origin" }],
    ["user-card", { class: "card open", part: "a b", slot: "main", open: "", variant: "outlined" }],
  ];
  for (const [tag, attrs] of kept) assert.deepEqual(recorded(tag, { ...attrs }), attrs, tag);
  const drawn: [string, Attrs][] = [
    ["svg", { viewBox: "0 0 24 24", xmlns: "http://www.w3.org/2000/svg", preserveAspectRatio: "xMidYMid meet" }],
    ["path", { d: "M12.3456789 2L3,4z", fill: "url(#g1)", stroke: "#0e9f6e80", "stroke-dasharray": "4 2", transform: "rotate(45 12 12)" }],
    ["circle", { cx: "12.3456789", cy: "7", r: "3.5" }],
    ["animate", { values: "0;1;0", keyTimes: "0; 0.5; 1", dur: "1.5s" }],
    ["use", { href: "https://app.test/icons.svg#save" }],
    ["use", { "xlink:href": "#save" }],
  ];
  for (const [tag, attrs] of drawn) assert.deepEqual(recorded(tag, { ...attrs }, "", true), attrs, tag);
  // A gradient's `#id`, which rrweb completes with the page's address.
  assert.equal(recorded("linearGradient", { href: `${PAGE}#g1` }, "", true).href, "#g1");
  assert.equal(recorded("path", { fill: `url(${PAGE}#g1)` }, "", true).fill, "url(#g1)");
});

test("no address of a recording keeps its query string", () => {
  const cut: [string, Attrs, Attrs][] = [
    ["link", { rel: "stylesheet", href: "https://cdn.test/a.css?sig=1&v=2" }, { rel: "stylesheet", href: "https://cdn.test/a.css" }],
    ["link", { rel: "preload", as: "style", href: "/a.css?sig=1#x" }, { rel: "preload", as: "style", href: "/a.css#x" }],
    ["img", { src: "https://cdn.test/a.png?sig=1?2" }, { src: "https://cdn.test/a.png" }],
    ["img", { srcset: "a.png?w=1,2 1x, b.png?w=2, /c.png 3x" }, { srcset: "a.png 1x, b.png, /c.png 3x" }],
    ["link", { rel: "icon", imagesrcset: "a.png?sig=1 2x" }, { rel: "icon", imagesrcset: "a.png 2x" }],
    ["video", { poster: "/p.jpg?sig=1", src: "/v.mp4?sig=1#t=10" }, { poster: "/p.jpg", src: "/v.mp4#t=10" }],
    ["table", { background: "/b.png?sig=1" }, { background: "/b.png" }],
    ["div", { style: "background: url(/a.png?sig=1), url( '/b.png?sig=(1)' ); color: red" }, { style: "background: url(/a.png), url( '/b.png' ); color: red" }],
    ["div", { style: `background: image-set("a.png?sig=1" 1x, url("b.png?sig=1") type("image/png"), 'c.png?sig=1' 2x)` }, { style: `background: image-set("a.png" 1x, url("b.png") type("image/png"), 'c.png' 2x)` }],
    ["style", { _cssText: `@import "a.css?sig=1" screen; @import url("b.css?sig=1"); @font-face { src: url("f.eot?#iefix") } .q::after { content: "Why?" }` }, { _cssText: `@import "a.css" screen; @import url("b.css"); @font-face { src: url("f.eot#iefix") } .q::after { content: "Why?" }` }],
  ];
  for (const [tag, attrs, want] of cut) assert.deepEqual(recorded(tag, { ...attrs }), want, JSON.stringify(attrs));
  // What is before the host goes too, and what is after `#` unless it finds
  // a part of the file. What a picture is drawn from does not change.
  const at = "https://jane:pa55@cdn.test";
  const long = "#access_token=s3cret";
  const down: [string, Attrs, Attrs][] = [
    ["img", { src: `${at}/a.png${long}` }, { src: "https://cdn.test/a.png" }],
    ["img", { src: "//jane@cdn.test/a@2x.png" }, { src: "//cdn.test/a@2x.png" }],
    ["img", { srcset: `${at}/a.png 1x, /b.png${long} 2x, ${at}/c.png` }, { srcset: "https://cdn.test/a.png 1x, /b.png 2x, https://cdn.test/c.png" }],
    ["iframe", { rr_src: `${at}/f${long}` }, { rr_src: "https://cdn.test/f" }],
    ["link", { rel: "stylesheet", href: `${at}/a.css${long}` }, { rel: "stylesheet", href: "https://cdn.test/a.css" }],
    ["style", { _cssText: `@import "${at}/a.css"; .a#b { color: #fff; background: url(${at}/a.png${long}) } @media print { .c { mask: image-set("/m.svg${long}" 1x, "/n.svg#m" 2x) } }` }, { _cssText: `@import "https://cdn.test/a.css"; .a#b { color: #fff; background: url(https://cdn.test/a.png) } @media print { .c { mask: image-set("/m.svg" 1x, "/n.svg#m" 2x) } }` }],
    ["img", { src: "https://cdn.test/@me/a.png" }, { src: "https://cdn.test/@me/a.png" }],
    ["img", { src: "data:image/svg+xml,<a href='//b@c'/>#access_token=1" }, { src: "data:image/svg+xml,<a href='//b@c'/>#access_token=1" }],
  ];
  for (const [tag, attrs, want] of down) assert.deepEqual(recorded(tag, { ...attrs }), want, JSON.stringify(attrs));
  const moved = { values: `${at}/a.png;/b.png${long}; url(${at}/c.svg#g)`, from: "#fff", to: "0 0 24 24" };
  assert.deepEqual(recorded("animate", moved, "", true), { values: "https://cdn.test/a.png;/b.png; url(https://cdn.test/c.svg#g)", from: "#fff", to: "0 0 24 24" });
  assert.equal(recorded("path", { fill: "url(#paint0_linear_1234_56789)" }, "", true).fill, "url(#paint0_linear_1234_56789)");
  assert.equal(recorded("use", { href: "/icons.svg?sig=1#save" }, "", true).href, "/icons.svg#save");
  assert.equal(recorded("rect", { fill: "url(/paint.svg?sig=1#g)" }, "", true).fill, "url(/paint.svg#g)");
  const set = (q: string) => `image-set(linear-gradient(rgba(0, 0, 0, 0.5), red) 1x, url("a.png${q && "?sig=(1)"}") 2x, "b.png${q}" 3x), url(c.png${q}), url(d\\).png${q}); content: "Why?"`;
  assert.equal(recorded("div", { style: `background: ${set("?sig=1")}` }).style, `background: ${set("")}`);
  const steps = { attributeName: "href", values: "/a.png?sig=1;/b.png?sig=2#x; /c.png", from: "/a.png?sig=1", to: "/b.png?sig=2", by: "url(/c.svg?sig=1#g)" };
  assert.deepEqual(recorded("animate", steps, "", true), { attributeName: "href", values: "/a.png;/b.png#x; /c.png", from: "/a.png", to: "/b.png", by: "url(/c.svg#g)" });
  // Where the app shows its texts, they stay.
  const shown = { "data-src": "/me.png?sig=1", content: "https://app.test/p?sig=1", title: "Delete it?", "aria-label": "Really?!", "data-ask": '{"text":"Why?"}' };
  const { "data-src": address, content, ...texts } = recorded("img", { ...shown }, "unmask");
  assert.deepEqual([address, content].map((v) => /sig/.test(String(v))), [false, false]);
  assert.deepEqual(texts, { title: "Delete it?", "aria-label": "Really?!", "data-ask": '{"text":"Why?"}' });

  // The text of a style, when it is drawn and when it changes.
  const style = { type: 2, id: 2, tagName: "style", attributes: {}, childNodes: [{ type: 3, id: 3, textContent: ".a { mask: url(/a.svg?sig=1) }" }] };
  scrub({ type: 2, timestamp: 1, data: { node: style } }, () => null, PAGE);
  assert.equal(style.childNodes[0]?.textContent, ".a { mask: url(/a.svg) }");
  const later = {
    type: 3,
    timestamp: 1,
    data: {
      source: 0,
      texts: [{ id: 3, value: ".a { mask: url(/b.svg?sig=1) }" }],
      // As rrweb writes the properties a script changed.
      attributes: [{ id: 5, attributes: { style: { "background-image": 'url("/a.png?sig=1")', mask: ['url("/b.svg?sig=1")', "important"], color: false } } }],
    },
  };
  scrub(later, (id) => (id === 3 ? textIn(el("style")) : el("div")), PAGE);
  assert.equal(later.data.texts[0]?.value, ".a { mask: url(/b.svg) }");
  assert.deepEqual(later.data.attributes[0]?.attributes.style, { "background-image": 'url("/a.png")', mask: ['url("/b.svg")', "important"], color: false });
});

test("nor do the rules that a script writes", () => {
  const rule = (at: string) => `.a { background: url("https://app.test/${at}") }`;
  const changes = [
    { source: 8, id: 4, adds: [{ rule: rule("a.png?sig=1"), index: [0, 1] }] },
    { source: 8, styleId: 1, replaceSync: rule("a.png?sig=1") },
    { source: 13, id: 4, index: [0], set: { property: "background", value: 'url("a.png?sig=1")', priority: undefined } },
    { source: 15, id: 1, styleIds: [1], styles: [{ styleId: 1, rules: [{ rule: rule("reset?token=s3cret#g"), index: 0 }] }] },
  ];
  for (const data of changes) {
    scrub({ type: 3, timestamp: 1, data }, () => null, PAGE);
    assert.ok(!/sig|s3cret/.test(JSON.stringify(data)), JSON.stringify(data));
  }
  assert.deepEqual(changes[0], { source: 8, id: 4, adds: [{ rule: rule("a.png"), index: [0, 1] }] });
});

test("an attribute nobody named holds no text", () => {
  const held: [string, Attrs][] = [
    ["button", { onclick: "openUser('Jane')" }],
    ["div", { "hx-vals": '{"name":"Jane"}', "hx-get": "/customers?name=jane", ":class": "{ jane: true }", "@click": "open('Jane')" }],
    ["astro-island", { props: '{"name":[0,"Jane"]}' }],
    // A custom element gives the usual names its own meaning.
    ["user-card", { email: "jane@x", name: "Jane Doe", src: "/customers/jane", values: "Jane, Jim" }],
    // The names of a drawing, elsewhere.
    ["div", { to: "/customers/jane", from: "Jane Doe", fill: "Jane Doe" }],
    // A date of birth, a phone number.
    ["user-card", { born: "1990-04-12", phone: "06.12.34.56.78" }],
  ];
  for (const [tag, attrs] of held) {
    for (const [name, v] of Object.entries(recorded(tag, { ...attrs }))) assert.match(String(v), /^[*\s]+$/, `${tag} ${name}`);
  }
  assert.equal(recorded("user-card", { heading: "Your team" }, "unmask").heading, "Your team");
});

test("a style keeps nothing of the page's query string", () => {
  const href = "https://app.test/app/list?name=jane&next=/home/";
  // As rrweb completes `url(img.png)` and `url(../img.png)`.
  const css = (at: string) => `.a { background: url("https://app.test/app/${at}img.png") }`;
  const full = { type: 2, id: 2, tagName: "style", attributes: { _cssText: css("list?name=jane&next=/home/") }, childNodes: [{ type: 3, id: 3, textContent: css("list?name=jane&next=/") }] };
  scrub({ type: 2, timestamp: 1, data: { node: full } }, () => null, href);
  assert.equal(full.attributes._cssText, css(""));
  assert.equal(full.childNodes[0]?.textContent, css(""));
  const e = { type: 3, timestamp: 1, data: { source: 0, attributes: [{ id: 5, attributes: { style: css("list?name=jane&next=/home/") } }] } };
  scrub(e, () => el("div"), href);
  assert.equal(e.data.attributes[0]?.attributes.style, css(""));
  // A gradient of the same page, whose address ends with the query's `/`.
  const use = { type: 2, id: 2, tagName: "path", isSVG: true, attributes: { fill: `url(${href}#g1)`, mask: `url(${href})` }, childNodes: [] };
  scrub({ type: 2, timestamp: 1, data: { node: use } }, () => null, href);
  assert.deepEqual(use.attributes, { fill: "url(#g1)", mask: "url(https://app.test/app/)" });
});

test("values rrweb leaves alone, and the app's own attributes, hold no text", () => {
  assert.equal(recorded("input", { type: "hidden", value: "tok-1" }).value, "*****");
  assert.equal(recorded("option", { value: "jane@x" }, "unmask").value, "******");
  // A button's value is its label.
  assert.equal(recorded("input", { type: "submit", value: "Save" }, "unmask").value, "Save");
  assert.equal(recorded("input", { type: "submit", value: "Save" }).value, "****");
  for (const v of ["Jane Doe", "jane@x", '{"name":"Jane"}', "/customers/jane", "0612345678"]) {
    assert.ok(!/[a-z\d]/i.test(String(recorded("div", { "data-props": v })["data-props"])), v);
  }
});

test("changes are masked like the first picture", () => {
  const els: Record<number, El> = { 5: el("a"), 6: el("span", {}, "unmask"), 7: el("link", { rel: "stylesheet" }), 8: el("input", { type: "submit" }) };
  const e = {
    type: 3,
    timestamp: 1,
    data: {
      source: 0,
      adds: [{ parentId: 1, nextId: null, node: { type: 2, id: 5, tagName: "a", attributes: { title: "Jane", href: "https://app.test/jane" }, childNodes: [] } }],
      attributes: [
        { id: 5, attributes: { href: "https://app.test/jim", title: null, style: { color: "red" } } },
        { id: 6, attributes: { title: "Menu" } },
        { id: 7, attributes: { href: "https://cdn.test/b.css" } },
        { id: 8, attributes: { value: "Send" } },
        // Not on the page any more: masked.
        { id: 9, attributes: { "aria-label": "Jane" } },
      ],
      texts: [],
      removes: [],
    },
  };
  scrub(e, (id) => els[id], PAGE);
  assert.deepEqual(e.data.adds[0]?.node.attributes, { title: "****", href: "#" });
  assert.deepEqual(
    e.data.attributes.map((x) => x.attributes),
    [{ href: "#", title: null, style: { color: "red" } }, { title: "Menu" }, { href: "https://cdn.test/b.css" }, { value: "****" }, { "aria-label": "****" }],
  );
  // The value of a choice, which rrweb records as it is; its length stays,
  // the session digest tells a correction by it.
  const choice = { type: 3, timestamp: 1, data: { source: 5, id: 8, text: "diabetes", isChecked: true } };
  scrub(choice, () => null, PAGE);
  assert.deepEqual(choice.data, { source: 5, id: 8, text: "********", isChecked: true });
});

test("what a drawing of the page points to is found again, with or without a query string", () => {
  for (const href of ["https://app.test/app/list", "https://app.test/app/list#top", "https://app.test/#/list"]) {
    const node = { type: 2, id: 2, tagName: "linearGradient", isSVG: true, attributes: { href: `${href.split("#")[0]}#g1` }, childNodes: [] };
    scrub({ type: 2, timestamp: 1, data: { node } }, () => null, href);
    assert.equal(node.attributes.href, "#g1", href);
  }
  // Another file, or the base of a page that names one.
  const doc = { URL: "https://app.test/app/list?q=jane", baseURI: "https://app.test/app/" };
  const set = { a: "https://app.test/app/icons.svg#g1", b: "https://app.test/app/#g1", c: "https://app.test/app/list?q=jane#g1" };
  const e = { type: 3, timestamp: 1, data: { source: 0, attributes: Object.values(set).map((href) => ({ id: 5, attributes: { href } })) } };
  scrub(e, () => ({ ...el("svg"), ownerDocument: doc }), PAGE);
  assert.deepEqual(e.data.attributes.map((x) => x.attributes.href), ["https://app.test/app/icons.svg#g1", "#g1", "#g1"]);
});

test("a frame of the same site keeps nothing of its own query string", () => {
  const url = "https://app.test/frame.html?tok=s3cret/z";
  const doc = { URL: url, baseURI: url };
  // One written by the page: its addresses start with the page's.
  const inner = { URL: "about:srcdoc", baseURI: PAGE };
  const css = (at: string) => `background: url("${at}img.png")`;
  const els: Record<number, unknown> = { 20: doc, 30: inner, 5: { ...el("div"), ownerDocument: doc }, 6: { ...textIn(el("style")), ownerDocument: doc } };
  // As rrweb adds a frame: its document, whole.
  const frame = (id: number, at: string, page: string) => {
    const style = { type: 2, id: id + 1, tagName: "div", attributes: { style: css(at) }, childNodes: [] };
    const gradient = { type: 2, id: id + 2, tagName: "linearGradient", isSVG: true, attributes: { href: `${page}#g1` }, childNodes: [] };
    return { parentId: 2, nextId: null, node: { type: 0, id, childNodes: [style, gradient] } };
  };
  const e = {
    type: 3,
    timestamp: 1,
    data: {
      source: 0,
      adds: [frame(20, "https://app.test/frame.html?tok=s3cret/", url), frame(30, "https://app.test/", PAGE)],
      attributes: [{ id: 5, attributes: { style: css("https://app.test/frame.html?tok=s3cret/") } }],
      texts: [{ id: 6, value: css("https://app.test/frame.html?tok=s3cret/") }],
    },
  };
  scrub(e, (id) => els[id] as El, PAGE);
  for (const { node } of e.data.adds) {
    assert.deepEqual(node.childNodes.map((c) => c.attributes), [{ style: css("https://app.test/") }, { href: "#g1" }]);
  }
  assert.equal(e.data.attributes[0]?.attributes.style, css("https://app.test/"));
  assert.equal(e.data.texts[0]?.value, css("https://app.test/"));
});

test("a frame in a blocked or a masked part is blocked or masked with it", () => {
  const within = (frameElement: El | null) => ({ getRootNode: () => ({ defaultView: { frameElement } }) });
  const inBlocked = within(el("iframe", {}, "", el("user-card", {}, "block"))) as unknown as El;
  const els: Record<number, El> = { 20: inBlocked, 5: { ...el("p"), ...within(el("iframe", {}, "block")) }, 6: { ...el("p"), ...within(null) } };
  const e = {
    type: 3,
    timestamp: 1,
    data: {
      source: 0,
      adds: [{ parentId: 2, nextId: null, node: { type: 0, id: 20, childNodes: [] } }],
      attributes: [5, 6].map((id) => ({ id, attributes: { class: "open" } })),
    },
  };
  scrub(e, (id) => els[id], PAGE);
  assert.deepEqual(e.data.adds, []);
  assert.deepEqual(e.data.attributes.map((x) => x.id), [6]);
  assert.equal(mask("Jane", { ...el("b", {}, "unmask"), ...within(el("iframe", {}, "mask")) }), "****");
  // The recorded page can be in a frame of another page: that one has no say.
  const top = { getRootNode: () => ({ defaultView: Object.assign(globalThis, { frameElement: el("iframe", {}, "mask") }) }) };
  assert.equal(mask("Menu", { ...el("b", {}, "unmask"), ...top }), "Menu");
  Reflect.deleteProperty(globalThis, "frameElement");
});

test("a text directly under a shadow root is masked when it changes and when it is added", () => {
  const host = el("user-card");
  const els: Record<number, El> = {
    5: textIn(null, host),
    6: textIn(null, host),
    7: textIn(el("style", {}, "", host), host),
    8: textIn(el("p"), host),
  };
  const e = {
    type: 3,
    timestamp: 1,
    data: {
      source: 0,
      // Under an element, rrweb has masked or shown the text already.
      texts: [{ id: 5, value: "Jane Doe" }, { id: 8, value: "Menu" }, { id: 9, value: "Gone" }, { id: 6, value: null }],
      adds: [
        { parentId: 1, nextId: null, node: { type: 3, id: 6, textContent: "Jane" } },
        { parentId: 2, nextId: null, node: { type: 3, id: 7, textContent: ".a { color: red }" } },
      ],
      attributes: [],
      removes: [],
    },
  };
  scrub(e, (id) => els[id], PAGE);
  assert.deepEqual(e.data.texts.map((x) => x.value), ["**** ***", "Menu", "****", null]);
  assert.deepEqual(e.data.adds.map((x) => x.node.textContent), ["****", ".a { color: red }"]);
});

test("nothing changes in a blocked part, even in the shadow roots it holds", () => {
  const blocked = el("user-card", {}, "block");
  const inner = el("user-name", {}, "", blocked);
  const els: Record<number, El> = { 5: textIn(null, blocked), 6: el("p", {}, "", inner), 7: el("p", {}, "", el("user-card")), 8: blocked };
  const e = {
    type: 3,
    timestamp: 1,
    data: {
      source: 0,
      texts: [{ id: 5, value: "Jane" }],
      adds: [6, 7, 8].map((id) => ({ parentId: 1, nextId: null, node: { type: 2, id, tagName: "p", attributes: {}, childNodes: [] } })),
      attributes: [6, 7].map((id) => ({ id, attributes: { class: "open" } })),
      removes: [],
    },
  };
  scrub(e, (id) => els[id], PAGE);
  assert.deepEqual(e.data.texts, []);
  // The blocked part itself is an empty box, which rrweb adds.
  assert.deepEqual(e.data.adds.map((x) => x.node.id), [7, 8]);
  assert.deepEqual(e.data.attributes.map((x) => x.id), [7]);
});

test("a masked part masks the shadow roots it holds, whatever they show", () => {
  assert.equal(mask("Jane", el("b", {}, "unmask", el("user-card", {}, "mask"))), "****");
  assert.equal(mask("Menu", el("b", {}, "unmask", el("app-menu"))), "Menu");
});

test("a change in a drawing keeps what draws it", () => {
  const els: Record<number, El> = { 5: el("svg"), 6: { ...el("path"), ownerSVGElement: {} }, 7: el("div") };
  const set = () => ({ viewBox: "0 0 24 24", d: "M1 2L3 4", to: "Jane Doe", href: "https://app.test/jane" });
  const e = { type: 3, timestamp: 1, data: { source: 0, attributes: [5, 6, 7].map((id) => ({ id, attributes: set() })) } };
  scrub(e, (id) => els[id], PAGE);
  assert.deepEqual(e.data.attributes.map((x) => x.attributes), [set(), set(), { viewBox: "* * ** **", d: "** *** *", to: "**** ***", href: "#" }]);
});

test("masking keeps the shape of a text", () => {
  assert.equal(mask("Jane Doe", null), "**** ***");
  assert.equal(mask("Save", el("b", {}, "unmask")), "Save");
});
