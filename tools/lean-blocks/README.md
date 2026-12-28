# Timing the lean blocks

Rows behind "Lean blocks and aligned arrays" in `docs/kernels.md` (2026-12-28,
cloud container, Intel Xeon at 2.60 GHz, Ice Lake, family 6, model 106,
stepping 6, 4 virtual CPUs).

* `duel.rs`: the program of `tools/gather-cost/`, with cache-line-aligned
  buffers for the newest version only, as its own binary has them.
* `icelake.jsonl`: 14 formulas, two kernels, two rounds, then the fast kernel
  on four formulas, twice.
* `sums.jsonl`: `SPINSAT_SUMS=clause` against `variable` (compare `new_us` of
  the same file and `reads`), AVX-512. Files `p-n*` are planted 3-SAT at ratio
  4.3 with 60 to 400 variables; `l30`, `l120` and `s` take each clause's
  variables from a narrow window, so that neighbors share variables.
* `gathers.jsonl`: `SPINSAT_READS=gather`, summing by clause.
* `whole_runs.py <old binary> <new binary>`: whole runs with five integration
  methods, from the repository root.

`before95_us` is main at `fede32b` (`spinsat_old2`), `main_us` is main at
`6ea1346` (`spinsat_old`). To build `duel.rs`, see `tools/gather-cost/`.
