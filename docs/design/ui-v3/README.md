# OpenLens UI v3: calmer, lighter, easier

v2 gave OpenLens its visual language and v2.1 ordered the board around a PM's questions. v3 keeps both. It removes weight: fewer things on screen at once, actions behind discreet buttons, plain words, a phone layout that feels native, and the data we already compute turned into answers. Same direction as before: server-rendered HTML (maud), progressive enhancement, no framework.

- **Mockups:** the canvas "OpenLens UI v3 proposal", https://claude.ai/artifact/NmKPhEetYFsa2YUX2EcVPD. It holds desktop and phone, light and dark (the Tweaks switch). Numbers are sample values shaped like the demo data.
- **Plan and batches:** #1028.
- **Decisions:**
  - D-163: Lucide icons.
  - D-164: script budget 4 kB per file, 20 kB in all.
  - #1032 / D-161: the board reads the last 7 days with release markers.
  - #1033: tickets are filed by the agent, not by OpenLens.

---

## 1. Principles

1. **One thing to do per screen.** A page has at most one primary button. Everything else is a quiet button, a link or an item in a ⋯ menu.
2. **Show values, hide forms.**
   - A setting reads as a row: label, current value, *Edit*.
   - An add or create form lives behind a button and opens in a dialog on desktop and in a bottom sheet on a phone.
   - The form posts to the same route as today.
3. **Conclusions before numbers.**
   - A card says what happened in a few words ("Checkout errors since 18 Dec") and shows one number.
   - The evidence is one click away.
4. **Short copy.**
   - At most one help sentence under a page title.
   - Longer explanations go behind an ⓘ (the glossary popover).
   - No internal references (decision numbers, issue numbers, statistical method names) in the UI.
5. **Space, not boxes.**
   - Sections are separated by space and a 16 px heading.
   - Cards hold data that belongs together, never a single sentence.
6. **Every page works without JavaScript.** Scripts add comfort only (D-136, D-164): focus handling in dialogs, the Ctrl K / ⌘K palette, toasts, filters that apply as they change.

## 2. Look

### 2.1 Colour
- **The v1 palette is back, more joyful than v2.** v2 had folded the five colours into muted status tones. v3 brings back the logo's five hues as the accents:

  | Hue | Light | Dark | Used for |
  |---|---|---|---|
  | Violet (accent) | `#5b4ef0` | `#8f84ff` | links, focus, primary highlights |
  | Sky | `#2f8cf0` | `#58a8ff` | releases, information |
  | Mint | `#0e9f6e` | `#34c38f` | live, good news |
  | Sun | `#d99400` | `#f2b544` | things to watch |
  | Coral | `#e5486a` | `#ff6f8b` | things that broke |

- **Where colour goes:**
  - the menu stays neutral: its icons take the text colour, and the current item is marked by its raised white background;
  - every icon in a tinted square (tiles, focus cards, empty states) takes the hue of what it is about;
  - chips and badges use a tint of their hue.
  - The page stays light: colour marks things, it does not fill areas.
- **Text keeps the accessible status tones** (`--good`, `--warn`, `--bad`, `--info`, 4.5:1). Sun, sky and coral are too light to be text on white, so they colour icons, fills and tints only. The accent violet passes as text.
- **The logo is the v1 blob**: the conic colour blob with its v1 colours (`--logo-*`) and its organic shape. It is never redrawn as a circle, a monogram or a new mark.
- **Surfaces:**
  - the page background (`--bg`, a warm off-white) for the shell, the sidebar included;
  - `--surface` (white) for cards.
  - Cards are flat: a hairline and the faintest lift.

### 2.2 Type
System UI font (no web font, nothing to download).

| Use | Size | Weight |
|---|---|---|
| Page title (h1) | 24 px (`--step-4`) | 600, tracking −0.02 em |
| Lead card title | 20 px (`--step-3`) | 600 |
| Section and card title (h2) | 16 px (`--step-2`) | 600 |
| Sub-heading | 15 px (`--step-1`) | 600 |
| Body | 14 px | 400 |
| Labels, meta | 12.5 px, `--muted` | 400–500 |
| Big number in a tile | 22–26 px, tabular | 600 |

v2's 34 px page titles and 26 px lead titles read as shouting next to the data. v3 lets the numbers be the largest thing on a screen.

### 2.3 Icons
- **Set:** Lucide (D-163), 24 px grid, drawn at 16–18 px with a 1.75 stroke, `currentColor`, in one inline sprite.
- **Names:** our names stay the API (`board`, `release`, `alert`, `people`…).
- **Use:**
  - every navigation item, every quiet button and every empty state gets one;
  - text next to an icon carries the meaning, and the icon is `aria-hidden`;
  - an icon-only button has an `aria-label`.

### 2.4 Shape and space
- **Radii:**
  - 14–16 px for cards;
  - 8 px for buttons and fields;
  - pills for chips.
- **Spacing:**
  - 24–28 px between sections;
  - 12 px between cards in a grid;
  - 14–20 px inside cards.
- **Content width:** 1080 px for the content column, 880 px for settings pages.

### 2.5 Motion
Short transitions (150–200 ms) on dialogs, sheets, toasts and the drawer. All of them are off under `prefers-reduced-motion`.

## 3. Components and patterns

| Pattern | Rule | Where first |
|---|---|---|
| **Page header** | Title, one muted sentence, filters (environment, period) and at most one primary action on the right; ⋯ for the rest | every page |
| **Action dialog** | A quiet button (icon and verb) with `popovertarget`, opening a `<dialog popover>` that holds the existing form. On a validation error the server renders it open, with the error summary inside. On a phone it is a bottom sheet | Team › Invite, alert channels, tokens, share links, goals, maintenance, environments |
| **Summary row** | Label (180 px, muted), current value, *Edit* or *Add*. A single field edits in place; several fields open a dialog | project settings, Administration, profile |
| **Row menu ⋯** | One menu per table row for every action on that item; destructive items last, in red, each behind a confirm | team, channels, tokens, maintenance |
| **Small focus cards** | Icon in a tinted square, a title of a few words, one number with its unit, an arrow; four in a row (two on a phone); details on click | board › What to focus on |
| **Status strip** | One card, five cells: dot, label, state in one word, one line of detail | board |
| **Empty state** | One icon in a tinted square, one sentence, one button | every list |
| **Toast** | The flash message after a post, bottom of the screen, a few seconds; the page's banner stays the no-script fallback | after saving, testing, inviting |
| **Danger zone** | Last section of a settings page, red heading; typing the name only to delete a project or a member | settings, user page |

### Navigation
- **Sidebar** (240 px):
  - logo, then the project switcher, then the search field (one line: "Search", then the `Ctrl K` key);
  - the eight sections, with Project settings and Administration (admins) at the bottom;
  - the account row, with the collapse toggle beside it.
- **Collapsed:** a 64 px rail of icons with tooltips, kept in a cookie (#897).
- **Phone:**
  - a 56 px top bar with the title, Search and Menu;
  - the menu is a drawer from the left with 44 px targets.
- **Ctrl K / ⌘K palette:** it enhances *Go to…* with keyboard navigation over pages, actions and projects already rendered in the page. Without JavaScript, *Go to…* still works.

### Phone
- Touch targets of 44 px.
- Tables become stacked rows: the name, one number, one signal.
- Filters move to a bottom sheet.
- KPI tiles sit in two columns.
- Fields use 16 px text, so iOS does not zoom.

## 4. More from the data we already collect

The engine already computes these. The UI did not show them (inventory in #1028, batches D1–D8):
- **Replay, "What happened":**
  - the session digest as a short story and a list of moments you click to jump to;
  - frictions shown as markers on the timeline;
  - a friction count on every replay row.
- **Where people struggle:** friction groups across sessions on the board ranking, the Pages page and the feature page.
- **Feature health:** one verdict in words (*Healthy*, *Used but painful*, *Unused*, *Broken*) from adoption, errors, frictions, the speed of its pages and feedback. Slowness is explained by its cause.
- **Person:**
  - an *At risk* headline that says why;
  - plan history, first touch and lifecycle stage.
- **Board:**
  - *Since your last visit*;
  - an *Accounts at risk* tile.

Privacy limits stay the same (docs/privacy.md, D-015):
- Frictions and digests come from recordings, which are kept 30 days, so they read "last 14 days".
- Accounts with fewer than 3 users are never named.
- No recorded text is shown.

## 5. Batches

See #1028. B1 foundations (icons, tokens, this document) → B2 an action, not a form → B3 shell and phone → B4 feedback and polish → B5 links and copy → B6 per-page decluttering; D1–D8 data batches; #1033 tickets.
