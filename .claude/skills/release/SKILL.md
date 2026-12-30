---
name: release
description: Cut, hold, hotfix, check or roll back an OpenLens release. Use when asked to release, to write or edit release notes, to stop Tuesday's train, to ship a hotfix on an older minor, or to check that a release is really out.
---

# Releasing OpenLens

Releases are automatic. Act only when a person asks, and prefer the
train over doing it by hand. Rules of the repository (AGENTS.md) apply:
PRs only on `main`, no deploy of a production instance without the owner.

## How a release happens by itself
Every Tuesday at 06:17 UTC, `.github/workflows/release-train.yml` releases
the next version (`scripts/release/next-version.sh`: the next minor after
the last stable tag, or a higher `Cargo.toml` version set by a PR) on the
commit that the last full CI run on `main` tested (the nightly, or `ci.yml`
run by hand), not on the head of `main`. It does so when that run and the
last image run of the same commit are green, `[Unreleased]` in
`CHANGELOG.md` has entries the last release did not have, and no open issue
is labelled `release-blocker` or `release-hold`. It only tags and
starts `publish.yml`, `release.yml`, `k8s.yml`, `npm.yml` and `pypi.yml`: no commit
and no PR on `main` (#808, D-140). The builds take their version from the
tag. After the release is published, `screenshots.yml`
attaches the README and site images to the release (no PR), and
`pages.yml` rebuilds the product page with them.

## Ask: "release now" / "what would be released?"
1. `gh workflow run release-train.yml -f dry_run=true`, then read its notice: it says why it would or would not release, at which commit, and how many newer commits on `main` are not in it.
2. To take the head of `main`: `gh workflow run ci.yml --ref main`. If its commit has no build release `vX.Y.Z-YYMMDD-sha` (a docs-only push makes none), also `gh workflow run publish.yml --ref main -f snapshot=true`. Wait until `ci.yml` and the `Image` run of the build release are green, then do step 1 again: it also says whether the release takes that image or builds one.
3. To release now: `gh workflow run release-train.yml -f dry_run=false`.

## Ask: "hold the release"
Open (or label) an issue with `release-hold` and say why. Remove the label to let the next Tuesday go. Use `release-blocker` for a bug that must be fixed first.

## Notes
- Patch release: the `[Unreleased]` entries added since the last release are the notes. Nothing to write.
- Minor or major: add `docs/releases/vX.Y.Z.md` in a PR before Tuesday, in the house style of the existing files there: a one-sentence promise in bold, *Upgrade now if…* when a bug fix matters, Highlights (bullets, one idea each), *Changes in behaviour*, *Install or upgrade*, *Known limitations*. Plain words, short sentences, no marketing superlatives, no analytics vendor names (clean room).
- Every merged change already adds its line under `[Unreleased]`; the notes regroup those lines, they do not invent new claims.
- A draft arrives by itself on Monday (`release-notes.yml`, issue "Release notes for vX.Y.Z (draft)"): start from it, and add the file in a PR. `scripts/release/draft-notes.sh X.Y.Z` prints the same draft locally.

## Hotfix on an older minor
1. `git checkout -b release/X.Y vX.Y.Z` (the last tag of that minor), cherry-pick the fix, add a `## [X.Y.(Z+1)] - date` CHANGELOG section (the notes use it). No version to edit: the builds take it from the tag. A tag runs the workflows of its own commit, so bring the current ones: `git checkout origin/main -- .github/workflows/release.yml .github/workflows/publish.yml .github/workflows/npm.yml`. With them the hotfix moves only `:X.Y`; `latest` and the major channel stay on the highest version.
2. Push the branch and tag `vX.Y.(Z+1)` on it, with the Go SDK tag `sdk/go/vX.Y.(Z+1)` on the same commit, both in one push (`git push --atomic origin vX.Y.(Z+1) sdk/go/vX.Y.(Z+1)`). The same goes for a pre-release tag pushed by hand. The train does this by itself. A tag pushed by a person starts the workflows; one pushed with a workflow token starts nothing, then run *Release* (`publish.yml`) with `tag` set, and `release.yml`, `k8s.yml`, `npm.yml` and `pypi.yml` (with `dry_run=false`) on the tag.

## A release is done when
- the tag `sdk/go/vX.Y.Z` points at the same commit as `vX.Y.Z`, and `go list -m github.com/Philippe-arnd/OpenLens/sdk/go@vX.Y.Z` resolves it;
- the GitHub release `vX.Y.Z` exists, not a pre-release, with binaries, SDK bundles, chart and `SHA256SUMS`;
- `ghcr.io/philippe-arnd/openlens:vX.Y.Z` and `:X.Y` exist, and the `Image` run is green: its summary says whether it took the image already tested of the build release (same digest, `scripts/release/tested-image.sh`) or built one, and why;
- the chart `oci://ghcr.io/philippe-arnd/charts/openlens --version X.Y.Z` is published (`k8s.yml` green);
- the release has `openlens-k8s.yaml`, `openlens-coolify.yaml` and `openlens-swarm.yaml`, generated at publication on that tag (`scripts/release/deploy-files.sh`);
- the Pages site shows `vX.Y.Z`;
- the release has its screenshots (`*.png` assets, `screenshots.yml`) and the site serves them;
- `openlens-cli --version`, `GET /version`, the image label, the chart `appVersion` and the npm packages say `X.Y.Z` (the release builds check the first two);
- nothing was committed to `main` by the release.
Check with `scripts/release/summary.sh vX.Y.Z` (the train also runs it an hour after tagging, as `release-summary.yml`): every row ✅, or say which is not. Report what is missing instead of calling it done.

## Roll back
- Running installs follow `:X.Y` or `:latest`: point them back at the previous tag (`vX.Y.(Z-1)`); the data is compatible both ways within a minor (the upgrade check proves it), and the first start of a new version left a copy in `backups/upgrade/`.
- Never delete a published tag or image. Fix forward with a patch release.
- The Go proxy keeps a version forever once fetched, so `sdk/go/vX.Y.Z` cannot be moved. To withdraw a bad Go SDK version, add `retract vX.Y.Z // reason` to `sdk/go/go.mod` in the patch release.
