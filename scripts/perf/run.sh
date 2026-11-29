#!/bin/sh
set -eu

scripts=$(CDPATH='' cd "$(dirname "$0")/.." && pwd -P)
base=${TMPDIR:-/tmp}
[ ! -d /scratch/ram ] || base=/scratch/ram
base=$(CDPATH='' cd -- "$base" && pwd -P)
runtime=$(mktemp -d "$base/sumie-rt.XXXXXX")
trap 'rm -rf "$runtime"' EXIT
export HOME="$runtime/home" XDG_RUNTIME_DIR="$runtime" WAYLAND_DISPLAY=wl-sumie
export XDG_CONFIG_HOME="$runtime/config" XDG_DATA_HOME="$runtime/data"
export XDG_STATE_HOME="$runtime/state" XDG_CACHE_HOME="$runtime/cache"
mkdir "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME" "$XDG_CACHE_HOME"
# The first-run hint would take the first injected key.
mkdir "$XDG_STATE_HOME/sumie" && : > "$XDG_STATE_HOME/sumie/first-run"

# Pass only the build paths and the private session. Popen closes other inherited descriptors.
env -i PATH="$PATH" HOME="$HOME" SHELL=/bin/sh TZ=UTC LC_ALL=C.UTF-8 \
    XDG_RUNTIME_DIR="$runtime" WAYLAND_DISPLAY=wl-sumie DBUS_SESSION_BUS_ADDRESS="unix:path=$runtime/bus" \
    XDG_CONFIG_HOME="$XDG_CONFIG_HOME" XDG_STATE_HOME="$XDG_STATE_HOME" XDG_DATA_HOME="$XDG_DATA_HOME" \
    XDG_CACHE_HOME="$XDG_CACHE_HOME" NO_AT_BRIDGE=1 QT_ACCESSIBILITY=0 \
    CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/scratch/ssd/sumie-target-baseline}" SUMIE_BIN="${SUMIE_BIN:-}" \
    GHOSTTY_BIN="${GHOSTTY_BIN:-/scratch/ssd/sumie-p0/run-ghostty.sh}" \
    python3 -B "$scripts/nested/run.py" 1.25 "$@" &
runner=$!
trap 'kill -TERM "$runner" 2>/dev/null; wait "$runner"; exit 143' TERM INT HUP
wait "$runner"
