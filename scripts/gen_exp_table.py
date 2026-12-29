#!/usr/bin/env python3
"""Writes src/exp_table.rs: the 128 powers 2^(i/128) that `src/exp.rs` looks up.

Row i holds the bits of two doubles. H is 2^(i/128) rounded to the nearest
double; the first entry is 2^(i/128) / H - 1, the rounding error of H, and the
second is the bits of H minus i << 45, so that adding k << 45 with k = 128 e + i
gives the bits of 2^e H.
"""
import struct
from decimal import Decimal, getcontext
from pathlib import Path

getcontext().prec = 60


def bits(x: float) -> int:
    return struct.unpack("<Q", struct.pack("<d", x))[0]


rows = []
for i in range(128):
    exact = Decimal(2) ** (Decimal(i) / 128)
    h = float(exact)
    rows.append((bits(float(exact / Decimal(h) - 1)), bits(h) - (i << 45)))

lines = ["// Made by scripts/gen_exp_table.py. Do not edit.", "", "pub(crate) static TABLE: [[u64; 2]; 128] = ["]
lines += [f"    [0x{t:016x}, 0x{s:016x}]," for t, s in rows]
Path(__file__).parent.parent.joinpath("src/exp_table.rs").write_text("\n".join(lines) + "\n];\n")
