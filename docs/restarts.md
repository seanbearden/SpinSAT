# Restarts and the rigidity term above 1,000 variables (2026-12-24)

Planted 3-SAT (Barthel et al. 2002), ratio 4.3, p0 0.08, ζ = 0.01, forward Euler, seed 42, on a 4-core container with
4 solves at a time. Every model was checked. The plan was fixed before the runs, with dated addenda. Raw rows and the
harness are kept with the project's lab notes (`large-n-2026-12-24`).

## Restarts

"On" is the default: `cycling` restarts after 20 checks of 5,000 steps with no new best. "Off" is `--no-restart`.

| Stage | N | Limit | On | Off | Split pairs (off wins / on wins) |
|---|---|---|---|---|---|
| screen | 1000 | 120 s | 1/8 | 4/8 | 3 / 0 |
| screen | 1500 | 120 s | 0/8 | 1/8 | 1 / 0 |
| confirm | 1000 | 200 s | 9/24 | 14/24 | 5 / 0, exact sign test p = 0.0625 |
| confirm | 2000 | 300 s | 3/24 | 3/24 | 2 / 2, p = 1 |
| benchmarks/submission files 09-20 (exploratory) | 1000-2000 | 300 s | 3/12 | 5/12 | 4 / 2 |

The confirmatory test (Holm, 0.05) was not met at either size, so the default stays. At N = 1000, turning restarts off
never lost a formula, and it took a median 0.76 of the steps when both settings solved. At N = 2000, two formulas were
solved only after one or two restarts. A restart is triggered after 100,000 steps, and a solve at N = 1000 takes a
median of 350,000 to 400,000 steps, so that limit is probably too short at this size. A patience that grows with N is
the next thing to test. Use `--stagnation-patience N` to set it.

## Rigidity term

The code's rigidity term is (1 + ζx_l)·C_m·(1 − x_s)·½(q − v), which has size C_m². The paper's Eq. (6) gives size
C_m. `--rigidity paper` switches to the paper's form. At N ≥ 1000 it cut the median x_l about twelvefold and raised the
max/median x_l contrast about eightfold, as predicted. It did not solve more formulas, which was the prediction that
mattered: 1/16 against 1/16 in the screen, and 0/16 combined with β = 5. The code's form stays the default.

## α and β

Rescaling (α, β) = (5, 20) to (20, 40), which keeps a = α/β², solved 15/24 against 14/24 at N = 1000. The median step
ratio was 0.65 over the 11 formulas both solved, with a spread of 0.24 to 2.15. That is outside the [0.7, 1.4] band
predicted for exact equivalence.

## A restart wait that grows with N (second test, same day)

This test was planned after the one above. Its arms: `on20` (the default, 100,000 steps), `off`, and `scaled`
(`--stagnation-patience ceil(0.08·N)`, which restarts after 400·N stagnant steps). It used 24 fresh formulas per size,
with longer limits so that `scaled` could restart.

| N | Limit | on20 | off | scaled | scaled vs on20 (split pairs) |
|---|---|---|---|---|---|
| 1000 | 300 s | 19/24 | 21/24 | 19/24 | 1 / 1, p = 1 |
| 1500 | 600 s | 6/24 | 8/24 | 10/24 | 4 / 0, p = 0.125 |

The pre-set bar was for `scaled` to beat `on20` by the sign test (Holm) at one size or more. It did not, so the
default stays. Two of the three predictions held: `scaled` ≈ `off` at N = 1000, and `scaled` ≥ `off` at N = 1500. The
prediction that both would beat `on20` at N = 1000 failed: with 300 s, the default solved 19/24, though it had
solved only 9/24 at 200 s on the stage-2 formulas (a different set). At N = 1500, `scaled` never lost a pair to either other setting. Two of its ten solves came
after one restart. A larger test at N ≥ 1500 is the way to settle it.

## The larger test, and the new default (third test, 2026-12-24 evening)

Fixed before it started (plan addendum 3): N = 1500, 600 s, 96 fresh planted formulas (ratio 4.3, p0 0.08, ζ = 0.01,
seed 42), `on20` vs `scaled` (patience 120), pass mark an exact two-sided sign test p < 0.05 with `scaled` ahead. The
size came from the 4-0 result above: about 15 split pairs with a win share near 0.8 gives p well under 0.05. Every
model was checked.

| Arm | Solved | PAR-2 (s) | Median restarts | Split pairs won |
|---|---|---|---|---|
| on20 | 29/96 | 900 | 10 | 7 |
| scaled | 40/96 | 789 | 2 | 18 |

Sign test on the 25 split pairs: p = 0.043. The pass mark is met, so the command line now uses
`default_stagnation_patience(N) = max(20, ceil(0.08·N))` stagnation checks when `--stagnation-patience` is not given,
with N the variables left after preprocessing. The prediction held in direction but not exactly: 25 split pairs
instead of about 15, and a win share of 0.72 instead of about 0.8. Where both solved (22 formulas), the median steps
ratio was 1.0, so the gain is formulas that a restart would have cut off, not faster solves; 14 of the 40 `scaled`
solves still came after at least one restart.

Limits of the evidence: one size (N = 1500) and one family. At N = 1000 (300 s) the scaled wait made no difference
(19 vs 19), and below 251 variables the default is unchanged at 20. `SolverConfig::default()` (the library) keeps 20.
Raw rows: `spinsat-lab/large-n-2026-12-24/results/patience2-final.jsonl` in the project files.

## Second size and the fixed solver (2026-12-25)

Two follow-ups, each planned before it ran.

- **N = 2000, 900 s, 48 formulas** (solver before PR #44): scaled 15/48, fixed 20 got 14/48, split pairs 4 to 3, p = 1. Too few
  split pairs to tell, as the plan warned (it had about a 0.2 to 0.3 chance of passing even with a real gain).
- **N = 1500, 600 s, 96 new formulas, on main after PR #44** (linear short-term memory update): scaled 43/96, fixed 20 got
  21/96, split pairs 26 to 4, p = 0.0001. PAR-2 788 vs 989 s. The scaled default holds on the fixed solver, and the gain
  is larger than before (I had predicted smaller). Where both solved, the scaled wait took 0.83 times the steps (median).

All models were checked. Rows are in the project files under `spinsat-lab/large-n-2026-12-24/results/` (`patience3-final.jsonl`, `patience4-final.jsonl`).
