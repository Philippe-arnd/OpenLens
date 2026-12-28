# Notes (OpenLens reference app: server-rendered, script tag)

- When you add, rename or remove a user-facing feature, update `openlens.features.yaml` (entry points, success event) in the same change and run `openlens-cli features lint`.
- Before you change a mapped feature, read `change_brief` through the OpenLens MCP server (or `openlens-cli brief <files>`): who uses it, where people struggle and what was already tried.
- `e2e/journeys.json` is the export of `openlens-cli journeys`, and `e2e/journeys.test.mjs` walks its paths. Refresh the spec when the map's success events or the pages change, and run `node --test e2e/journeys.test.mjs`.
