#!/bin/bash
# Render a DMG background SVG to a 1x+2x TIFF in one command.
#   platforms/macos/render-dmg-background.sh [input.svg [output.tiff]]
# Defaults: platforms/macos/dmg-background.svg -> platforms/macos/dmg-background.tiff
set -euo pipefail
dir=$(cd "$(dirname "$0")" && pwd)
exec swift "$dir/render-dmg-background.swift" "$@"
