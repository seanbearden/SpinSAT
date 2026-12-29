# Timing the exact memory update

Rows behind "The other integration methods" in `docs/kernels.md` (2026-12-29,
cloud container, Intel Xeon at 2.10 GHz, family 6, model 207, 4 virtual CPUs).

* `methods.rs`: steps of all five methods, old and new code taking turns in one
  program. Needs a package with two path dependencies: this repository, and a
  copy of it at `1666471` with the package renamed `spinsat_old`.
  Usage: `methods <file.cnf> <turns> <clause-steps per turn>`.
* `steps-500-2000.txt`, `steps-8000-50000.txt`: two rounds with each kernel.
  Every entry is the method, the median gain over the turns, its quartiles, and
  the new time per step.
* `other-formulas.txt`: 5-SAT, mixed widths, ratio 5.5, and clustered clauses.

Whole runs: `tools/lean-blocks/whole_runs.py` with `--max-steps 6000`.
