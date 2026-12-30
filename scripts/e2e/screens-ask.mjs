// The Ask page with an answer, for the screenshots: a small model on this
// machine speaks the chat completions protocol. It calls real lookups, then
// writes its answer from the facts they gave: no number here is made up.
import { createServer } from "node:http";

const QUESTIONS = ["How many people send feedback?", "Why do fewer people use Reports?"];

/** What the model says to these messages. */
function reply(messages) {
  const question = messages.findLast((m) => m.role === "user")?.content ?? "";
  const why = question.includes("Reports");
  const results = messages.filter((m) => m.role === "tool").map((m) => m.content);
  if (!results.length) {
    const calls = [["feedback", {}]];
    if (why) {
      const deadline = new Date(Date.now() + 90 * 86_400_000).toISOString().slice(0, 10);
      calls.unshift(["trend", { feature: "reports" }], ["page", { path: "/reports" }]);
      calls.push(["propose_goal", { kpi: "success:reports", target: 0.84, deadline }]);
    }
    return { finish_reason: "tool_calls", message: { tool_calls: calls.map(([name, args], i) => ({ id: `c${i}`, type: "function", function: { name, arguments: JSON.stringify(args) } })) } };
  }
  // "[f1] 31 people used Reports (Trend, 28 days to …)": the first of each lookup.
  const facts = results.map((r) => r.match(/^\[(f\d+)\] (\d\S*) (.*) \([^()]*\)$/m)).filter(Boolean);
  const said = facts.map(([, , value, text]) => `${value} ${text}.`).join(" ");
  const ids = facts.map((f) => f[1]).join(", ");
  const next = "? Did it happen before?\n? Which release came first?";
  return { finish_reason: "stop", message: { content: `${said}\n\n${next}\nFACTS: ${ids}\nLIMIT: These numbers show what happened together, not how much each one weighs.` } };
}

/** Run `shots` while Ask has answered, then leave Ask off and empty. */
export async function asked(tab, server, project, problems, shots) {
  const model = createServer(async (request, response) => {
    let body = "";
    for await (const part of request) body += part;
    response.setHeader("content-type", "application/json");
    response.end(JSON.stringify({ choices: [reply(JSON.parse(body).messages)], usage: { prompt_tokens: 900, completion_tokens: 100 } }));
  });
  await new Promise((ready) => model.listen(0, "127.0.0.1", ready));
  const post = async (path, form) => {
    const r = await tab.context().request.post(`${server}${path}`, { form });
    if (!r.ok()) problems.push(`mockups: AskAnswer: POST ${path}: ${r.status()}`);
  };
  try {
    await post("/settings/ai", { action: "save", preset: "custom", provider: "openai-compatible", base_url: `http://127.0.0.1:${model.address().port}/v1`, model: "demo" });
    for (const question of QUESTIONS) await post(`${project}/ask`, { question });
    await shots();
  } finally {
    await post(`${project}/ask/clear`, {});
    await post("/settings/ai", { action: "save", preset: "off" });
    model.close();
  }
}
