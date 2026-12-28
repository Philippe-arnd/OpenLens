# Tasks (OpenLens reference app: SPA, npm package)

- When you add, rename or remove a user-facing feature, update `openlens.features.yaml` (entry points, success event) in the same change and run `openlens-cli features lint`.
- Before you change a mapped feature, read `change_brief` through the OpenLens MCP server (or `openlens-cli brief <files>`): who uses it, where people struggle and what was already tried.
