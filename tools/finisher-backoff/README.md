# The finisher's cost, a faster local search, and a back-off that did not pass its test (2026-12-28)

The record behind `docs/finisher.md`, sections "What the handoffs cost", "A faster local search, same results" and
"Back-off after failed handoffs". Nothing here is used by the solver.

| File | What it is |
| --- | --- |
| `PLAN.md` | The back-off's test plan, fixed before the back-off existed, with the pilot (Addendum 1) and the result (Addendum 2) |
| `rows.csv` | All 1,040 runs: 240 pilot (`arm` = pilot) and 800 confirming (C1000f, C1000d, C1600f). `setting` empty = current behavior |
| `results.txt` | Output of `an.py` on the confirming runs |
| `backoff.patch` | The switch `--finisher-backoff` with its tests, against the commit that added this folder. `git apply` it to repeat the test |
| `handoffs.csv` | The 150 logged runs of the cost profile: per run, the step of every handoff |
| `speed.csv` | Local search before and after the rewrite on ten runs: same results, seconds |
| `gen.py`, `run.py`, `an.py`, `pilot_an.py` | Formulas, runner and scoring of the back-off test |
| `hand.py`, `cmp.py` | The cost profile's runner and the before/after comparison |

The scripts carry the paths of the machine they ran on (a 4-CPU cloud container, Intel Xeon 2.30 GHz, family 6
model 167); change `B` and the `cnf/` folder to rerun them. `hand.py` needs a build that prints one `HANDOFF <step>
<violated> ...` line per handoff to stderr when `SPINSAT_HANDOFF_LOG` is set; that line is not in the solver.
Formulas: `scripts/gen_benchmarks.py`, planted 3-SAT, ratio 4.3, p0 0.08, seeds as in `gen.py` and `PLAN.md`.

Verdict of the back-off test: **not shown to help, and worse at 1,600 variables**. It is not in the solver.
