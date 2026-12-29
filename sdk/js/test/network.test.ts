// The app's own requests, seen through the SDK's `fetch` and
// `XMLHttpRequest`: they work as without it, and one failure is one event.
import assert from "node:assert/strict";
import { test } from "node:test";

import { CONFIG, open, settled } from "./page";

const AUTO = { ...CONFIG, autocapture: true };

test("fetch takes what the browser takes", async () => {
  const p = await open({ answer: (url) => (url.includes("/broken") ? new Response("", { status: 500 }) : undefined) });
  p.sdk.init(AUTO);
  // The page's own address, as `fetch(window.location)`.
  await fetch({ toString: () => "https://app.example.com/data" } as never);
  assert.equal(p.requests.at(-1)?.url, "https://app.example.com/data");
  // A request made in a frame is of another `Request`: its headers stay,
  // next to the session's, and its failure is reported as any other.
  await fetch({ url: "https://app.example.com/broken", method: "PUT", headers: new Headers({ authorization: "app" }) } as never);
  const headers = p.requests.at(-1)?.headers;
  assert.equal(headers?.get("authorization"), "app");
  assert.ok(headers?.get("x-openlens-session"));
  await settled();
  const [failed] = await p.events("$request_failed");
  assert.equal(failed?.properties.$path, "/broken");
  assert.equal(failed?.properties.$method, "PUT");
  // What cannot be an address fails in the app's `fetch`, not before it.
  const bad = {
    toString() {
      throw new Error("not an address");
    },
  };
  await assert.rejects(async () => {
    const answer = fetch(bad as never);
    assert.ok(answer instanceof Promise);
    await answer;
  });
  p.sdk.shutdown();
});

test("a request object opened again and again reports each failure once", async () => {
  const p = await open();
  class Xhr {
    status = 200;
    readyState = 4;
    listeners: [string, () => void][] = [];
    open(_method: string, _url: string) {}
    setRequestHeader() {}
    addEventListener(type: string, f: () => void) {
      this.listeners.push([type, f]);
    }
    end(status: number, type = "load") {
      this.status = status;
      for (const t of [type, "loadend"]) this.listeners.filter(([x]) => x === t).forEach(([, f]) => f());
    }
  }
  p.window.XMLHttpRequest = Xhr;
  p.sdk.init(AUTO);
  const x = new Xhr();
  for (let i = 0; i < 30; i++) {
    x.open("GET", `/poll/${i}`);
    x.end(200);
  }
  assert.ok(x.listeners.length <= 2);
  x.open("GET", "/poll/aborted");
  x.end(0, "abort");
  x.open("POST", "/poll/last");
  x.end(503);
  const sent = await p.events("$request_failed");
  assert.deepEqual(
    sent.map((e) => [e.properties.$path, e.properties.$status, e.properties.$aborted, e.properties.$repeats]),
    [
      ["/poll/aborted", 0, true, undefined],
      ["/poll/last", 503, false, undefined],
    ],
  );
  p.sdk.shutdown();
});
