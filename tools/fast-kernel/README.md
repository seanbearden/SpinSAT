# The solve-rate test of the fast kernel (2026-12-28)

The record behind "Do solve rates hold?" in `docs/kernels.md`.

| File | What it is |
|------|------------|
| `PLAN.md` | The plan, fixed before the kernel existed, and its three addenda with their times. Addendum 3 holds the results. |
| `rows.csv` | Every run: the 60 pilot runs (arm names starting `PILOT-`), the 1,800 registered runs and the 900 of Addendum 2. |
| `gen.py` | Writes the formulas (seeds as in the plan) with `scripts/gen_benchmarks.py`. |
| `run.py` | Runs a list of jobs a few at a time and checks every model against its formula. |
| `an.py` | The registered statistics. `python3 an.py rows.csv` prints the table of Addendum 3. |
| `explore.py` | One extra summary that is not part of any verdict. |
| `caps.json` | The step caps the pilot set. |
| `speed.py`, `speed.jsonl` | The timing method and rows behind "Measured speed" of the fast kernel. |
| `speed_avx2.py`, `speed_avx2_summary.py`, `speed_avx2_run1.jsonl`, `speed_avx2_run2.jsonl` | The same method with the AVX2 versions of both kernels (`SPINSAT_KERNEL=avx2`), measured twice: the rows behind "With AVX2 only". |

Arms: `A500`, `A1000` (default settings), `B1000` (`--preset planted`), `Y500`, `Y1000` (default kernel with seeds
11 to 13, the yardsticks), `AR1000` (the repeat at 1,000 variables). `f` is the formula's number within its arm,
`steps` the integration steps taken, `cap` the limit given to `--max-steps`.

The scripts here differ from the ones that ran only in file paths, and in `an.py` and `explore.py` reading
`rows.csv` as well as the runner's own output. Both print the same numbers from either.

To run it again: build the solver (`cargo build --release`), run `python3 gen.py test` in an empty folder, write a
job list (one JSON object per line: `arm`, `n`, `f`, `file`, `seed`, `kernel`, `cap`) and pass it to `run.py`. A machine
without AVX-512 gives the same step counts, more slowly: the fast kernel returns the same bits everywhere.
