# MaxSAT test harness

Everything behind `docs/maxsat.md`. The test was fixed in `PLAN.md` before any test run; its addenda are
timestamped and nothing above them was edited afterwards.

| file | what it does |
| --- | --- |
| `PLAN.md` | solvers, files, time limit, measure, pass mark and stop rule, with addenda |
| `gen.py` | generators for set C (delta-Max-E3SAT, arXiv:1710.09278) and set D (frustrated loops, arXiv:1905.05334) |
| `fetch.py` | draws and downloads sets A and B from benchmark-database.de (`wcnf_meta`, `wcnf_base`, `wcnf_local` databases in `gbd/`) and writes `manifest_gbd.json` |
| `run.py` | one timed run pinned to a core: stamps every `o` line, recounts the cost of the printed assignment |
| `pool.py`, `mkjobs.py` | run a job list three at a time on cores 1 to 3; write the test's job list |
| `cpsat_run.py`, `rc2_run.py` | OR-Tools CP-SAT and python-sat RC2 as MaxSAT solvers |
| `analyze.py` | prints every table of the write-up from `runs/` |
| `plot.py` | draws `docs/maxsat-scores.png` from `runs/` (needs matplotlib too) |
| `runs/` | `tune.jsonl` (tuning round), `test.jsonl` (the test), `follow.jsonl` (200 s follow-up), `planted.json` (planted optima of set D) |

To repeat it: build SpinSAT (`cargo build --release`), build NuWLS from https://github.com/filyouzicha/NuWLS
(`make` in `NuWLS-source-code`) and point `NUWLS` at the binary, `pip install ortools python-sat`, run
`fetch.py` and `gen.py` to fill `files/`, then `mkjobs.py -z 0.1` and `pool.py test.jobs`. The generator
writes one file per call:

```bash
python3 gen.py delta files/C-delta-n1000-s1.wcnf 1000 1          # n, seed
python3 gen.py loops files/D-loops-n200-d0.3-s1.wcnf 200 0.3 1   # nodes a side, loop density, seed
```

`python3 analyze.py` needs only numpy and pandas and the files in `runs/`.

The instance files are not stored here (sets A and B are other people's benchmarks; C and D are rebuilt by
`gen.py` from their seeds).
