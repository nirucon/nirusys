#!/usr/bin/env bash
# Build the prebuilt x86_64 Linux bundle that NIRUX installs instead of
# building on every computer. The release workflow runs it in a Debian 12
# container, so the programs need glibc 2.36 at most and run on Debian 12
# and 13, Arch and Void (glibc).
#
#   tools/bundle.sh OUTDIR            build, then write the bundle to OUTDIR
#   tools/bundle.sh --check OUTDIR    check a bundle written before
#
# OUTDIR gets nirusys-VERSION-x86_64-linux/ (the installer and the files it
# reads, the compiled programs in prebuilt/ and a MANIFEST with the SHA-256
# of every file), the .tar.gz of that folder and its .sha256. Install it with
#   ./install.sh --prebuilt DIR
# where DIR is the unpacked folder.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
NAME=nirusys
GLIBC_MAX=2.36
# The installer and what it reads from the tree, next to prebuilt/ (globs
# are expanded here, in the source tree).
FILES=(install.sh uninstall.sh Cargo.toml README.md LICENSE CHANGELOG.md assets)
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[[ -n $VERSION ]] || { echo "bundle: no version in Cargo.toml" >&2; exit 1; }
BASE="$NAME-$VERSION-x86_64-linux"

glibc_floor() { # the newest GLIBC_ symbol version any ELF file in DIR needs
  find "$1" -type f -print0 | while IFS= read -r -d '' f; do
    [[ $(head -c 4 "$f" | od -An -c | tr -d ' ') == 177ELF ]] || continue
    objdump -T "$f" | grep -o 'GLIBC_[0-9][0-9.]*' || true
  done | sed 's/GLIBC_//' | sort -V | tail -1
}

check() { # DIR: the MANIFEST matches, every program runs and fits the glibc baseline
  local d=$1 kind sum path floor
  [[ -f $d/MANIFEST ]] || { echo "bundle: $d has no MANIFEST" >&2; exit 1; }
  while read -r kind sum path; do
    [[ $kind == sha256 ]] || continue
    [[ $(sha256sum "$d/$path" | awk '{print $1}') == "$sum" ]] || { echo "bundle: $path does not match" >&2; exit 1; }
  done < "$d/MANIFEST"
  floor=$(glibc_floor "$d/prebuilt")
  [[ -n $floor ]] || { echo "bundle: no glibc symbols found" >&2; exit 1; }
  [[ $(printf '%s\n%s\n' "$floor" "$GLIBC_MAX" | sort -V | tail -1) == "$GLIBC_MAX" ]] ||
    { echo "bundle: needs glibc $floor, more than $GLIBC_MAX" >&2; exit 1; }
  [[ $(awk '$1 == "glibc" {print $2}' "$d/MANIFEST") == "$floor" ]] || { echo "bundle: MANIFEST glibc differs" >&2; exit 1; }
  "$d/prebuilt/$NAME" --version | grep -qx "NIRUSYS $VERSION" || { echo "bundle: $NAME --version is wrong" >&2; exit 1; }
  echo "bundle: $(basename "$d") is complete; glibc $floor"
}

if [[ ${1:-} == --check ]]; then
  check "$(cd "${2:?usage: tools/bundle.sh --check OUTDIR}" && pwd)/$BASE"
  exit 0
fi
mkdir -p "${1:?usage: tools/bundle.sh OUTDIR}"
OUT="$(cd "$1" && pwd)"
D="$OUT/$BASE"
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
rm -rf "$D" "$OUT/$BASE.tar.gz" "$OUT/$BASE.tar.gz.sha256"
mkdir -p "$D/prebuilt"

cargo build --release --locked
install -m 0755 "$TARGET/release/$NAME" "$D/prebuilt/$NAME"

tar -cf - "${FILES[@]}" | tar -xf - -C "$D"
# No links: the installer copies plain files only.
if [[ -n $(find "$D" ! -type d ! -type f) ]]; then echo "bundle: links are not allowed" >&2; exit 1; fi

{
  printf 'name %s\nversion %s\narch x86_64\nglibc %s\n' "$NAME" "$VERSION" "$(glibc_floor "$D/prebuilt")"
  printf 'built %s\n' "$(rustc --version | awk '{print "rustc", $2}')"
  (cd "$D" && find . -type f ! -name MANIFEST | sed 's|^\./||' | LC_ALL=C sort | while IFS= read -r f; do
    printf 'sha256 %s %s\n' "$(sha256sum "$f" | awk '{print $1}')" "$f"
  done)
} > "$D/MANIFEST"
check "$D"

EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}"
tar --sort=name --mtime="@$EPOCH" --owner=0 --group=0 --numeric-owner \
  -C "$OUT" -cf - "$BASE" | gzip -9n > "$OUT/$BASE.tar.gz"
(cd "$OUT" && sha256sum "$BASE.tar.gz" > "$BASE.tar.gz.sha256" && cat "$BASE.tar.gz.sha256")
