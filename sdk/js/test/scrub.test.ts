// What is taken out of a recording before it is buffered (S6, S59, D-289),
// under `node --test`.
import assert from "node:assert/strict";
import { test } from "node:test";

import { pageAddress, routeOf } from "../src/route";
import { type El, mask, scrub } from "../src/scrub";

type Attrs = Record<string, unknown>;

/** A fake element: its tag and attributes, inside `within` ("mask",
 * "unmask" or both). */
function el(tagName: string, attrs: Attrs = {}, within = ""): El {
  return {
    tagName: tagName.toUpperCase(),
    closest: (s) => (within.split(" ").includes(s.replace(/^\[data-openlens-|\]$/g, "")) ? {} : null),
    getAttribute: (n) => (attrs[n] as string | undefined) ?? null,
  };
}

const PAGE = "https://app.test/reset?token=s3cret";

/** The attributes of an element as recorded, in a full snapshot. */
function recorded(tagName: string, attributes: Attrs, within = ""): Attrs {
  const of = el(tagName, { ...attributes }, within);
  const node = { type: 2, id: 2, tagName, attributes, childNodes: [] };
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
  for (const name of ["title", "alt", "placeholder", "aria-label", "aria-valuetext", "label", "content"]) {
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
  assert.equal(recorded("iframe", { rr_src: "https://pay.test/card?session=abc" }).rr_src, "https://pay.test/card");
  assert.ok(!("srcdoc" in recorded("iframe", { srcdoc: "<p>Dear Jane</p>" })));
});

test("what draws the page stays", () => {
  const kept: [string, Attrs][] = [
    ["link", { rel: "stylesheet", href: "https://cdn.test/a.css?v=2" }],
    ["link", { rel: "preload", as: "style", href: "https://cdn.test/a.css" }],
    ["img", { src: "https://cdn.test/a.png?w=20", srcset: "https://cdn.test/a.png 2x", width: "20" }],
    ["div", { class: "card open", style: "color: red", id: "main", role: "dialog", "data-state": "open", "data-feature": "Save a note" }],
    ["use", { href: "https://app.test/icons.svg#save" }],
    ["progress", { value: "0.7" }],
    ["style", { _cssText: ".a { color: red }" }],
    ["div", { rr_scrollTop: 120, rr_width: "10px" }],
  ];
  for (const [tag, attrs] of kept) assert.deepEqual(recorded(tag, { ...attrs }), attrs, tag);
  // A gradient's `#id`, which rrweb completes with the page's address.
  assert.equal(recorded("linearGradient", { href: `${PAGE}#g1` }).href, "#g1");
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

test("masking keeps the shape of a text", () => {
  assert.equal(mask("Jane Doe", null), "**** ***");
  assert.equal(mask("Save", el("b", {}, "unmask")), "Save");
});
