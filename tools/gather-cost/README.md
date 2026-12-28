# Timing plain loads against gathers

Rows behind "Plain loads instead of gathers" in `docs/kernels.md` (2026-12-28,
cloud container, Intel Xeon at 2.60 GHz, Ice Lake, family 6, model 106,
stepping 6, 4 virtual CPUs).

* `duel.rs`: three versions of the solver take turns on one formula:
  `duel <file.cnf> <turns> [clause-steps per turn]`. It prints one JSON row:
  CPU microseconds per Euler step of each and the median over the turns of
  the old times over the new. It stops if the final states differ in any bit.
  `FAST=1` times the fast kernel, `SPINSAT_KERNEL` picks the kernel and
  `SPINSAT_READS` the way of reading (the newest version only).
* `icelake.jsonl`: 14 formulas, two kernels, default and fast, two rounds.
  The formulas come from `benchmarks/submission/` and
  `tools/free-blocks/gen.py`.

To build it, make a crate with `duel.rs` as `src/main.rs`, a copy of main at
`fede32b` with its package renamed to `spinsat_old2` in `old2/`, a copy of main
at `a0f0aab` renamed to `spinsat_old` in `old/`, and the release profile in
`tools/free-blocks/README.md`.
