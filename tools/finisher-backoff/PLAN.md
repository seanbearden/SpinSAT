# Back-off for the near-miss finisher: plan fixed 2026-12-28 08:33:04 UTC, before the back-off exists and before any run with it

## Why
SpinSAT main (ffbe695). With `--preset planted` (zeta 0.003, paper rigidity, no restarts, finisher: PAWS bursts of 100 N
iterations from each near-miss with at most 3 violated clauses) the finisher takes most of the CPU.
Measured on the 150 B1000 runs of the fast-kernel test (N=1000, fast kernel, cap 250,000 steps; hand.jsonl, exploratory):
- 86 of 150 solved, all 86 by the finisher, none by the dynamics alone. 48,033 handoffs, 22.5 ms each; finisher = 75% of CPU.
- A handoff that follows more than 1,000 steps without one ("first of a cluster"): 509 of them, 50 solved (9.8%).
  Positions 2-5 of a cluster 0.78%, 6-20 0.34%, 21-100 0.11%, beyond 100 0.02%. Beyond 100 = 36,082 handoffs, 791 of 1,053 s.
- Per CPU minute of finisher time: 269 solves at position 1, 21 at 2-5, 9 at 6-20, 3 at 21-100, 0.6 beyond 100.
  Dynamics plus first handoffs: about 12 solves per CPU minute. So late handoffs are a worse use of time than more steps.
- Consecutive starts differ in a median of 4 of 1,000 variables; exact repeats are 6-15%.
The thread that built the finisher saw the cost (unsolved runs: median 48-97% of CPU in failed bursts), found in a small pilot
that "a CPU-share guard hurt", and named back-off as the next lever, not run.

## The rule to test (switch, off by default; `--finisher-backoff g,cap,quiet`)
After a failed handoff the next one waits: g steps after the first failure in a row, 2g after the second, doubling up to cap.
A stretch of more than `quiet` steps with no near-miss (violated count outside 1..3) clears the waiting. Handoffs that the
tracker asks for during a wait are skipped. The dynamics are untouched either way.

## Pilot (tuning; formulas never used in a test)
48 planted formulas, N=1000, ratio 4.3, p0 0.08, generator seeds 810000 + f, solver seed 1, `--preset planted --fast-kernel`,
`-t 20`, 3 runs at a time. Settings: current (no back-off); (g, cap, quiet) = (32, 2048, 1000), (8, 2048, 1000),
(32, 8192, 1000), (128, 2048, 1000). Pick the back-off setting with the lowest PAR-2 (time if solved, else 40 s); ties by
more solved, then by the first in the list. If none has a lower PAR-2 than "current", the result is "no back-off found"
and the confirming test still runs with (32, 2048, 1000) so that the negative is measured, not assumed.

## Confirming test (fresh formulas, generator seeds 820000 + 1000*(n//100) + f; paired current vs chosen back-off)
| Arm | N | kernel | time limit | formulas | solver seeds | pairs |
|-----|---|--------|-----------|----------|--------------|-------|
| C1000d | 1000 | default | 30 s | 50 | 1, 2, 3 | 150 |
| C1000f | 1000 | fast | 30 s | 50 | 1, 2, 3 | 150 |
| C1600f | 1600 | fast | 60 s | 50 | 1, 2 | 100 |
All with `--preset planted`. 3 runs at a time on the 4-CPU container; the two runs of a pair are queued next to each other.
Outcomes per arm, bootstrap over formulas (10,000 resamples, seed 20261228, 90% intervals):
1. PR = PAR-2 (back-off) / PAR-2 (current), PAR-2 = wall seconds if solved, else twice the limit.
2. D = solved fraction (back-off) minus solved fraction (current).
Verdict per arm: BETTER if the interval of PR lies below 1; WORSE if it lies above 1; else UNDECIDED.
Overall claim "back-off helps the competition preset": at least two arms BETTER and none WORSE.
Every printed model is checked against its formula; wrong models must be 0.

## Known limits, stated now
- Wall-clock limits on a shared 4-CPU container: seconds depend on the machine and on load. Pairs run under the same load.
- One family (planted 4.3 / 0.08), two sizes, short limits (30-60 s against the competition's 5,000 s).
- The pilot picks among four settings on 48 formulas; the confirming test guards against that choice being luck.

## Note added 08:36:11 UTC, before any pilot run
- Binary for all runs: main ffbe695 plus the back-off switch, sha256 cff0f2104f4a341f... (a copy, not rebuilt during the test).
  Without the switch it repeats the earlier run of test-n1000-f014, seed 1, 60,000 steps: 1,727 handoffs, as before the change.
- Pilot generator seeds 810000 + f, f 0..19, are the N=1000 pilot formulas of the fast-kernel test (same seeds). They were used
  there only to pick step caps, never with the finisher. The other 28 are new.
- The solver's time limit is its own wall clock; the recorded time is the harness's wall time for the whole process.

## Addendum 1, 08:47:00 UTC: pilot result and the setting for the confirming test (written before any confirming run)
Pilot (240 runs, 0 wrong models of 187; pilot.rows.jsonl), solved of 48 and PAR-2 (40 s penalty):
| setting (g, cap, quiet) | solved | PAR-2 | finisher share of wall, unsolved runs | mean steps, unsolved runs |
|---|---|---|---|---|
| current | 36 | 12.68 | 51% | 850,639 |
| 32, 2048, 1000 | 37 | 12.11 | 21% | 1,523,035 |
| 8, 2048, 1000 | 38 | 11.19 | 19% | 1,500,140 |
| 32, 8192, 1000 | 38 | 11.42 | 15% | 1,573,207 |
| 128, 2048, 1000 | 38 | 11.43 | 15% | 1,587,264 |
Chosen by the rule (lowest PAR-2): **8, 2048, 1000**. Its pilot ratio is 0.88 [0.77, 0.98] (90% bootstrap, 2 gained, 0 lost), but it is the
best of four, so the true effect is probably smaller. Three of the four settings are within 0.25 s of each other: the choice among them is noise.
Finding about the measure: under a time limit the finisher's share is 39% of all wall time (51% in unsolved runs), not the 75% of the
step-capped runs, because a time limit cuts off the runs with thousands of handoffs.
Power, stated before the runs: paired PAR-2 differences in the pilot have an SD of about 5 to 6 s on a mean of 12.7 s. With 50 formulas and 2 or 3
seeds an arm's 90% interval for PR should be about +-0.07 to 0.10 wide on each side, so an effect of 0.90 has roughly even odds of a BETTER verdict per arm.
The registered verdicts stay as written. Added secondary outcome, reported beside them and not a verdict: PR pooled over the three arms
(sum of PAR-2 over all 400 pairs, bootstrap over the 100 formulas, counting an N=1000 formula's fast and default runs together).
Order of the runs: arm by arm (C1000f, C1000d, C1600f), pairs adjacent, which member of a pair goes first alternates. The three workers are
pinned to CPUs 0 to 2; CPU 3 is left for light editing and short compiles.

## Addendum 2, 10:05:43 UTC: result of the confirming test
800 runs (test.rows.jsonl, results.txt), 585 models, 0 wrong. Setting 8,2048,1000 against the current behavior:
| Arm | pairs | solved, current | solved, back-off | gained / lost | PAR-2 current -> back-off (s) | PR [90%] | D [90%] | finisher share of wall | verdict |
|---|---|---|---|---|---|---|---|---|---|
| C1000f (N=1000, fast kernel, 30 s) | 150 | 124 | 126 | 4 / 2 | 14.69 -> 14.08 | 0.959 [0.875, 1.052] | +0.013 [-0.013, +0.040] | 29% -> 13% | UNDECIDED |
| C1000d (N=1000, default kernel, 30 s) | 150 | 108 | 107 | 0 / 1 | 20.87 -> 21.27 | 1.019 [0.991, 1.058] | -0.007 [-0.020, 0.000] | 20% -> 8% | UNDECIDED |
| C1600f (N=1600, fast kernel, 60 s) | 100 | 61 | 59 | 0 / 2 | 54.85 -> 57.06 | 1.040 [1.006, 1.084] | -0.020 [-0.040, 0.000] | 6% -> 5% | WORSE |
**Registered verdict: NOT SHOWN** (needed two arms BETTER and none WORSE; got none BETTER and one WORSE).
Secondary, pooled over the arms: PR 1.018 [0.989, 1.053].
Decision: the back-off does not go into the solver. The switch is removed from the code again; backoff.patch (against the commit
of this record) holds it, so the test can be repeated. The binary of the test had the same rule with the search's older data layout;
the patched tree repeats its run of test-n1000-f014 (28 handoffs, 2,738,400 iterations, 1,699 held back).
Exploratory, after the fact (N=1000 arms): every solve in every arm came from the local search. Of the pairs both solved, about 60%
solved at the current run's first handoff (time ratio 1.02); runs solving within 2 to 19 handoffs took 8% to 12% longer with the back-off;
runs with 20 or more handoffs took about 20% less. At N=1600 handoffs are rare (6% of the time), so there is little to save and the
delay costs two solves. The pilot's 0.88 was the best of four settings on 48 formulas and did not repeat.
