#!/usr/bin/env bash
# Is there an image already built and tested for this release (#1520, D-490)?
# The build release vX.Y.Z-YYMMDD-sha of the same commit has the same code and
# says X.Y.Z inside (set-version.sh), so vX.Y.Z can be a tag on its image.
# It is taken only when all of this holds:
# - its last run of release.yml is over and green (smoke test, upgrade check,
#   signature and provenance included);
# - its image is for linux/amd64 and linux/arm64, and nothing else;
# - its provenance says that release.yml built this digest, at this commit,
#   for this build release;
# - its labels say this commit and vX.Y.Z.
# Anything else, an error included, is a reason to build: this script never
# fails for it, it says why. It only reads, so it can be run by hand.
# usage: tested-image.sh vX.Y.Z <full commit>   (gh signed in, docker buildx, jq)
# Prints one sentence, also added to the job summary. In a workflow, the
# output `digest` is the image to take, and it is empty when it must be built.
set -uo pipefail
tag="${1:?usage: tested-image.sh vX.Y.Z <commit>}"
commit="${2:?usage: tested-image.sh vX.Y.Z <commit>}"
repo="${GITHUB_REPOSITORY:-Philippe-arnd/OpenLens}"
image=ghcr.io/philippe-arnd/openlens

answer() { # digest or nothing, sentence
  echo "$2"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then printf '%s\n\n' "$2" >> "$GITHUB_STEP_SUMMARY"; fi
  if [ -n "${GITHUB_OUTPUT:-}" ]; then echo "digest=$1" >> "$GITHUB_OUTPUT"; fi
  exit 0
}
build() { answer "" "The image of $tag has to be built: $1."; }

[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || build "it is not a stable release"
[[ "$commit" =~ ^[0-9a-f]{40}$ ]] || build "'$commit' is not a full commit"

runs=$(gh run list -R "$repo" --workflow release.yml --commit "$commit" --limit 100 \
  --json headBranch,headSha,status,conclusion,createdAt,url) || build "GitHub does not list the image runs"
# The newest run of a build release of this version. A cancelled one says nothing.
run=$(jq -r --arg tag "$tag" --arg commit "$commit" '
  [.[] | select(.headSha == $commit and .conclusion != "cancelled")
       | select(.headBranch | startswith($tag + "-"))
       | select(.headBranch[($tag | length):] | test("^-[0-9]{6}-[0-9a-f]{7,}$"))]
  | sort_by(.createdAt) | last | select(. != null)
  | "\(.headBranch) \(.status)/\(.conclusion) \(.url)"' <<< "$runs") || build "the list of the image runs cannot be read"
[ -n "$run" ] || build "${commit::7} has no build release of this version"
read -r from state url <<< "$run"
[ "$state" = completed/success ] || build "the image run of $from is $state ($url)"

found=$(docker buildx imagetools inspect "$image:$from" --format '{{json .}}') || build "the image of $from cannot be read"
digest=$(jq -r '.manifest.digest' <<< "$found") || build "the image of $from cannot be read"
[[ "$digest" =~ ^sha256:[0-9a-f]{64}$ ]] || build "the image of $from has no digest"
# The SBOM of each platform is a manifest of its own, on "unknown/unknown".
platforms=$(jq -r '[.manifest.manifests[].platform | "\(.os)/\(.architecture)" | select(. != "unknown/unknown")]
  | sort | join(" ")' <<< "$found") || build "the platforms of the image of $from cannot be read"
[ "$platforms" = "linux/amd64 linux/arm64" ] || build "the image of $from is for '$platforms'"

gh attestation verify "oci://$image@$digest" --repo "$repo" --signer-workflow "$repo/.github/workflows/release.yml" \
  --source-ref "refs/tags/$from" --source-digest "$commit" --deny-self-hosted-runners > /dev/null \
  || build "the provenance of the image of $from does not verify"

for label in "revision $commit" "version $tag"; do
  got=$(jq -r --arg l "org.opencontainers.image.${label% *}" '[.image[].config.Labels[$l]] | unique | join(" ")' <<< "$found") \
    || build "the labels of the image of $from cannot be read"
  [ "$got" = "${label#* }" ] || build "the ${label% *} label of the image of $from is '$got'"
done

answer "$digest" "$tag takes the image of $from, already built and tested ($url): \`$digest\`."
