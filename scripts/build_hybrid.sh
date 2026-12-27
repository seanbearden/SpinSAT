#!/bin/bash
# Build the Kissat + SpinSAT portfolio (spinsat-hybrid) into bin/.
#
#   bin/spinsat-hybrid   router and scheduler (this repo, src/bin/spinsat-hybrid.rs)
#   bin/spinsat          SpinSAT (this repo)
#   bin/kissat           Kissat as entered in SAT Competition 2026 (version "sc2026", MIT licence)
#
# Kissat comes from the organisers' 2026 solver archive, checked by SHA-256.
# Set KISSAT_TARBALL to a local copy of biere.tar.xz when there is no network.
set -euo pipefail
cd "$(dirname "$0")/.."

URL=https://satcompetition.github.io/2026/downloads/solvers/biere.tar.xz
SHA=69fbdae7a9a0a96955ea953976257712388834fca7000a844d3d736b61d8b3f3
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

tarball=${KISSAT_TARBALL:-$WORK/biere.tar.xz}
[ -f "$tarball" ] || curl -sSfL -o "$tarball" "$URL"
echo "$SHA  $tarball" | sha256sum -c -

# Only Kissat's source directory is unpacked.
tar -xJf "$tarball" -C "$WORK" biere/kissat/src
(cd "$WORK/biere/kissat/src" && ./configure >/dev/null && make -j"$(nproc)" kissat >/dev/null)
mkdir -p bin
cp "$WORK/biere/kissat/src/build/kissat" bin/kissat

cargo build --release
cp target/release/spinsat bin/spinsat
cp target/release/spinsat-hybrid bin/spinsat-hybrid
echo "Built: bin/spinsat-hybrid, bin/spinsat, bin/kissat"
