// What a click and a submit say, and what they never say.
import assert from "node:assert/strict";
import { test } from "node:test";

import { CONFIG, type FakeElement, el, open } from "./page";

/** The properties of one event of `type` on `target`, in a page that captures. */
async function captured(type: string, name: string, target: FakeElement) {
  const p = await open();
  p.sdk.init({ ...CONFIG, autocapture: true });
  p.fire(type, target);
  const sent = await p.events(name);
  p.sdk.shutdown();
  assert.equal(sent.length, 1, `${name} on ${target.tagName}`);
  return sent[0]!.properties;
}

test("a link gives the page it leads to, never a person, a query or a fragment", async () => {
  for (const [href, sent] of [
    ["/orders/1?tab=a#line-2", "/orders/1"],
    ["https://docs.example.com/a#token=abc", "https://docs.example.com/a"],
    ["help", "help"],
    ["#section", undefined],
    ["tel:+33612345678", undefined],
    ["mailto:someone?subject=x", undefined],
    [" MAILTO:someone", undefined],
    ["javascript:open('x')", undefined],
  ] as const) {
    assert.equal((await captured("click", "$click", el("a", { href }, "Open"))).$href, sent, href);
  }
});

test("a submit never holds the text of the form", async () => {
  const form = el("form", { "data-feature": "notes", name: "note" }, "Your note", el("textarea", {}, "Patient refused treatment"));
  const p = await captured("submit", "$submit", form);
  assert.equal(p.$form, "note");
  assert.equal(p.$feature, "notes");
  assert.equal(p.$text, undefined);
  assert.ok(!JSON.stringify(p).includes("Patient"));
});

test("what a person typed or can choose is no label of a click", async () => {
  const typed = [el("textarea", {}, "private"), el("select", {}, el("option", {}, "private")), el("div", { contenteditable: "" }, "private")];
  for (const field of typed) {
    const p = await captured("click", "$click", el("label", {}, "Note", field));
    assert.ok(!JSON.stringify(p).includes("private"), field.tagName);
  }
  assert.equal((await captured("click", "$click", el("label", {}, "I agree", el("input", { type: "checkbox" })))).$text, "I agree");
});

test("a form with a field named id is described by its own attributes", async () => {
  const field = el("input", { type: "hidden", name: "id" });
  field.react = { of: field };
  const form = el("form", { id: "edit" }, field);
  Object.defineProperty(form, "id", { value: field });
  const p = await captured("submit", "$submit", form);
  assert.equal(p.$form, "edit");
  assert.equal(p.$id, "edit");
});

test("the referrer is the site, not the page", async () => {
  const p = await open({ referrer: "https://intranet.example.com/people/42?name=jane" });
  p.sdk.init({ ...CONFIG, autocapture: true });
  assert.equal((await p.events("$pageview"))[0]?.properties.$referrer, "https://intranet.example.com");
  p.sdk.shutdown();
});
