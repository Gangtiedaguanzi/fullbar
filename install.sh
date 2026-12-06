#!/bin/sh
# FullBar installer for macOS 11 or later (Intel and Apple silicon).
#
#   curl -fsSL https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.sh | sh
#
# Downloads the latest release from GitHub, puts FullBar.app in /Applications
# and opens it. Run it again to update.
# Uninstall: quit FullBar and move /Applications/FullBar.app to the Trash.

set -eu

repo="Gangtiedaguanzi/fullbar"
app="/Applications/FullBar.app"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "This script is for macOS. On Windows use install.ps1 (see the README)." >&2
  exit 1
fi

echo "FullBar: looking up the latest version..."
version=$(curl -fsSL --max-time 30 "https://github.com/$repo/releases/latest/download/latest.json" \
  | sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([0-9][0-9.]*\)".*/\1/p' | head -n 1)
if [ -z "$version" ]; then
  echo "Could not read the latest version from GitHub." >&2
  exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

name="FullBar_${version}_universal.app.tar.gz"
echo "FullBar: downloading $name ..."
curl -fL --max-time 900 --progress-bar -o "$tmp/$name" "https://github.com/$repo/releases/download/v$version/$name"

echo "FullBar: installing to $app ..."
tar -xzf "$tmp/$name" -C "$tmp"
if [ ! -d "$tmp/FullBar.app" ]; then
  echo "FullBar.app was not found in the download." >&2
  exit 1
fi

# Quit a running copy before replacing it.
osascript -e 'tell application "FullBar" to quit' >/dev/null 2>&1 || true
sleep 1

rm -rf "$app"
mv "$tmp/FullBar.app" "$app"
# A copy fetched with curl carries no quarantine flag; clear it anyway in case the tools in between added one.
xattr -dr com.apple.quarantine "$app" 2>/dev/null || true

open "$app"
echo "FullBar $version is installed and running. Look for the capsule on your desktop and the icon in the menu bar."
