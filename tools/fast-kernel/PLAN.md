# Fast kernel: do solve rates hold? Plan fixed 2026-12-28 05:16:06 UTC, before the kernel exists and before any test run

## What is tested
SpinSAT main (2c79d2b, after PR 84) computes every step in 64-bit, bit-identical to v0.5.15 ("exact").
A new kernel ("fast", switch `--fast-kernel`, off by default) will do the same Euler step in 32-bit floats,
16 clauses per instruction, clauses regrouped into blocks that share no variable, sums into dv in block order.
It changes rounding, so trajectories differ. The claim to test: **the distribution of steps to a solution is the same.**

## Formulas
Planted 3-SAT, scripts/gen_benchmarks.py gen_planted_3sat(n, ratio 4.3, p0 0.08, seed). New seeds, never used before:
formula f of size n uses generator seed 900000 + 1000*(n//100) + f.

## Runs
Paired: same formula, same solver seed, same total step cap (`--max-steps`, new option), exact vs fast.
Time limit far above what the cap needs, so only the step cap censors. Preprocessing on (default).

| Arm | Settings | N | formulas | solver seeds | pairs |
|-----|----------|---|----------|--------------|-------|
| A500 | default (auto zeta 0.01, squared rigidity, default restarts) | 500 | 100 | 1, 2, 3 | 300 |
| A1000 | default | 1000 | 100 | 1, 2, 3 | 300 |
| B1000 | `--preset planted` (zeta 0.003, paper rigidity, no restarts, finisher) | 1000 | 50 | 1, 2, 3 | 150 |

Step caps: set from a pilot of the EXACT kernel only (20 other formulas per arm, generator seeds 800000 + ..., solver seed 1),
as the smallest of 250k, 500k, 1M, 2M, 4M steps at which the exact kernel solves at least 50% of the pilot. Written below
as Addendum 1 before any fast-kernel solve-rate run. If no cap up to 4M reaches 50%, use 4M.

## Outcomes and rules (fixed now)
For each arm, with a bootstrap over formulas (10,000 resamples, formulas as clusters, percentile intervals):
1. D = solved fraction (fast) minus solved fraction (exact) at the cap, 90% interval.
2. R = ratio of median steps to solve, fast / exact, from Kaplan-Meier curves censored at the cap, 90% interval
   (if a median is not reached, use the 25th percentile for both; if that is not reached either, R is "not estimable").

Verdict per arm:
- HOLD: the interval of D lies inside [-0.10, +0.10] and the interval of R lies inside [0.67, 1.50].
- BROKEN: the interval of D lies entirely below -0.10 or entirely above +0.10, or the interval of R lies entirely outside [0.67, 1.50].
- UNDECIDED: anything else.

Overall: "solve rates hold" only if A500 and A1000 both HOLD. B1000 is reported on its own (smaller, so UNDECIDED is likely
even if nothing changed: with a discordance rate near 0.35 the 90% half-width of D is about 0.08 at 150 pairs, 0.056 at 300).

Expectation, stated before the runs: D near 0 and R near 1, because the dynamics are chaotic and 32-bit rounding acts as
a small perturbation of the start. A second seed of the exact kernel is itself a different trajectory; as a yardstick the
same statistics are computed for exact seed s vs exact seed s+10 on arm A500 (300 extra exact runs).

Also reported, not part of the verdict: every model the fast kernel prints is checked against the original formula
(a wrong model is a bug, not a rate); wrong answers must be 0. Steps per second of both kernels, with the machine named.

## Known limits, stated now
- One family (planted, ratio 4.3, p0 0.08), N up to 1000, step caps up to a few million. Nothing is shown about long runs
  where x_l approaches its cap (32-bit floats cannot add small increments above 1.7e7), uniform formulas, or wide clauses.
- The yardstick is exact vs exact with another seed, not a proof of equivalence.
- Runs happen on one cloud container; seconds are not comparable with the competition's machine.

---
## Addendum 1, written 2026-12-28 05:47:55 UTC, before any fast-kernel run on a pilot or test formula

**Pilot (exact kernel only, 20 formulas per arm, generator seeds 800000 + 1000*(n//100) + f, solver seed 1, cap 4M).**
Solved within 250k / 500k / 1M / 2M / 4M steps: A500 16, 18, 20, 20, 20 of 20; A1000 7, 9, 12, 12, 14; B1000 13, 15, 15, 16, 17.
All 51 models checked against the formula. Rows: pilot.rows.jsonl.

**Step caps by the rule above (smallest cap with at least 50% solved):** A500 250,000; A1000 1,000,000; B1000 250,000.

**What the fast kernel has been run on so far:** the 20 files of benchmarks/submission (speed and debugging) and the small
formulas inside the unit tests. Never on a pilot formula or a test formula.

**The kernel as built (differs from the sentence at the top in one way):** clauses of 1 to 3 literals go into blocks of 16,
and clauses of 4 to 6 literals into blocks of their own (preprocessing's variable elimination creates such clauses);
wider clauses and clauses with a repeated variable are done one at a time in 32-bit. No fused multiply-add.

**Run details fixed now.**
- Every run uses `-t 100000` so that only `--max-steps` ends it. Found while timing: preprocessing may use 10% of the
  time limit, so a short limit changes the formula the dynamics see; with this limit preprocessing always runs to its end.
- The yardstick rows are arm "Y500": the A500 formulas, exact kernel, solver seeds 11, 12, 13, paired with seeds 1, 2, 3.
- 3 runs at a time on the 4-CPU container. Step counts do not depend on load.

**Analysis details fixed now (an.py, written before the runs).**
- All runs of an arm are censored at the same cap, so the Kaplan-Meier curve is the plain share solved by each step count;
  its q-th quantile is the ceil(q n)-th smallest step count, "not reached" if that run hit the cap.
- Quantile for R: the median if both sides solve at least 60% at the cap, else the 25th percentile if both solve at least 35%,
  else R is not estimable and the arm cannot be HOLD.
- Bootstrap: 10,000 resamples of formulas with replacement (all 3 seeds of a formula move together), numpy generator seed
  20261228, 5th and 95th percentiles. A resample where the fast side does not reach the quantile counts as R = infinity,
  one where only the exact side does not reach it as R = 0 (both: dropped), so a side that often fails to reach the quantile
  pushes the interval outward rather than being ignored.

---
## Addendum 2, written 2026-12-28 06:40:38 UTC, before the runs it describes

**What is known at this moment.** A500 and A1000 are complete (600 rows each), B1000 has 42 of 150 pairs, the A500
yardstick has not started. By the registered rules: A500 UNDECIDED (D -0.023 [-0.067, +0.020] is inside the margin;
R 0.76 [0.62, 1.12] reaches below 0.67). A1000 UNDECIDED (D +0.070 [+0.020, +0.120] reaches above +0.10; R, on the 25th
percentile because the exact side solved 40%, 0.95 [0.78, 1.15]). So the overall verdict is already fixed whatever comes
next: **"solve rates hold" is NOT shown.** 0 wrong models so far.

**New question, raised by the data, so it needs new data.** At N=1000 the fast kernel solved MORE (47.0% against 40.0%,
53 pairs only-fast against 32 only-exact), and the interval of D excludes 0. One interval of six excluding 0 at the 90%
level is expected by chance about half the time, so this is not evidence yet.

**Replication, arm AR1000.** 100 new formulas, N=1000, generator seeds 960000 + f (never used), default settings,
solver seeds 1, 2, 3, cap 1,000,000, exact and fast paired, same binary (sha256 65bd0c1e3df96d12...), same an.py statistics.
- "The fast kernel solves more at N=1000" is CONFIRMED if the 90% interval of D on AR1000 alone lies above 0.
- NOT CONFIRMED if that interval includes 0. Then the A1000 excess is treated as chance, and the pooled estimate over all
  200 formulas is reported as the best estimate of D at N=1000.
- If the interval lies below 0, both are reported and nothing is concluded about direction.

**Yardstick at N=1000, arm Y1000.** The A1000 formulas, exact kernel, solver seeds 11, 12, 13 paired with seeds 1, 2, 3
(300 more exact runs), same statistics. It shows how far D and R move at this size from a change of seed alone.

Neither changes the registered verdict above. 4 runs at a time from here on.

---
## Addendum 3, written 2026-12-28 07:56:17 UTC: results

All 2,700 runs finished (1,800 registered, 900 of Addendum 2), plus the 60 pilot runs. 0 wrong models of 1,330 printed
(565 by the fast kernel), 0 odd exits, the fast kernel was in use in every fast run. Binary sha256 65bd0c1e3df96d12...
Machine: cloud container, Intel Xeon 2.30 GHz (family 6, model 167, AVX-512), 4 virtual CPUs.

| Arm | Pairs | Solved exact | Solved fast | D (90%) | R (90%) | Quantile | Rule |
|-----|-------|--------------|-------------|---------|---------|----------|------|
| A500 | 300 | 0.693 | 0.670 | -0.023 [-0.067, +0.020] | 0.762 [0.625, 1.123] | median | UNDECIDED |
| A1000 | 300 | 0.400 | 0.470 | +0.070 [+0.020, +0.120] | 0.951 [0.775, 1.152] | 25th | UNDECIDED |
| B1000 | 150 | 0.580 | 0.573 | -0.007 [-0.060, +0.047] | 0.889 [0.645, 1.248] | 25th | UNDECIDED |
| Yardstick A500 (exact seeds 11-13 vs 1-3) | 300 | 0.693 | 0.710 | +0.017 [-0.027, +0.060] | 0.824 [0.681, 1.078] | median | HOLD |
| AR1000 (Addendum 2) | 300 | 0.457 | 0.457 | 0.000 [-0.043, +0.040] | 1.120 [0.790, 1.424] | 25th | HOLD |
| A1000 + AR1000 pooled (not registered) | 600 | 0.428 | 0.463 | +0.035 [+0.003, +0.067] | 0.995 [0.824, 1.158] | 25th | HOLD |
| Yardstick A1000 (exact seeds 11-13 vs 1-3) | 300 | 0.400 | 0.480 | +0.080 [+0.030, +0.130] | 0.872 [0.714, 1.115] | 25th | UNDECIDED |

**Registered verdict: "solve rates hold" is NOT shown** (A500 and A1000 both UNDECIDED). No arm is BROKEN.

**Addendum 2 verdict: "the fast kernel solves more at N=1000" is NOT CONFIRMED** (AR1000: 36 pairs only-exact, 36 only-fast).
The A1000 excess is treated as chance. The N=1000 yardstick points the same way: the exact kernel with seeds 11-13 solved
48% of the A1000 formulas where its seeds 1-3 solved 40%, so the low side of the A1000 comparison was the exact kernel's
seeds 1-3 on those formulas, not something the fast kernel did.

**What went wrong with the plan.** The margin on R was too narrow for 300 pairs: a ratio of medians (or of 25th
percentiles) of these heavy-tailed step counts has a 90% interval about 0.6 to 1.1 wide even for a pure change of seed.
The plan's power estimate covered D only. A test that could show equality within these margins needs either several
times more formulas or a steadier statistic.

**Not part of any verdict (explore.py):** geometric mean of step counts capped at the arm's cap, second side over first,
paired, 90% interval: A500 fast/exact 0.906 [0.803, 1.020]; A1000 0.970 [0.888, 1.056]; B1000 0.942 [0.854, 1.031];
AR1000 1.020 [0.929, 1.115]; yardstick A500 0.851 [0.767, 0.944]; yardstick A1000 0.938 [0.840, 1.046].
Observation only: in both yardsticks the exact kernel's seeds 11-13 did better than its seeds 1-3 (the A500 interval
excludes 1). Two comparisons; not tested further here.

**Changes to an.py after the registered rows were in:** it was reorganised to add AR1000, the pooled row and the second
yardstick. The registered rows' numbers are identical before and after (results.txt).

**Time per run is not bounded by the step cap in B1000:** with `--preset planted` the finisher's local search runs
outside the step count; some runs took over a minute of CPU for 250,000 steps, under both kernels.
