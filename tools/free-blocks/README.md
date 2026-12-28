# Timing the free blocks of clauses

Rows behind "Summing free blocks at once" in `docs/kernels.md` (2026-12-28,
cloud container, Intel Xeon at 2.30 GHz, family 6, model 167, 4 virtual CPUs).

* `duel.rs`: links the solver from before this change and the current one and lets them take turns on
  one formula. `duel <file.cnf> <turns>` prints one JSON row: CPU microseconds
  per Euler step of each, and the median and quartiles over the turns of
  old / new. It stops if the two states differ in any bit at the end.
* `gen.py <folder>`: writes the formulas that are not in
  `benchmarks/submission/`.
* `final.jsonl`: 34 formulas, two rounds, the final version.
* `fresh.jsonl`: 27 planted formulas around the cutoff, two rounds, AVX-512,
  made after the cutoff was picked.
* `cutoff_half.jsonl`: the first round, with the cutoff at 0.5.
* `whole_runs.py`, `whole_runs.jsonl`: whole solver runs, old and new build in
  turn, same printed results in all 180 pairs. Steps per CPU second there are
  too noisy to use.

To build `duel.rs`, make a crate with it as `src/main.rs`, a copy of the
old tree (main at `fede32b`, the kernels of v0.5.21) with its package renamed to `spinsat_old`,
and:

```toml
[dependencies]
spinsat_old = { path = "old" }
spinsat = { path = "<this repository>" }
libc = "0.2"

[profile.release]
opt-level = 3
lto = true
codegen-units = 1
```

`SPINSAT_KERNEL` picks the kernel for both sides.
