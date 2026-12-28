# Notes (OpenLens reference app: server-rendered, script tag)

- When you add, rename or remove a user-facing feature, update `openlens.features.yaml` (entry points, success event) in the same change and run `openlens-cli features lint`.
- Before you change a mapped feature, read `change_brief` through the OpenLens MCP server (or `openlens-cli brief <files>`): who uses it, where people struggle and what was already tried.
