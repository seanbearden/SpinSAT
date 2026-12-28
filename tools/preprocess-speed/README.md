# Preprocessing: old against new (2026-12-28)

The record behind `docs/preprocessing.md`. Nothing here is used by the solver.

| File | What it is |
| --- | --- |
| `prehash.rs` | For each CNF file: a fingerprint of everything preprocessing returns, and the time it took. Copy it to `examples/prehash.rs` in a checkout and run `REPS=3 cargo run --release --example prehash -- files...` |
| `gen.py` | Writes the 13 extra formulas (seed 20261228) |
| `old.txt`, `new.txt` | v0.5.20 (main at 022edb0) and the new code on the 20 files of `benchmarks/submission/` and the 13 extra formulas. `secs` is the best of 3 runs (old) and of 5 (new) |
| `old_second.txt`, `new_second.txt` | A second timing of the 20 benchmark files |
| `solved_runs.jsonl` | The 36 formulas of 1,000 variables that `tools/finisher-backoff/`'s pilot solved, run whole with the old and the new build, twice each (`--preset planted --fast-kernel -s 1 -t 20`): wall seconds, steps, and a hash of the printed model (comparable within the file only) |

The fingerprints in `old.txt` and `new.txt` are equal on all 33 files.

Machine: cloud container, Intel Xeon 2.30 GHz (family 6, model 167), 4 virtual CPUs, one run at a time, Rust
1.100.1.
