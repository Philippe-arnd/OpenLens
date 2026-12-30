# Alert channels: formats, headers and the signed JSON body

An alert channel (D-128, #800) is a webhook address or an ntfy topic, set for the instance (Administration → Alerts) or for one project (its *Alerts* tab). Each channel sends in its **format**, detected from the address unless you pick one.

## Formats

| Format | Address to paste | Detected from | What is sent | Key |
|---|---|---|---|---|
| `slack` | the incoming webhook URL | `hooks.slack.com`, `hooks.slack-gov.com`, a Discord URL ending in `/slack` | `text` (the notification's fallback) and blocks: a header and a section | none |
| `discord` | the webhook URL | `discord.com/api/webhooks/…` | one embed: title, description, colour (red open, green resolved, blue test), timestamp | none |
| `teams` | the URL of a Teams *Workflows* webhook trigger | `*.logic.azure.com` | a message with one Adaptive Card (title and text) | none |
| `google_chat` | the space's incoming webhook URL | `chat.googleapis.com` | `text` | none |
| `mattermost` | the incoming webhook URL (Mattermost or Rocket.Chat) | a path starting with `/hooks/` | `text` | none |
| `telegram` | `https://api.telegram.org` (or your own Bot API server) | `api.telegram.org` | `sendMessage` with the chat id, plain text, no link preview | the bot token (required), plus the **chat id** |
| `ntfy` | a topic name (on ntfy.sh) or an `https://` topic URL on any server | a topic name, or a host starting with `ntfy.` | the text as the body, `Title` and `Priority` headers | an access token (optional), sent as `Authorization: Bearer …` |
| `generic` | any `https://` URL | anything else | the OpenLens body below | a signing key (optional, 16 characters or more) |
| `pagerduty` | `https://events.pagerduty.com/v2/enqueue` | `events.pagerduty.com` | Events API v2: `trigger`, then `resolve` on the same `dedup_key`; alerts only, see *Incidents* | the integration's routing key (required) |
| `opsgenie` | `https://api.opsgenie.com` or `https://api.eu.opsgenie.com` | those hosts | Alert API: create under an alias, then close by that alias; alerts only, see *Incidents* | an API key (required), sent as `Authorization: GenieKey …` |

Long texts are cut to each service's published limits. Words that come from the app, such as an error's message, make no mention and no named link in Slack, Discord, Teams, Google Chat, Mattermost or Telegram: an invisible space after `<`, `@` and `]` keeps them as text.

**Incidents.** PagerDuty and Opsgenie get the same key for an alert and its resolution: `openlens.<project>.<rule>` (anything but letters, digits, `-`, `_` and `.` becomes `-`). The severity is `critical` for *down* and an expired certificate, `info` for a test, a breached goal guardrail, planned maintenance and an announcement, `warning` otherwise, alert rules included (Opsgenie: P1, P5, P3); a channel's routing reads the same scale.

These two services page a person, so only an alert opens an incident there (D-277):

- Planned maintenance, an announcement and what a standing order did are not sent to them: no later message would close the incident. Add another channel for these.
- A channel's **test** sends the event that closes `openlens.<project>.test`. It checks the address and the key, pages nobody and shows nothing in the tool.
- A new error, announced by an alert rule on new errors, has no end: close its incident by hand.

## Headers

Every channel may send up to 5 extra headers, typed one per line as `Name: value`: `Authorization: Bearer …`, or `Authorization: Basic …` followed by the base64 of `user:password`. `Host`, `Content-Type`, `Content-Length`, `Transfer-Encoding`, `Connection` and `X-OpenLens-Signature` are OpenLens's own and refused.

## Secrets

The address, the key and the header values are stored and never shown again: pages, the API, MCP, the audit log and error texts show the address masked, whether a key is set, and the header names. Only a person sets a key or headers (in the dashboard, or with the API): the MCP tools refuse them, and so will approval requests (#804). To change one, type the new value; to remove it, tick *Remove*. They belong to the server they were given for: moving the channel to an address on another server asks for them again, or to remove them.

An instance channel serves several projects. Someone limited to some of them sees its deliveries and routing for those only.

## The generic body, version 1

`POST`, `Content-Type: application/json`:

```json
{
  "version": 1,
  "state": "open",
  "project": "journal",
  "rule": "down",
  "incident": "openlens.journal.down",
  "severity": "critical",
  "title": "🔴 Journal is down",
  "body": "https://journal.example/health: HTTP 502",
  "at": "2026-11-29T10:00:00Z",
  "text": "🔴 Journal is down\nhttps://journal.example/health: HTTP 502",
  "content": "🔴 Journal is down\nhttps://journal.example/health: HTTP 502"
}
```

| Field | Meaning |
|---|---|
| `version` | `1`. A change that removes or renames a field raises it; new fields may appear without a new version, so ignore the ones you do not know. |
| `state` | `open` when the alert starts, `resolved` when it ends. A check that is switched off or removed meanwhile ends its alert in OpenLens without a message: close it in your tool. |
| `project` | The project's id; empty for a test of an instance channel. |
| `rule` | What raised it: `down`, `cert`, `cert_expired`, `budget_spent`, `test`, or a prefixed one (`rule:<key>` for an alert rule, `job:<slug>:failed` or `:missed`, `guardrail:…`); a monitored environment's rules read `env:<env>:<rule>`. |
| `incident` | The same for an alert and its resolution. |
| `severity` | `critical`, `warning` or `info`. |
| `title`, `body` | The message, as people read it. |
| `at` | When it was sent (RFC 3339, UTC). |
| `text`, `content` | The title and the body on two lines: what every webhook received before formats existed, kept so a receiver written for it keeps working. |

### Signature

With a signing key, the request carries:

```
X-OpenLens-Signature: t=1764410400,v1=5d41…
```

`t` is the time of sending in Unix seconds, `v1` the hex HMAC-SHA256, with the key, of `t`, a dot, then the raw body: `HMAC-SHA256(key, "1764410400." + body)`.

To check it:

1. Read `t` and `v1` from the header.
2. Refuse when `t` is more than 5 minutes from your clock: a replayed request.
3. Compute the HMAC over `"<t>." + the raw body bytes` (before any JSON parsing) and compare it with `v1` in constant time.

A test vector: the key `a-signing-key-of-32-characters!!`, `t` = `1700000000` and the body `{"version":1}` give `v1=b3ac99ba8073be75dc4efad907f9419a120b059c0845704ed3d3e0d08b87730c`.

## Retries

A 5xx or no answer is tried again after 1 then 4 minutes; a 4xx is not. Each channel keeps its last 20 attempts (D-128), and each project its last 20 alert emails, without any address: `GET /api/projects/{project}/alerts` says in `email_delivery` how the last one went.
