#!/bin/bash
# JoshGrade one-line installer and updater for Mac. Downloads the finished app (about 126 MB)
# and puts it in Applications. Nothing is built on this Mac.
#
#   curl -fsSL https://raw.githubusercontent.com/JOSH-MOTION/JoshGrade/main/install-mac.sh | bash
#
# Safe to run again: it replaces the app and leaves your edits and settings alone.
set -e

REPO="JOSH-MOTION/JoshGrade"
APPNAME="JoshGrade.app"
say()  { printf "\n\033[1;34m==>\033[0m \033[1m%s\033[0m\n" "$1"; }
fail() { printf "\n\033[1;31mProblem:\033[0m %s\n" "$1"; exit 1; }

main() {
  [ "$(uname -s)" = "Darwin" ] || fail "This installer is for Mac."
  TMP="$(mktemp -d)"
  trap 'rm -rf "$TMP"' EXIT

  say "Finding the newest JoshGrade..."
  # Windows builds are on the same page, so take the newest release that has the Mac app
  LIST="$(curl -fsSL --retry 3 "https://api.github.com/repos/$REPO/releases?per_page=15")" \
    || fail "Couldn't reach GitHub. Check your internet connection and paste the command again."
  URL="$(printf '%s\n' "$LIST" | grep -o 'https://[^"]*/JoshGrade_universal\.app\.tar\.gz' | head -1 || true)"
  [ -n "$URL" ] || fail "Couldn't find the Mac app on GitHub. Try again in a few minutes."

  say "Downloading it (about 126 MB)..."
  curl -fL --retry 3 -# "$URL" -o "$TMP/app.tar.gz" || fail "The download stopped. Paste the command again."
  tar -xzf "$TMP/app.tar.gz" -C "$TMP" || fail "The download was incomplete. Paste the command again."
  NEW="$TMP/$APPNAME"
  [ -x "$NEW/Contents/MacOS/joshgrade" ] || fail "The download was incomplete. Paste the command again."
  "$NEW/Contents/MacOS/ffmpeg" -version >/dev/null 2>&1 || fail "The video tools in the app don't run on this Mac. Send this line to Claude: $(sw_vers -productVersion) $(uname -m)"
  VERSION="$(sed -n '/CFBundleShortVersionString/{n;s/.*<string>\(.*\)<\/string>.*/\1/p;}' "$NEW/Contents/Info.plist")"

  say "Putting JoshGrade $VERSION in Applications..."
  if pgrep -x joshgrade >/dev/null 2>&1; then
    osascript -e 'quit app "JoshGrade"' >/dev/null 2>&1 || true
    sleep 2
  fi
  DEST="/Applications"
  if ! { rm -rf "$DEST/$APPNAME" && cp -R "$NEW" "$DEST/"; } 2>/dev/null; then
    DEST="$HOME/Applications"
    mkdir -p "$DEST"
    rm -rf "${DEST:?}/$APPNAME"
    cp -R "$NEW" "$DEST/"
  fi
  xattr -dr com.apple.quarantine "$DEST/$APPNAME" 2>/dev/null || true
  # so that double-clicking a .joshgrade project opens it
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$DEST/$APPNAME" >/dev/null 2>&1 || true

  say "Done! JoshGrade $VERSION is in $DEST."
  open "$DEST/$APPNAME"
}
# (in a function, so a half-downloaded script does nothing)
main "$@"
