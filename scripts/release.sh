#!/usr/bin/env bash
# Checks a release (scripts/release.sh <version>) and prints the command that publishes it.
set -euo pipefail

fail() {
    echo "release.sh: $*" >&2
    exit 1
}

[ $# -eq 1 ] || fail "usage: scripts/release.sh <version>"
version="$1"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "$version is not X.Y.Z"
tag="v$version"

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

[ -z "$(git status --porcelain)" ] || fail "the tree is not clean"
[ "$(git rev-parse -q --verify "refs/tags/$tag^{commit}" || true)" = "$(git rev-parse HEAD)" ] ||
    fail "HEAD is not at tag $tag"
cargo_version="$(cargo pkgid -p fl-gui | sed 's/.*[#@]//')"
[ "$cargo_version" = "$version" ] || fail "the Cargo version is $cargo_version, not $version"

appimage="fl-modman-$version-x86_64.AppImage"
zip="fl-modman-$version-windows-x86_64.zip"
files=("$appimage" "$appimage.sha256" "$zip" "$zip.sha256")
for f in "${files[@]}"; do
    [ -f "dist/$f" ] || fail "dist/$f is missing"
done

for f in "$appimage" "$zip"; do
    # ASCII and one line, as old copies read it: no BOM, no CR.
    sum="$(LC_ALL=C tr -d '\n\000' <"dist/$f.sha256")"
    [[ "$sum" =~ ^[0-9a-f]{64}\ \ ${f//./\\.}$ ]] ||
        fail "dist/$f.sha256 is not exactly '<hex>  $f' in ASCII"
    [ "$(LC_ALL=C tr -cd '\n' <"dist/$f.sha256" | wc -c)" -le 1 ] ||
        fail "dist/$f.sha256 has more than one line"
    (cd dist && sha256sum -c --quiet "$f.sha256") || fail "dist/$f does not match its .sha256"
done

for exe in fl-modman.exe fl-modman-gui.exe; do
    unzip -Z1 "dist/$zip" | grep -qxF "$exe" || fail "dist/$zip has no $exe at its top"
done
other="$(unzip -Zv "dist/$zip" | grep 'compression method:' | grep -vE 'deflated|none \(stored\)' || true)"
[ -z "$other" ] || fail "dist/$zip is not Deflate only:$(echo "$other" | sort -u | tr -s ' ')"

echo "release $tag: the tag, the version and the four files are as the release contract asks."
echo "Publish with this one command (all four files at once, never re-uploaded):"
echo
printf '  gh release create %s --verify-tag --title %s --generate-notes' "$tag" "$tag"
printf ' \\\n    dist/%s' "${files[@]}"
echo
