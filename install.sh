#!/usr/bin/env bash
# NIRUSYS installer: builds this source tree with cargo and installs the
# program for the current user in ~/.local. It needs no root at runtime;
# root (sudo) is only asked for to install missing build packages.
#
#   ./install.sh               install missing build packages (asks first),
#                              build and install
#   ./install.sh --yes         install missing packages without asking
#   ./install.sh --no-deps     never install system packages
#   ./install.sh --prebuilt DIR
#                              install a release bundle instead of building
#                              (no cargo needed; NIRUX does this)
#
# Build packages per distribution (installed with sudo when missing):
#   Debian/Ubuntu: cargo gcc
#   Arch:          rust gcc
#   Void:          cargo gcc
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"
BIN="$HOME/.local/bin"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
APPS="$DATA/applications"
ICONS="$DATA/icons/hicolor/scalable/apps"
B=$'\033[1m'; G=$'\033[32m'; Y=$'\033[33m'; R=$'\033[31m'; N=$'\033[0m'

# ./install.sh --prebuilt DIR installs the programs of a release bundle (the
# GitHub release asset nirusys-VERSION-x86_64-linux.tar.gz, made by
# tools/bundle.sh) instead of building them: no cargo is needed. Every file
# must match the bundle's MANIFEST and the bundle must be this version, or
# nothing is installed.
prebuilt_check() {
  local d=$1 m=$1/MANIFEST kind sum path f listed=$'\n'
  prebuilt_fail() { printf "%sERROR%s %s\n" "$R" "$N" "$*"; exit 1; }
  [[ -f $m ]] || prebuilt_fail "$d is not a prebuilt bundle (no MANIFEST)."
  [[ $(awk '$1 == "name" {print $2}' "$m") == nirusys && $(awk '$1 == "version" {print $2}' "$m") == "$VERSION" ]] ||
    prebuilt_fail "$d is not nirusys $VERSION."
  [[ $(awk '$1 == "arch" {print $2}' "$m") == "$(uname -m)" ]] || prebuilt_fail "$d is built for another architecture."
  while read -r kind sum path; do
    [[ $kind == sha256 ]] || continue
    [[ $path != /* && $path != *..* && -f $d/$path && ! -L $d/$path ]] || prebuilt_fail "$path is missing from the bundle."
    [[ $(sha256sum "$d/$path" | awk '{print $1}') == "$sum" ]] || prebuilt_fail "checksum mismatch for $path; nothing installed."
    listed+="$path"$'\n'
  done < "$m"
  while IFS= read -r f; do
    [[ $listed == *$'\n'"$f"$'\n'* ]] || prebuilt_fail "$f is not in the bundle's MANIFEST; nothing installed."
  done < <(cd "$d" && find prebuilt ! -type d)
}

ASSUME_YES=0
DEPS=1
[[ ${NIRUSYS_ASSUME_YES:-${NIRUX_ASSUME_YES:-0}} == 1 ]] && ASSUME_YES=1
PREBUILT=""
while [[ $# -gt 0 ]]; do
  arg=$1; shift
  case "$arg" in
    -y|--yes) ASSUME_YES=1 ;;
    --no-deps) DEPS=0 ;;
    --prebuilt) PREBUILT=${1:?--prebuilt needs the unpacked bundle folder}; shift ;;
    --prebuilt=*) PREBUILT=${arg#--prebuilt=} ;;
    -h|--help) sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) printf "%sERROR%s unknown option: %s (try --help)\n" "$R" "$N" "$arg"; exit 2 ;;
  esac
done
[[ $(id -u) != 0 ]] || { echo "Run ./install.sh as your own user, not root." >&2; exit 1; }

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
HOW="built from source"
if [[ -n $PREBUILT ]]; then
  [[ $PREBUILT == /* ]] || PREBUILT="$OLDPWD/$PREBUILT"
  HOW=prebuilt
fi
printf "%sNIRUSYS %s%s: retro system monitor, $HOW\n\n" "$B" "$VERSION" "$N"

if [[ -n $PREBUILT ]]; then
  prebuilt_check "$PREBUILT"
  BINARY="$PREBUILT/prebuilt/nirusys"
else
  # A rustup toolchain in ~/.cargo/bin counts too.
  [[ -x "$HOME/.cargo/bin/cargo" ]] && export PATH="$PATH:$HOME/.cargo/bin"

  # Read only what is needed: sourcing os-release would overwrite VERSION.
  OS_ID=unknown; OS_LIKE=""
  if [[ -r /etc/os-release ]]; then
    OS_ID="$(sed -n 's/^ID=//p' /etc/os-release | tr -d '"')"
    OS_LIKE=" $(sed -n 's/^ID_LIKE=//p' /etc/os-release | tr -d '"') "
  fi
  if [[ "$OS_ID" =~ ^(arch|omarchy|cachyos|endeavouros|manjaro)$ ]] || [[ "$OS_LIKE" == *" arch "* ]]; then PM=pacman
  elif [[ "$OS_ID" =~ ^(void|voidlinux)$ ]]; then PM=xbps
  elif [[ "$OS_ID" =~ ^(debian|ubuntu|linuxmint|pop)$ ]] || [[ "$OS_LIKE" == *" debian "* ]] || [[ "$OS_LIKE" == *" ubuntu "* ]]; then PM=apt
  else PM=unknown
  fi
  if [[ $PM == unknown ]]; then
    if command -v xbps-install >/dev/null 2>&1; then PM=xbps
    elif command -v pacman >/dev/null 2>&1; then PM=pacman
    elif command -v apt-get >/dev/null 2>&1; then PM=apt
    fi
  fi

  pkg() { # NAME -> the package for this package manager
    case "$PM:$1" in
      apt:cc|pacman:cc|xbps:cc) echo gcc ;;
      apt:cargo|xbps:cargo) echo cargo ;; pacman:cargo) echo rust ;;
    esac
  }

  missing=()
  command -v cargo >/dev/null 2>&1 || missing+=(cargo)
  # Rust links through the system C compiler.
  command -v cc >/dev/null 2>&1 || command -v gcc >/dev/null 2>&1 || missing+=(cc)

  if [[ ${#missing[@]} -gt 0 ]]; then
    packages=()
    for m in "${missing[@]}"; do p="$(pkg "$m")"; [[ -n $p ]] && packages+=("$p"); done
    printf "DEPENDENCIES (to build)\n"
    for m in "${missing[@]}"; do printf "  %s•%s %s\n" "$Y" "$N" "$(pkg "$m")"; done
    if [[ $DEPS == 0 || $PM == unknown || ${#packages[@]} -eq 0 ]]; then
      printf "\n%sMissing:%s %s\nInstall them with your package manager, then run ./install.sh again.\n" "$R" "$N" "${missing[*]}"
      printf "Debian/Ubuntu: cargo gcc   Arch: rust gcc   Void: cargo gcc\n"
      exit 1
    fi
    if [[ $ASSUME_YES == 0 ]]; then
      if [[ ! -t 0 ]]; then
        printf "%sPackages are missing and there is no terminal to ask for permission.%s\nRun in a terminal, or with --yes.\n" "$R" "$N"
        exit 1
      fi
      printf "\nInstall them with sudo? [Y/n] "
      read -r ans
      [[ ${ans:-Y} =~ ^[Yy]$ ]] || { printf "Installation cancelled.\n"; exit 1; }
    fi
    case $PM in
      pacman) sudo pacman -S --needed --noconfirm "${packages[@]}" ;;
      xbps) sudo xbps-install -Sy "${packages[@]}" ;;
      apt) sudo apt-get update; sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y "${packages[@]}" ;;
    esac
    hash -r
  fi

  # Rust 1.85 or newer (Debian 13 ships 1.85).
  rust_ver="$( (rustc --version 2>/dev/null || true) | awk '{print $2}')"
  if [[ -z $rust_ver ]] || [[ "$(printf '%s\n%s\n' 1.85.0 "$rust_ver" | sort -V | head -1)" != 1.85.0 ]]; then
    printf "%sERROR%s Rust 1.85 or newer is needed (found %s). Update it (rustup update) or the distribution's cargo.\n" "$R" "$N" "${rust_ver:-none}"
    exit 1
  fi

  printf "Building NIRUSYS %s with Rust %s…\n" "$VERSION" "$rust_ver"
  cargo build --release --locked
  BINARY="${CARGO_TARGET_DIR:-$ROOT/target}/release/nirusys"
fi
"$BINARY" --version | grep -qx "NIRUSYS $VERSION" || { printf "%sERROR%s the built program does not run.\n" "$R" "$N"; exit 1; }

mkdir -p "$BIN" "$APPS" "$ICONS"
# An atomic rename: a running NIRUSYS keeps its old file.
install -m 0755 "$BINARY" "$BIN/.nirusys.new.$$"
mv -f "$BIN/.nirusys.new.$$" "$BIN/nirusys"
install -m 0644 assets/nirusys.svg "$ICONS/nirusys.svg"
sed -e "s|^Exec=nirusys|Exec=$BIN/nirusys|" assets/nirusys.desktop > "$APPS/nirusys.desktop"
chmod 0644 "$APPS/nirusys.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q "$DATA/icons/hicolor" >/dev/null 2>&1 || true
printf "%s✓%s Installed %s\n" "$G" "$N" "$BIN/nirusys"
printf "%s✓%s Desktop entry %s\n" "$G" "$N" "$APPS/nirusys.desktop"

# Optional helpers: each adds a little, none is needed.
command -v notify-send >/dev/null 2>&1 || command -v gdbus >/dev/null 2>&1 || \
  printf "%sNote:%s no notify-send or gdbus: alerts will not show (libnotify-bin, libnotify).\n" "$Y" "$N"
command -v fc-match >/dev/null 2>&1 || \
  printf "%sNote:%s no fc-match (fontconfig): the DejaVu Sans Mono fallback is used instead of Nirufont.\n" "$Y" "$N"
printf "\nRun: nirusys   (nirusys --widget for the desktop column, nirusys --mini for the strip)\n"
