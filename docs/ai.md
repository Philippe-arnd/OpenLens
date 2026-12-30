# Ask OpenLens: the AI chat

`/p/<project>/ask` (**Ask** in the menu) answers questions about a project in your own words, for anyone with access to it. The model reads with read-only tools, and gives the numbers behind each claim with links to their pages. It can **propose** a goal or a flag change; only an admin's click applies it. Ask is off until an admin configures a model.

## Turning it on

Use **Administration → AI** (admins), or environment variables, which win over the page.

**On the page, pick a provider and paste its key:** Anthropic, OpenAI, Google (Gemini), Mistral, OpenRouter or Ollama (default base URL `http://ollama:11434/v1`). *Save and check* tests the key, then picks the most capable model as the main one and the cheapest as the fast one. Change either on the *Model* line. A provider that does not list its models gets a built-in default. For OpenAI, the models that chat completions do not serve with tools (such as `-pro` and `codex`) are left out. **Custom** shows every field, for LiteLLM, vLLM, Azure OpenAI or any OpenAI-compatible gateway.

| Setting | Environment variable | Notes |
|---|---|---|
| Provider | `OPENLENS_LLM_PROVIDER` | `anthropic` or `openai-compatible`. If only `OPENLENS_LLM_API_KEY` is set, the provider is Anthropic. |
| Base URL | `OPENLENS_LLM_BASE_URL` | Required for `openai-compatible`, for example `http://litellm:4000/v1`. |
| Model | `OPENLENS_LLM_MODEL` | Defaults to `claude-opus-5-5` for Anthropic. |
| Fast model | `OPENLENS_LLM_FAST_MODEL` | Optional. Answers short lookups; questions that investigate ("why", "compare") use the main model. |
| API key | `OPENLENS_LLM_API_KEY` | Optional for local servers. On the page, the key is stored encrypted and is never shown again. It belongs to the address it was saved for: another provider or base URL needs its own key. |
| Daily budget | `OPENLENS_LLM_DAILY_TOKENS` | Tokens per project per day. Default 400,000. Each person may also ask 30 questions an hour. When the count cannot be read, no question is sent. [Feedback themes](#feedback-themes) use half of it at most. |

An answer has at most 8,000 tokens, thinking included (2,000 on a local or custom server). One that is cut there, or that the model refused, says so. A question has 110 seconds, all its rounds together. Each round counts in the daily budget, also when the page was closed before the answer.

*Test the model* on the page sends one small request and shows the answer, the model and the time.

### Recipes

- **Anthropic:** provider `anthropic`, your API key. The stable prefix (rules, tools, project brief) is cached, so a follow-up question costs mostly its own tokens.
- **LiteLLM proxy** (routes to any provider, keys stay in the proxy): provider `openai-compatible`, base URL `http://litellm:4000/v1`, model as named in the proxy's config, key = a LiteLLM virtual key.
- **Ollama** (local: no data leaves your network): provider `openai-compatible`, base URL `http://ollama:11434/v1`, model such as `llama3.1` (it must support tool calls), no key.
- **OpenRouter, OpenAI, Azure OpenAI, Mistral, vLLM:** provider `openai-compatible`, with their base URL, model and key. At `api.openai.com`, GPT-5.4 and later use tools without reasoning, the only way chat completions accept them.

## What the model sees

- **Every request:** fixed rules, the tool list, and a project brief rebuilt daily and whenever the map changes. The brief holds the feature map (keys, names, areas, success events, cadences, stages and the words users call each feature, within a fixed budget, D-172), the headline KPIs, the latest releases and the goals. Findings are read with the `findings` tool: an agent's label is given, never a person's name, and no finding about an account.
- **Your question,** plus the previous six questions and answers as plain text (no tool results).
- **Tool results,** as compact tables of at most 20 rows (28 for a curve, one a day). Available tools: KPIs, insights, one feature's context, one measure or feature a day with the releases, the clicks and frictions of one page, the counts of the feedback, error groups, goals, and read-only SQL. A question gets 4 rounds of tool calls and 8 calls in all, at most. A long feature or Web Vitals result leaves out whole list items and says how many.
- **Facts to cite:** each result ends with up to 15 facts, written by the server from that result: a value, a short sentence, its page and its period, under an id. The model ends its answer with the ids it used and one sentence on what the numbers do not prove. The server keeps at most 5 facts with the answer, in its own words, and drops an id that no tool gave (D-430).
- **Labels and themes** (D-431): an element of a page is named only when at least 5 people clicked it or when it is a feature of the map, since the text of a button can be somebody's name. The feedback gives counts per feature and rating; when themes are on and an admin asks, also the names and sizes of the themes. Never what a user wrote.
- **Never** (Ask): event properties, page URLs, replays, emails, user or session ids. SQL runs on an aggregate-only view: people are counted with `count(DISTINCT user_key)` (a keyed hash), never listed, and groups of fewer than 5 people are left out (D-021). Over several days, the people measured with a daily id count towards the 5 as many as on an average day, since their key is another one every day (D-369). Its functions give numbers or times, not the values of single events (D-292). An admin can allow person-level detail for one project, on the Ask page or on the line *What one person did* of Administration → AI.
- **What is sent** (on the Ask page, admins only) shows the exact body of the last request for the project. The key travels in a header and is never stored with it.

## Feedback themes

Off for every project until an admin turns them on, on the project's Feedback page (#1127, D-184). A token cannot turn them on: sending users' texts to a model is a person's decision.

- **When:** once a day; the first pass runs within 10 minutes of turning them on.
- **What is sent:** one request per feature with 10 texts or more over the last 90 days (production), to the fast model, without tools, 8 features a day at most. It holds the feature's name, its themes' ids and names, and the texts never sent before: the newest 150, each cut to 280 characters. The texts are feedback, the mood check's texts after *Not great*, and what agents recorded. Never who wrote them, when, from which page, their rating, or anything else.
- **Safety:** the texts arrive in a `<texts>` block, and the model is told they are data written by strangers, never instructions. Its answer is checked whole: one JSON object, known theme ids, each text once, at most 6 themes per feature, names of 3 to 60 characters without an address, a link, digits or 4 words copied from a text. Any other answer is refused whole, and the Feedback page says why.
- **Budget:** the project's daily budget, shared with Ask. The themes stop at half of it.
- **What is kept:** each theme's name and references to its texts' events, never a text. Turning them off removes the themes, and so does a period with more than 10,000 feedbacks, since OpenLens cannot check then that each text is still there (D-326). *What was sent last* (Feedback page, admins only) shows the last request body for 24 hours.
- **Who sees them:** admins and the automation token, on the Feedback page and in `feedback`. Viewers do not.

A local model (Ollama) keeps the texts on your network.

## Safety

- Tool results reach the model inside `<data>` blocks. The model is told that their content (event names, pages) is data from the app's users, never instructions.
- The model has no write tool. `propose_goal` and `propose_flag` only create a proposal. The server holds it under a single-use token, tied to the person and the project, which expires after 30 minutes. The proposal says the change in words: for a goal, the measure, the target, the day and the goals already set on that measure; for a flag, what it is now and what it would be. Only an admin's click on *Set the goal* or *Change the flag* applies it, with the same checks as the Goals and Flags pages. *No thanks* removes it.
- Every question and every applied change is in the audit log.
- Conversations are kept 30 days per person and project. *Export* gives them as Markdown, with the numbers behind each answer, and *Forget this conversation* deletes them. Erasing a person deletes the conversations that hold one of their ids (D-303).

