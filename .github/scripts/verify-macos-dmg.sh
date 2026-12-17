#!/usr/bin/env bash
set -euo pipefail

mount_point=$(mktemp -d)
hdiutil attach "$1" -readonly -nobrowse -mountpoint "$mount_point"
trap 'hdiutil detach "$mount_point"' EXIT

app="$mount_point/Teff.app"
executable=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Contents/Info.plist")
lipo "$app/Contents/MacOS/$executable" -verify_arch arm64 x86_64
codesign --verify --deep --strict --verbose=2 "$app"
