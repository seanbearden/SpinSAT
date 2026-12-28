#!/bin/bash
# Build the Kissat + SpinSAT portfolio (spinsat-hybrid) into bin/.
#
#   bin/spinsat-hybrid   router and scheduler (this repo, src/bin/spinsat-hybrid.rs)
#   bin/spinsat          SpinSAT (this repo)
#   bin/kissat           Kissat as entered in SAT Competition 2026 (version "sc2026", MIT licence),
#                        patched to append to the proof (scripts/kissat-append-proof.patch)
#   bin/satsuma          Satsuma as entered in 2026 with satsuma-iter-kissat (MIT licence, linked
#                        with Cliquer, which is GPL-2.0-or-later: a package with this file is GPL)
#   bin/bp5              belief propagation + WalkSAT first stage (tools/bp/bp5.cpp)
#
# Kissat and Satsuma come from the organisers' 2026 solver archives, checked by SHA-256.
# Set KISSAT_TARBALL and SATSUMA_TARBALL to local copies of biere.tar.xz and anders.tar.xz
# when there is no network.
set -euo pipefail
cd "$(dirname "$0")/.."

URL=https://satcompetition.github.io/2026/downloads/solvers
KISSAT_SHA=69fbdae7a9a0a96955ea953976257712388834fca7000a844d3d736b61d8b3f3
SATSUMA_SHA=1951097402831eaaa9cdd6b670a09b9e9cbe1714e16d48b17d420e3b40816623
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

fetch() { # local copy or "", archive name, SHA-256 -> path of the checked archive
  local file=${1:-$WORK/$2}
  [ -f "$file" ] || curl -sSfL -o "$file" "$URL/$2"
  echo "$3  $file" | sha256sum -c - >&2
  echo "$file"
}
kissat_tar=$(fetch "${KISSAT_TARBALL:-}" biere.tar.xz "$KISSAT_SHA")
satsuma_tar=$(fetch "${SATSUMA_TARBALL:-}" anders.tar.xz "$SATSUMA_SHA")

# Only the two source directories are unpacked.
tar -xJf "$kissat_tar" -C "$WORK" biere/kissat/src
patch -s -p1 -d "$WORK/biere/kissat/src" < scripts/kissat-append-proof.patch
(cd "$WORK/biere/kissat/src" && ./configure >/dev/null && make -j"$(nproc)" kissat >/dev/null)

SATSUMA_DIR=anders/satsuma-iter-kissat/src/solver/satsuma-dev
tar -xJf "$satsuma_tar" -C "$WORK" "$SATSUMA_DIR"
# "clean" removes the object files that came with the archive: everything is built from source.
make -s -C "$WORK/$SATSUMA_DIR" clean
make -s -C "$WORK/$SATSUMA_DIR" -j"$(nproc)" >"$WORK/satsuma.log" 2>&1 || { cat "$WORK/satsuma.log"; exit 1; }
mkdir -p bin
cp "$WORK/biere/kissat/src/build/kissat" bin/kissat
cp "$WORK/$SATSUMA_DIR/satsuma" bin/satsuma

g++ -O3 -o bin/bp5 tools/bp/bp5.cpp

cargo build --release
cp target/release/spinsat bin/spinsat
cp target/release/spinsat-hybrid bin/spinsat-hybrid
echo "Built: bin/spinsat-hybrid, bin/spinsat, bin/kissat, bin/satsuma, bin/bp5"
