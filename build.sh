#!/bin/bash
# SpinSAT build script for SAT Competition 2026
# Attempts to build from source with Rust; falls back to pre-compiled binary.

set -e

# Check if pre-compiled binary exists and is executable
if [ -x bin/spinsat-linux-x86_64 ]; then
    echo "Pre-compiled binary found."
fi

# Try to build from source if Rust is available
if command -v cargo &> /dev/null; then
    echo "Rust toolchain found, building from source..."
    cargo build --release 2>&1
    cp target/release/spinsat bin/spinsat-linux-x86_64 2>/dev/null || true
    echo "Build complete."
else
    echo "Rust not available, using pre-compiled binary."
fi

# Verify binary exists
if [ ! -x bin/spinsat-linux-x86_64 ]; then
    echo "ERROR: No solver binary available."
    exit 1
fi

# Verify it is a Linux x86-64 program. A binary built on a Mac has the right
# name and the executable bit but cannot run here; catch that at build time
# instead of as a failure on every instance.
magic=$(head -c 4 bin/spinsat-linux-x86_64 | od -An -tx1 | tr -d ' \n')
machine=$(head -c 20 bin/spinsat-linux-x86_64 | tail -c 2 | od -An -tx1 | tr -d ' \n')
if [ "$magic" != "7f454c46" ] || [ "$machine" != "3e00" ]; then
    echo "ERROR: bin/spinsat-linux-x86_64 is not a Linux x86-64 binary (magic=$magic, machine=$machine)."
    echo "Build it with: cargo build --release --target x86_64-unknown-linux-musl"
    exit 1
fi

echo "SpinSAT ready."
