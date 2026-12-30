# Development

## Requirements
- Rust stable (pinned by `rust-toolchain.toml`)
- Optional: `cargo-deny` (CI always runs it; `cargo xtask ci` says when it skipped it)
- Node 22+ for `sdk/js` (only to rebuild the SDK; the built file is committed)

## Everyday commands
```sh
cargo xtask ci          # the full gate
cargo xtask layers      # layering only
cargo run -p openlens   # OPENLENS_ADDR=0.0.0.0:8686 by default
cargo xtask demo ./data # 300 synthetic users with planted patterns, to look at Home
OPENLENS_DATA_DIR=./data OPENLENS_ADMIN_TOKEN=demo-admin-token-for-local-use-only cargo run -p openlens  # then log in with "demo-admin-token-for-local-use-only"
cargo xtask demo-site ./demo   # the same data as a static, read-only site (builds and starts the server; replays not included)
cargo build --profile perf -p openlens   # optimised, no LTO: use for timing (debug is ~5x slower)
cargo xtask bench http://127.0.0.1:PORT KEY   # ingestion load test, see docs/benchmarks.md
cargo xtask disk-use ./data   # what a data dir takes on the disk, by folder and by event column (stop the server first)
```

## CI
- **PR gate** (5 minutes at most, so active development never waits longer): `cargo xtask ci` in four jobs at the same time (`cargo xtask ci --checks`, and a third of the tests in each of the three others), the SDK build, size budget and freshness, the RustSec advisories, and shellcheck of the deploy scripts. Nothing heavier runs on a pull request or on a push to `main`.
- **Heavy tests:** the equivalence tests that roll up every closed day are `#[ignore]`d with a reason; `cargo xtask ci --heavy` runs them too (`--include-ignored`), nightly and on release tags. A test over 30 seconds goes there too, and leaves a shorter version of itself in the PR gate.
- **Heavy pipelines: release tags (`v*`), nightly and on demand** (`gh workflow run ci.yml`, `k8s.yml`, `deploy-recipes.yml`):
  - the browser e2e;
  - the chart on kind (`k8s.yml`);
  - the self-hosting recipes in containers (`deploy-recipes.yml`);
  - every dashboard page in Chromium, light and dark, under the real CSP, which fails on any console error;
  - the reference apps in `examples/`, which must reach a green `verify`.
- The screenshots are in the `dashboard-screens` artifact: `gh run download <run-id> -n dashboard-screens`.

### Source checks in `cargo xtask ci`
Besides fmt, clippy, tests, layers and cargo-deny, the gate runs checks that read the source; each one also runs alone:
- `cargo xtask env-docs`: every `OPENLENS_*` variable the server reads is in `docs/configuration.md`.
- `cargo xtask file-length`: no Rust file above 1,000 lines.
- `cargo xtask sql-guard`: quotes in SQL are escaped by `openlens-sqlgen` only.
- `cargo xtask server-sql` (D-058): no SQL in `crates/server/src`. A string literal that reads like a query, in any case (`select … from`, `insert into`, `update <name> set`, `delete from`, `with <name> as (`), fails it with its file and line; prose such as "Select a project from the list" does not. Comments and `#[cfg(test)]` code are not checked. Move the query into the engine (`crates/engine`, as a command when it is an action someone takes, else a plain function, often in `reads.rs`) and call it from the server. Files still being moved are listed in `ALLOWED` in `xtask/src/server_sql.rs`; an entry with no SQL left fails the check, so remove it in the same change.

### MCP parity
Every engine command (`openlens_engine::commands::REGISTRY`) must be reachable from MCP (rule 10). The test in `crates/agentkit/src/mcp_parity.rs` (`cargo test -p openlens-agentkit mcp_parity`, D-058) compares the registry with the tools `openlens-cli mcp` lists, through three lists in that file: `TOOL_OF` maps each command to the tool that runs it (names differ, and one tool may run several commands), `PENDING` lists commands with no tool yet, and `NOT_COMMANDS` lists tools whose logic is not a command yet (`sql` is the raw SQL escape hatch). A new command fails the test until it gets a tool or a `PENDING` entry, a new tool until it is mapped or listed, and an entry that names nothing fails too. Adding a tool for a pending command means moving it from `PENDING` to `TOOL_OF`. Every tool is also in exactly one profile (D-115): add a new tool to `PRODUCT_TOOLS` or `OPS_TOOLS` in `crates/agentkit/src/mcp_profile.rs` (or `EVERY_PROFILE` for the entry point), or the parity test fails. The tools live in `crates/agentkit` (#780), generic over its `Api` trait; `openlens-cli mcp` serves them with its HTTP client.
- **SDK bundle** (`sdk-bundle.yml`): on a pull request from a branch of this repository that changes `sdk/js`, rebuilds the committed browser bundle (`sdk/js/dist`) and pushes it to the branch when it differs, so nobody builds it locally. The npm packages run in a job that can only read; a second job, which runs none of them, commits the result. Pushed with `RELEASE_TOKEN`, the commit starts a new CI run; with the workflow token it does not (push any commit to re-run).
- **Image** (`release.yml`): Docker build, compose, smoke test, then publish to GHCR. It runs nightly, on tags, on demand, or when packaging changes.

## Coverage and mutants

`coverage.yml` (#313) measures line coverage on every push to `main` and on demand (`cargo llvm-cov`). The job summary has the table per crate, with `engine` and `storage` first, and the JSON is an artifact. It reports only: a floor will be set once the numbers are known. Every Sunday, `cargo mutants -p openlens-engine` lists the code changes no test catches in one rolling issue, *Surviving mutants (engine)*.

## Crash test

`cargo xtask crash` proves durability (#331). It starts the real server (`target/debug/openlens`, so build it first; `--bin` for another), ingests batches with known uuids, SIGKILLs the server at seeded random intervals and restarts it. It resends every batch that got no 200, as the SDK does. At the end it reads the stored uuids back through the SQL API. It passes when no acknowledged event is missing, none is stored twice, and the run reached its kill count:

```sh
cargo build -p openlens
cargo xtask crash                          # 5 minutes, at least 50 kills
cargo xtask crash --secs 60 --kills 10     # quick local run
cargo xtask crash --seed 1234              # replay a failure (the seed is in its report)
```

It prints a JSON report. On failure, it keeps the data directory and the server log in the temp directory. The run does not shorten the 10-minute compaction interval (no setting, D-014), so a 5-minute run never kills the server during a compaction.

## Fuzzing

`fuzz/` holds coverage-guided targets for what strangers send (#299): `capture_batch` (a `/capture` body after decompression), `feature_map` (a pushed map), `error_stack` (a browser stack) and `page_url` (URL cleaning). It is not a workspace member; it needs a nightly toolchain and `cargo-fuzz`:

```sh
cd fuzz
cargo run --bin seed                                   # corpus from crates/testkit's hostile inputs
cargo +nightly fuzz run capture_batch -- -max_total_time=600
```

A crash leaves its input in `fuzz/artifacts/<target>/`. Fix it, and add that input to `crates/testkit` (rule 27).

## Docker
```sh
docker compose up --build    # http://localhost:8686/healthz
```
The healthcheck lives in `docker-compose.yml`, not in the Dockerfile: some platforms read it only from the compose file.

## Releasing

Agents: the [`release` skill](../.claude/skills/release/SKILL.md) is the checklist (release now, hold, notes, hotfix, done, roll back).

OpenLens follows [SemVer](https://semver.org) and keeps a [CHANGELOG](../CHANGELOG.md) in the Keep a Changelog format. Every merged change adds its line under `Unreleased`. A change that asks the operator or an app to act starts with **Breaking:** and links [the stability policy](stability.md).

**The release train** (`.github/workflows/release-train.yml`, #197) cuts stable releases by itself every Tuesday at 06:17 UTC. It only tags: nothing is committed to `main` and no PR is opened (#808, D-140). It releases the next version (`scripts/release/next-version.sh`: the next minor after the last stable tag, or a higher version that a PR set in the `Cargo.toml` workspace, for a major release for example), on **the commit that the last full CI run on `main` tested**: the nightly, or a run of `ci.yml` started by hand on `main`. What was merged after that run waits for the next one. It releases when:
- that CI run is green, and the last image run of the same commit too (the nightly's, or the one of its build release);
- `[Unreleased]` has entries that the last release did not have;
- no open issue is labelled `release-blocker` or `release-hold` (`release-hold` is the brake).

It then tags that commit as it is (branch protection only takes PRs on `main`; tags are free) and starts the publish, image, chart, npm and screenshots workflows. Everything that names the version is made from the tag at publication:
- the builds set their version from the tag (`scripts/release/set-version.sh`: the Cargo workspace and the npm SDKs) and check that `openlens-cli --version` and `GET /version` say it;
- the chart is packaged with the tag's version, and the plain Kubernetes manifests, the Swarm stack and the Coolify template of the release are attached to it (`scripts/release/deploy-files.sh`);
- the notes are the `[Unreleased]` entries added since the previous release (`scripts/release/unreleased.sh`), or `docs/releases/vX.Y.Z.md` when a PR added it, and the GitHub release names the version. `CHANGELOG.md` on `main` keeps a single `[Unreleased]` section for everything after v0.11.0: the GitHub releases are the per-version record.

Run it by hand from the Actions tab: `dry_run` (on by default) only reports what it would do, with the commit and how many newer commits are left out. To release the head of `main` now, first run `ci.yml` on `main`, and `publish.yml` with `snapshot` if the commit has no build release (a docs-only push makes none), and wait for `ci.yml` and the image of the build release to be green. After a stable release, **`screenshots.yml`** retakes the README and site images on demo data (`scripts/e2e/readme-shots.mjs`, 1440×900 ×2 and a phone, optimised with oxipng) and attaches them to the release, then rebuilds Pages, which serves the latest release's images (the README shows them from the site): no commit and no PR on `main` (#808). Run by hand with a tag, it refreshes that release's images; without one, it only keeps them as the `readme-shots` artifact. Each view waits for its content, the fonts and the icons, and the run fails on a page that is missing, still loading or shows an alert; a new view is one line in `VIEWS`. The site references them as `name.png?v=<hash>` (`scripts/site/stamp.py`, at build time), so browsers and the Pages CDN fetch a new picture under a new URL. `docs/img` on `main` is only the fallback for a release without attached images. The release summary's *Images* row compares what the site serves with the release's images. The run summary lists the images that changed against the site (more than 0.5% of pixels beyond a 2% colour fuzz, so moving dates and counts on demo data are ignored). The same run also keeps the **`audit-shots`** artifact for UX reviews (`scripts/e2e/audit-shots.mjs`, 30 days): every dashboard page full-length, desktop plus four on a phone, first on the demo as it comes, then again (`-done`) once a feature map is pushed and the app address is set, with `report.json` (words, long help text, empty cells per page). It is never published and a failure only warns.

**Notes draft** (`release-notes.yml`, Mondays 15:43 UTC): when the next version has no `docs/releases/vX.Y.Z.md` and `[Unreleased]` has new entries, an issue *Release notes for vX.Y.Z (draft)* holds a draft in the house template, made from the CHANGELOG (`scripts/release/draft-notes.sh`, no LLM). To publish your own notes, reword it and add it as `docs/releases/vX.Y.Z.md` in a PR before Tuesday. Without it, the notes come from the CHANGELOG.

**Release summary** (`release-summary.yml`): an hour after tagging, the train starts a check of every part of the release (`scripts/release/summary.sh`): the GitHub release and its assets, the publish, image and chart runs, the packages on npm and PyPI, the image on GHCR, the site naming the version, and the reference instance's `GET /version` when the `OPENLENS_PROD_URL` repository variable is set. It is the run summary, and an issue when a part is missing: a run that did not start or is not over counts as missing. Run it by hand with any tag.

**A release by hand (vX.Y.Z)**, for a hotfix or when the train is held:
1. For a minor or major release, add `docs/releases/vX.Y.Z.md` (highlights, install, breaking changes, known limits, thanks) in a PR. For a hotfix of an older minor, branch `release/X.Y` from its last tag, cherry-pick the fix, and add a `## [X.Y.Z] - date` section to that branch's CHANGELOG (the notes use it). A tag runs the workflows of its own commit, so also take the current ones: `git checkout origin/main -- .github/workflows/release.yml .github/workflows/publish.yml .github/workflows/npm.yml`. The hotfix then moves only its minor's channel: `latest` (image, GitHub release, npm) and the major channel stay on the highest version, and npm gets it under the dist-tag `release-X.Y`.
2. Tag the commit: `git tag -a vX.Y.Z -m "OpenLens vX.Y.Z" && git push origin vX.Y.Z`. No version to edit: the builds take it from the tag.
3. A tag pushed by a person starts, with nothing more to do:
   - `release.yml`: the image `ghcr.io/philippe-arnd/openlens:vX.Y.Z` (also `X.Y.Z`, and the channels it moves: `X.Y`, `X` and `latest`): a tag on the image already tested for this commit, or an image built and smoke-tested (see *The image of a release* below);
   - `k8s.yml`: the chart, installed on kind, then pushed to `oci://ghcr.io/philippe-arnd/charts/openlens`;
   - `publish.yml`: the GitHub release, with the notes (plus a *Full changelog* link), the Linux binaries, the SDK bundles, the chart, the deploy files and `SHA256SUMS`;
   - `npm.yml`: `@openlens-obs/web` and `@openlens-obs/node` at the tag's version (public repository only).

**The image of a release** is the one of its build release (D-490). When the last image run of `vX.Y.Z-YYMMDD-sha`, on the same commit, is green, `release.yml` puts the tags of `vX.Y.Z` on that image: same digest, no build. `scripts/release/tested-image.sh` decides. It reads the run, the platforms, the provenance and the labels, and the image is built as before when any of them is missing or wrong: a hotfix of an older minor, a build release still running, a red one. The run summary says which, and why. The script changes nothing, so `scripts/release/tested-image.sh vX.Y.Z <full commit>` answers in advance, and so does a dry run of the train. To get a new build anyway, run `release.yml` on the tag with `fresh_base`.

**Upgrades are checked** before any image is published: `scripts/upgrade-check.sh <last release image> <new image>` (run by `release.yml`) writes data with the last release, reads it back with the new image, then goes back to the last release (a rollback) and reads it again. A change that has to rewrite stored data needs its own migration and a CHANGELOG *Changed* entry.

**Build releases.** Every push to `main` that changes code publishes a build release named **`vX.Y.Z-YYMMDD-sha`**: `X.Y.Z` is the next release (`scripts/release/next-version.sh`), `YYMMDD` the UTC date, `sha` the commit (for example `v0.2.0-261122-a1b2c3d`). It is a valid SemVer pre-release of `X.Y.Z`, so npm, Helm and image tags accept it.
- It is marked *pre-release* until `vX.Y.Z` itself is tagged, and it is not published to npm.
- It has the same assets as a release, with the `Unreleased` entries since the previous build as notes and a *Full changelog* link to the previous build.
- The image `ghcr.io/philippe-arnd/openlens:vX.Y.Z-YYMMDD-sha` and the chart are published for it too.
- A newer push cancels an older build that is still running. Docs-only pushes make no build.
- *Release* → *Run workflow* with `snapshot` ticked makes one now.

**Re-attach assets** to an existing tag: run *Release* by hand with `tag` set.

**npm, once.** The packages live in the npm organisation `openlens-obs` (`openlens` was taken). `npm.yml` publishes with npm trusted publishing (OIDC, with provenance) and no npm token is stored in the repository (#670). npm sets a trusted publisher only on a package that exists, so the very first version of each package is published once by hand by an owner of the organisation (`npm login`, then `npm publish --access public` in `sdk/js` and in `sdk/node`, at a release tag). Then, on npmjs.com, in each package's *Settings*, add a *trusted publisher*: GitHub Actions, owner `Philippe-arnd`, repository `OpenLens`, workflow `npm.yml`, no environment. Every later tag publishes from CI.


## Maintenance on autopilot (M9)

Nobody should have to babysit dependencies:
- **Renovate** (`renovate.json`) opens grouped PRs every Monday morning, Paris time, and security fixes at once. DataFusion, Arrow and Parquet move together; the other non-major Cargo updates, the npm ones and the GitHub Actions each come as one PR (a 0.x minor of a crate comes apart, since it is reviewed). New releases wait 3 days before they are proposed.
- **Auto Merge** (`.github/workflows/auto-merge.yml`, the shared `reusable-auto-merge.yml`) merges a Renovate PR once `cargo xtask ci`, `sdk` and the RustSec check are green, and the browser e2e too when it ran. A failing PR gets one issue labelled `renovate-ci-failure`, closed when the PR is fixed. A major update, including a 0.x minor of a crate, gets the `major-update` label and waits for a person or an agent.
- **Lockfile maintenance merges itself too** (#349): the weekly `Cargo.lock` refresh goes through the same gate, after the 3-day wait. A signed image or binary proves where it was built, not that each transitive update was read; the defences are the wait, RustSec on every PR and nightly, `cargo deny` licences, and the stable tag, which still needs the release train's checks. A human review there would put a person back in a loop M9 removes.
- **RustSec and GitHub advisories:** `cargo deny check advisories` runs on every PR and nightly, and in the same job `scripts/ci/osv_check.py` asks [OSV](https://osv.dev) about every locked crate and `sdk/js` package, failing on a GitHub advisory (GHSA) that RustSec does not carry; `deny.toml`'s ignores apply to it too, by id or alias. On `main` it keeps one `security-advisory` issue open while it fails. An ignore in `deny.toml` needs its reason, and `advisory-ignores.yml` checks every ignored advisory again on the 1st of each month: one that now has a fix opens an issue (#196).
- **A red `main`** (push, nightly or on demand) keeps one issue labelled `main-broken` open: a new failure comments on it, and CI closes it once every job it lists has passed again (#200). A first attempt that fails is re-run once, failed jobs only, by `flaky.yml`, and only the second attempt files `main-broken`. A job that failed and then passed on the same commit is flaky: it gets a comment on the one open `flaky` issue (opened if needed), for a fix of the cause, never a retry or an `#[ignore]`.
- **Self-healing routine** (#200, D-045): a scheduled agent reads the `security-advisory`, `main-broken`, `renovate-ci-failure` and `flaky` issues and opens a fix PR for each, which a person merges. Its prompt and limits are [docs/agents/self-healing.md](agents/self-healing.md); it stays off until its identity is set up (#243).
- **Monthly rebuild** (`rebuild-stable.yml`, #201): on the 3rd of each month, the image of the highest stable version is built again from the same code, on that day's version of its base image rather than the digest the Dockerfile pins, so that OS security fixes reach installs between two releases. It passes the same smoke and upgrade checks before it is published. An older release, whose own `release.yml` has no `fresh_base` input, is rebuilt on the base image it pins. The rebuilt image has a digest of its own.
- **Self-hosting recipes** (#486): `deploy-recipes.yml` runs the systemd unit in a Debian 12 container with systemd, the Compose file of `docker.md` with `openlens-compose-update` (update, and a crashing image rolled back), and the Swarm stack (update and rollback), nightly on the `edge` image and on changes to `deploy/`. The Nix package and its NixOS module are evaluated there, not built (`scripts/ci/nix-eval.sh`). What it cannot play (a release that fails after an upgrade, Nomad, the version of the Nix package) is tested with commands that stand in for the real ones, in `scripts/tests/`, like the release scripts: `cargo xtask ci` runs them, and so does `for t in scripts/tests/*.sh; do bash "$t"; done`.
