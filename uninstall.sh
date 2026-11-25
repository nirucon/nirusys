#!/usr/bin/env bash
# Remove NIRUSYS: the program, its desktop entry and icon.
#
#   ./uninstall.sh           keep the settings and the 24-hour history
#   ./uninstall.sh --purge   also remove ~/.config/nirusys,
#                            ~/.local/state/nirusys and ~/.cache/nirusys
set -euo pipefail
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}"
STATE="${XDG_STATE_HOME:-$HOME/.local/state}"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}"
APPS="$DATA/applications"

rm -f "$HOME/.local/bin/nirusys" "$APPS/nirusys.desktop" "$DATA/icons/hicolor/scalable/apps/nirusys.svg"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" >/dev/null 2>&1 || true

if [[ ${1:-} == --purge ]]; then
  rm -rf "$CONFIG/nirusys" "$STATE/nirusys" "$CACHE/nirusys"
  printf "Removed NIRUSYS, its settings and its history.\n"
else
  printf "Removed NIRUSYS. Settings and history were kept (--purge removes them).\n"
fi
