# Timing the NEON kernel

* `compare_kernels.py`: whole runs of one solver binary with two kernels in turn,
  on formulas it makes itself. Works for any two kernels the machine has.
* `neoverse-n2.txt`: `scalar` against `neon`, 11 turns, on GitHub's standard ARM
  runner (2026-12-29). The rows behind "NEON" in `docs/kernels.md`.
