#!/usr/bin/env bash
# The bundled unified Parquet plant catalog for a desktop package (C2b-2):
# downloads the compiled Parquet catalog archive from the DB release, holds it
# to the Release Candidate preflight's sha256 when one is given, and unpacks it
# into `desktop/resources/catalog` where `tauri build` bundles it.
#
#   .github/actions/package-desktop/fetch-db.sh <release tag> [<sha256>]
#
# Run from the repository root; the hash is node's, the one tool every runner has the same way.
set -euo pipefail

tag=$1
expected=${2:-}
asset="$(python3 -I scripts/web_release.py catalog-asset-name)"
download="$(mktemp -d)"
trap 'rm -rf "$download"' EXIT
gh release download "$tag" --repo "$GITHUB_REPOSITORY" --pattern "$asset" --dir "$download"
db="$download/$asset"
if [[ ! -s "$db" ]]; then
  echo "::error::Bundled Parquet catalog asset '$asset' from '$tag' was not downloaded or is empty." >&2
  exit 1
fi
if [[ -n "$expected" ]]; then
  actual="$(DB_PATH="$db" node -e '
    const hash = require("node:crypto").createHash("sha256")
    require("node:fs").createReadStream(process.env.DB_PATH).on("data", (chunk) => hash.update(chunk))
      .on("error", (error) => { console.error(error); process.exit(1) }).on("end", () => process.stdout.write(hash.digest("hex")))')"
  if [[ "$actual" != "$expected" ]]; then
    echo "::error::Bundled DB checksum changed after preflight: expected $expected, found $actual." >&2
    exit 1
  fi
  echo "Bundled Parquet catalog checksum matches preflight: $actual"
fi
rm -rf desktop/resources/catalog
mkdir -p desktop/resources/catalog
python3 -I scripts/web_release.py unpack-catalog --archive "$db" --output-dir desktop/resources/catalog
