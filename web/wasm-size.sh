#!/bin/sh
# Trunk's post_build hook (Trunk.toml): the page tells progress.mjs how large
# the .wasm is, but trunk writes the size from before wasm-opt.
set -eu
cd "$TRUNK_STAGING_DIR"
set -- mc_b173*_bg.wasm
size=$(($(wc -c < "$1")))
sed "s/\(_bg\.wasm', \)[0-9][0-9]*,/\1$size,/" index.html > index.html.new
grep -q "_bg\.wasm', $size," index.html.new
mv index.html.new index.html
