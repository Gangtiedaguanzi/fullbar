#!/bin/sh
# FullBar installer for macOS 11 or later (Intel and Apple silicon).
#
#   curl -fsSL https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.sh | sh
#
# Downloads the latest release from GitHub, puts FullBar.app in /Applications
# and opens it. Run it again to update.
# Uninstall: quit FullBar and move /Applications/FullBar.app to the Trash.

set -eu

# Everything runs inside main, which is called on the last line:
# if the download of this script is cut short, nothing runs.
main() {
  repo="Gangtiedaguanzi/fullbar"
  dir="/Applications"
  app="$dir/FullBar.app"

  if [ "$(uname -s)" != "Darwin" ]; then
    fail "This script is for macOS. On Windows use install.ps1 (see the README)."
  fi
  if [ "$(id -u)" = "0" ]; then
    fail "Please run this without sudo. FullBar is installed for your own account."
  fi
  if [ ! -w "$dir" ]; then
    fail "This account can't write to $dir (it is not an administrator).
Run the command from an administrator account, or ask the administrator of this Mac to install FullBar."
  fi

  echo "FullBar: looking up the latest version..."
  version=$(curl -fsSL --max-time 30 "https://github.com/$repo/releases/latest/download/latest.json" \
    | sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([0-9][0-9.]*\)".*/\1/p' | head -n 1)
  if [ -z "$version" ]; then
    fail "Could not read the latest version from GitHub. Check the network and try again."
  fi

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp" 2>/dev/null || true' EXIT

  name="FullBar_${version}_universal.app.tar.gz"
  echo "FullBar: downloading $name ..."
  curl -fL --max-time 900 --progress-bar -o "$tmp/$name" "https://github.com/$repo/releases/download/v$version/$name"

  echo "FullBar: installing to $app ..."
  tar -xzf "$tmp/$name" -C "$tmp"
  if [ ! -d "$tmp/FullBar.app" ]; then
    fail "FullBar.app was not found in the download."
  fi

  # Quit a running copy (the process is named usage-cockpit) and wait until it has exited.
  was_running=0
  if pgrep -x usage-cockpit >/dev/null 2>&1; then
    was_running=1
    osascript -e 'tell application "FullBar" to quit' >/dev/null 2>&1 || true
    wait_exit 10 || { pkill -x usage-cockpit 2>/dev/null || true; wait_exit 5 || true; }
  fi

  # Move the old copy aside first, so a failure leaves it where it was instead of half deleted.
  if [ -e "$app" ]; then
    if ! mv "$app" "$tmp/old.app" 2>/dev/null; then
      [ "$was_running" = 1 ] && open "$app" 2>/dev/null
      fail "macOS did not allow replacing the FullBar that is already in $dir.
In Finder, open Applications, drag FullBar to the Trash, then run this command again."
    fi
  fi
  if ! mv "$tmp/FullBar.app" "$app"; then
    [ -e "$tmp/old.app" ] && mv "$tmp/old.app" "$app" 2>/dev/null
    fail "Could not move FullBar.app into $dir."
  fi
  # A copy fetched with curl carries no quarantine flag; clear it anyway in case the tools in between added one.
  xattr -dr com.apple.quarantine "$app" 2>/dev/null || true

  open "$app"
  if started; then
    echo "FullBar $version is installed and running. Look for the capsule on your desktop and the icon in the menu bar."
  else
    # While a "FullBar Not Opened" message from an earlier download is still on screen, macOS holds every launch of FullBar.
    echo "FullBar $version is installed. If macOS shows a \"FullBar Not Opened\" message from an earlier download,"
    echo "click Done (not Move to Trash), then open FullBar from Applications."
  fi
}

# started: wait up to 5 seconds until FullBar has really started. A launch that macOS is holding back
# has mapped nothing but its own executable; a running app has mapped many system files.
started() {
  i=0
  while [ "$i" -lt 10 ]; do
    pid=$(pgrep -x usage-cockpit 2>/dev/null | head -n 1)
    if [ -n "$pid" ] && [ "$(lsof -p "$pid" 2>/dev/null | awk '$4 == "txt"' | wc -l)" -ge 3 ]; then
      return 0
    fi
    sleep 0.5
    i=$((i + 1))
  done
  return 1
}

fail() {
  echo "FullBar: $1" >&2
  exit 1
}

# wait_exit SECONDS: wait until no usage-cockpit process is left; returns 1 on timeout.
wait_exit() {
  i=0
  while pgrep -x usage-cockpit >/dev/null 2>&1; do
    [ "$i" -ge $(($1 * 2)) ] && return 1
    sleep 0.5
    i=$((i + 1))
  done
  return 0
}

main "$@"
