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
# of every file), the .tar.gz of that folder and its .sha256, and release/:
# the per-file assets NIRUX stages as an app of a program generation (the
# program and its files under flat names, the nirux-app descriptor, the
# bundle and its .sha256, and SHA256SUMS over all of them). Install it with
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

# The per-file release assets, "ASSET SOURCE" with SOURCE a file of the
# bundle folder, so both carry the same bytes. nirux-app (in the source tree)
# names them for NIRUX; it stays out of the bundle, whose paths differ.
release_files() {
  printf '%s %s\n' "$NAME" "prebuilt/$NAME" "$NAME.desktop" "assets/$NAME.desktop" "$NAME.svg" "assets/$NAME.svg"
}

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
  [[ ! -e $d/nirux-app ]] || { echo "bundle: nirux-app belongs to the release assets, not the bundle" >&2; exit 1; }
  echo "bundle: $(basename "$d") is complete; glibc $floor"
}

check_release() { # OUTDIR: release/ is complete, matches the bundle and nirux-app
  local d=$1/$BASE r=$1/release kind src rest asset path listed named='' f
  [[ -f $r/SHA256SUMS && -f $r/nirux-app ]] || { echo "bundle: $r lacks SHA256SUMS or nirux-app" >&2; exit 1; }
  (cd "$r" && sha256sum -c --quiet --strict SHA256SUMS) || { echo "bundle: release assets do not match SHA256SUMS" >&2; exit 1; }
  listed=$(awk '{ f = $2; sub(/^\*/, "", f); print f }' "$r/SHA256SUMS")
  [[ $listed == "$(cd "$r" && find . -mindepth 1 ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort)" ]] ||
    { echo "bundle: SHA256SUMS does not list exactly the release assets (flat, sorted)" >&2; exit 1; }
  (cd "$r" && sha256sum -c --quiet "$BASE.tar.gz.sha256") || { echo "bundle: the released bundle does not match its .sha256" >&2; exit 1; }
  while read -r asset path; do
    cmp -s "$r/$asset" "$d/$path" || { echo "bundle: release asset $asset differs from $path in the bundle" >&2; exit 1; }
  done < <(release_files)
  while read -r kind src rest; do
    case $kind in
      ''|'#'*|pkg|needs|gendesktop|post) continue ;;
      bin|desktop|icon|mime|data|config|root) ;;
      *) echo "bundle: nirux-app: unknown line '$kind'" >&2; exit 1 ;;
    esac
    [[ $src != */* ]] && grep -qxF "$src" <<<"$listed" ||
      { echo "bundle: nirux-app names $src, which is not a flat asset in SHA256SUMS" >&2; exit 1; }
    named+=$src$'\n'
    case $kind in
      bin)
        # NIRUX compares the last word of the first line with its pin.
        [[ -x $r/$src && $("$r/$src" --version | awk 'NF && v == "" {v = $NF} END {print v}') == "$VERSION" ]] ||
          { echo "bundle: release asset $src does not report $VERSION" >&2; exit 1; } ;;
      desktop)
        grep -q "^Exec=$NAME\( \|\$\)" "$r/$src" || { echo "bundle: $src does not run $NAME" >&2; exit 1; } ;;
    esac
  done < "$r/nirux-app"
  for f in $listed; do
    case $f in nirux-app|"$BASE.tar.gz"|"$BASE.tar.gz.sha256") continue ;; esac
    grep -qxF "$f" <<<"$named" || { echo "bundle: $f is published but nirux-app does not name it" >&2; exit 1; }
  done
  echo "bundle: release/ has $(wc -l < "$r/SHA256SUMS") assets in SHA256SUMS; nirux-app matches"
}

if [[ ${1:-} == --check ]]; then
  CHECK_OUT="$(cd "${2:?usage: tools/bundle.sh --check OUTDIR}" && pwd)"
  check "$CHECK_OUT/$BASE"
  check_release "$CHECK_OUT"
  exit 0
fi
mkdir -p "${1:?usage: tools/bundle.sh OUTDIR}"
OUT="$(cd "$1" && pwd)"
D="$OUT/$BASE"
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
rm -rf "$D" "$OUT/$BASE.tar.gz" "$OUT/$BASE.tar.gz.sha256" "$OUT/release"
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
tar --sort=name --mtime="@$EPOCH" --owner=0 --group=0 --numeric-owner --mode=u+rwX,go+rX,go-w \
  -C "$OUT" -cf - "$BASE" | gzip -9n > "$OUT/$BASE.tar.gz"
(cd "$OUT" && sha256sum "$BASE.tar.gz" > "$BASE.tar.gz.sha256" && cat "$BASE.tar.gz.sha256")

R="$OUT/release"
mkdir -p "$R"
release_files | while read -r asset path; do install -m 0644 "$D/$path" "$R/$asset"; done
chmod 0755 "$R/$NAME"
install -m 0644 nirux-app "$R/nirux-app"
cp "$OUT/$BASE.tar.gz" "$OUT/$BASE.tar.gz.sha256" "$R/"
(cd "$R" && find . -mindepth 1 -maxdepth 1 -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort |
  xargs sha256sum > SHA256SUMS)
check_release "$OUT"
