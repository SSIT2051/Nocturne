#!/usr/bin/env bash
set -euo pipefail

tag=${1:?usage: verify-release.sh <tag> [owner/repo]}
repo=${2:-SSIT2051/Nocturne}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

gh release download "$tag" --repo "$repo" --dir "$work"
(
  cd "$work"
  sha256sum -c SHA256SUMS
)

for bundle in "$work"/*.sigstore.json; do
  artifact=${bundle%.sigstore.json}
  cosign verify-blob \
    --bundle "$bundle" \
    --certificate-identity-regexp '.*' \
    --certificate-oidc-issuer https://token.actions.githubusercontent.com \
    "$artifact"
done

echo "release $tag: checksums and Sigstore bundles verified"
