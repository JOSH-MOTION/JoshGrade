#!/bin/bash
# Fails if a Mac program needs a system function that older Macs don't have. Such functions are
# linked "weakly": the program starts, then crashes the first time it calls one.
set -e
for arch in x86_64 arm64; do
  missing="$(nm -m -u -arch "$arch" "$1" | grep 'weak external' | grep -v 'libc++' || true)"
  if [ -n "$missing" ] || nm -u -arch "$arch" "$1" | grep NEWLAPACK; then
    echo "$arch: would crash on an older macOS:"; echo "$missing"; exit 1
  fi
  echo "$arch: nothing missing on older Macs"
done
