#!/usr/bin/env bash
# The CI gate, run by hand: formatting, lints, and every test but the
# viewer's. GitHub Actions has not started a job on this repository since
# the account's billing lapsed, so this stands in for it before a push.
#
# The viewer's tests need a window and the audio and input libraries, so
# they are left out here. Clippy still checks the viewer when those
# libraries are installed (pkg-config finds them) and skips it with a note
# when they are not, so the gate also works in a plain container.
set -euo pipefail

cd "$(dirname "$0")/.."

cargo fmt --all --check

libs=(wayland-client xkbcommon alsa libudev)
clippy=(cargo clippy --workspace --all-targets --locked -- -D warnings)
if command -v pkg-config >/dev/null && ! pkg-config --exists "${libs[@]}"; then
    echo "ci-local: no window and audio libraries; clippy skips the viewer" >&2
    clippy=(
        cargo clippy --workspace --exclude viewer --all-targets --locked
        -- -D warnings
    )
fi
"${clippy[@]}"

cargo test --workspace --locked --exclude viewer
