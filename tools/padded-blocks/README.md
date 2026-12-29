# Timing padded blocks (clauses of other widths)

Rows behind "Clauses of other widths" in `docs/kernels.md` (2026-12-29, cloud
container, Intel Xeon at 2.10 GHz, family 6, model 207, 4 virtual CPUs).

* `steps.txt`: two rounds with each kernel, made with
  `tools/exact-memory/methods.rs`, whose `spinsat_old` was the repository at
  `e39532a`. Arguments: 21 turns of 500,000 clause-steps. Every entry is the
  method, the median gain over the turns, its quartiles, and the new time per
  step.
* `whole_runs.py`: whole runs of an old and a new binary in turn. `whole-runs.txt`
  is its output (three pairs per line).
* `submission-files.txt`: default whole runs on five files of
  `benchmarks/submission/`, 15 pairs each.
* `formulas.py`: makes the larger formulas (4-SAT, 5-SAT with 5,000 variables,
  the 20,000-variable mixture).
