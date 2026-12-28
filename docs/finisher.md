# Near-miss finisher (`--finisher`)

Off by default. With `--finisher`, SpinSAT hands its own near-solutions to a short local search.

## What it does

While the voltages evolve, the thresholded assignment `y_n = sign(v_n)` sometimes violates only a handful of
clauses and then drifts away again without closing. The finisher counts the violated clauses `U` of that
assignment every step (the count stops after `k + 1`, so in the usual state it reads only a few hundred
clauses) and, at every **event**, runs one PAWS search (Thornton et al., *J. Autom. Reasoning* 2006,
doi:10.1007/s10817-005-9010-1) from a copy of the assignment:

- an event is the first step of an episode with `1 <= U <= k`, or a new low of `U` inside the episode;
  the episode ends when `U > k`;
- each search runs at most `budget x N` iterations with fresh clause weights and its own seed;
- the dynamics continue unchanged when the search fails, so a failed search costs only its own time.

| flag | default | meaning |
| --- | --- | --- |
| `--finisher` | off | turn it on with the defaults below |
| `--finisher-k <n>` | 3 | hand off when at most `n` clauses are violated (implies `--finisher`) |
| `--finisher-budget <v>` | 100 | local-search iterations per variable per handoff (implies `--finisher`) |

PAWS settings are fixed at `max_inc = 10`, sideways-move probability 0.15. When CaDiCaL feedback adds clauses,
the finisher rebuilds its copy of the formula. Every model it returns is verified against the formula.
At the end of a run, solved or not, stderr reports
`c finisher: <handoffs> handoffs, <solved> solved, <iterations> iterations, <seconds> s`,
so the time the local search took can be read off any run.

The search is a fixed function of formula, start, budget and seed. `the_search_is_the_recorded_function_of_its_inputs`
(in `src/finisher.rs`) holds it to 21 recorded results, so a change that alters one flip or one tie-break fails.

## Why these settings

Chosen on practice formulas (Barthel planted 3-SAT, ratio 4.3, p0 0.08, N = 1000 and 1600; uniform 3-SAT 4.2,
N = 2000) by replaying every hybrid from probe runs: PAWS with 100 iterations per variable beat probSAT and SAPS
and smaller budgets in every cell. A cap on the finisher's share of CPU time made it worse (it blocked the
early handoffs that succeed).

## Measured effect

Test fixed in advance (2026-12-27), on fresh formulas: 48 per condition, seed 3. It used an AVX-512 C++ port of
the same Euler dynamics with the same finisher, so that every arm could be replayed exactly. Times are CPU seconds
on one core of a 2.3 GHz Xeon cloud container, four jobs at once; they are not converted to competition hardware.
"Tuned" is zeta 0.003 with the Eq. 6 rigidity and no restarts; "shipped" is SpinSAT's default (zeta 0.01, the
code's C^2 rigidity, stagnation restarts). The ratio is the geometric mean of paired PAR-2, finisher over dynamics
alone, with a 99.2% bootstrap interval (Bonferroni over six cells).

| Condition (cap) | Settings | Dynamics alone, solved / 48 | With finisher | Best local search alone | PAR-2 ratio [99.2% CI] |
| --- | --- | --- | --- | --- | --- |
| Planted N=1000 (40 s) | tuned | 42 | 43 | 16 (PAWS) | 0.77 [0.49, 1.09] |
| Planted N=1000 (40 s) | shipped | 41 | 44 | 16 (PAWS) | 0.75 [0.41, 1.22] |
| Planted N=1600 (60 s) | tuned | 27 | 32 | 7 (PAWS) | 0.77 [0.53, 0.995] |
| Planted N=1600 (60 s) | shipped | 18 | 22 | 7 (PAWS) | 0.79 [0.51, 1.01] |
| Uniform 4.2, N=2000 (40 s) | tuned | 23 | 30 | 43 (probSAT) | 0.25 [0.12, 0.46] |
| Uniform 4.2, N=2000 (40 s) | shipped | 8 | 31 | 43 (probSAT) | 0.07 [0.03, 0.18] |

The finisher never made the dynamics worse in any cell. It beat both the dynamics alone and the best single
local search (picked after the fact) only at planted N=1600 with tuned settings. On the uniform formulas, PAWS
or probSAT alone was 4 to 11 times faster than dynamics plus finisher. All 1,008 reported models were checked.

With this binary itself (default settings, seed 3, `-t` equal to the cap, the same formulas; exploratory, tested
at alpha 0.05): at planted N=1000 and 40 s, `--finisher` solved 19 of 48 against 8 without it (11 gained,
none lost, exact McNemar p = 0.001; PAR-2 ratio 0.55, 95% CI 0.38 to 0.74). At planted N=1600 and 60 s it solved
1 of 24 either way. On the 8 formulas both solved, the median time ratio was 0.97. The binary runs about 8,000 Euler steps per CPU second on that machine, against about
130,000 for the AVX-512 port, which likely explains most of why it solves fewer of these formulas in the same time.

## Limits

- Two kinds of near-miss: close to a solution cluster the dynamics close within a fraction of a second anyway
  (small gain); far from it the dynamics can hover with `U <= 3` for seconds and the local search finishes
  in milliseconds (large gain).
- On formulas where plain local search is already strong (uniform random 3-SAT below threshold), PAWS or
  probSAT alone stays faster than dynamics plus finisher.
- Failed handoffs cost time. In the port at N=1000, runs that never solved spent a median 97% (tuned) and 48%
  (shipped) of their CPU in about 1,600 and 870 failed searches. A back-off after repeated failures was built and
  tested (below): it did not help, and is not in the solver.
- Tested on random 3-SAT only (planted and uniform), one seed per formula.

## What the handoffs cost (`--preset planted`, 2026-12-28)

Measured with this binary on 150 runs (50 planted formulas, N = 1000, ratio 4.3, p0 0.08, three seeds,
`--preset planted --fast-kernel`, stopped at 250,000 steps; exploratory, on formulas an earlier test had used):

- 86 runs solved, **all 86 by the local search**, none by the dynamics alone.
- 48,033 handoffs, 22 ms each on average, were 75% of the runs' time (1,053 of 1,403 s); in the slowest runs 94% to 97%
  (up to three minutes for steps that take six seconds).
- Where the solves come from. Call a handoff "first" if more than 1,000 steps passed since the last one:

  | handoff | number | solved | per CPU minute of local search |
  | --- | --- | --- | --- |
  | first after a quiet stretch | 509 | 50 (9.8%) | 269 |
  | 2nd to 5th in a row | 1,278 | 10 (0.78%) | 21 |
  | 6th to 20th | 2,941 | 10 (0.34%) | 9 |
  | 21st to 100th | 7,223 | 8 (0.11%) | 3 |
  | beyond the 100th | 36,082 | 8 (0.02%) | 0.6 |

  Consecutive starts differ in a median of 4 of 1,000 variables.
- A step count is therefore not a measure of time with the finisher on: compare runs by seconds, not by `--max-steps`.
- Under a time limit the share is smaller, because the limit cuts off the runs with thousands of handoffs:
  at 20 to 30 s and N = 1000 the local search took 29% to 39% of the wall time with the fast kernel
  (51% in runs that did not solve) and 20% with the default kernel.

## A faster local search, same results

The search now keeps each clause's weight and counts in one 16-byte record, uses 32-bit indices, and flips a
variable in two passes: one over its clauses with no clause-dependent branch, which notes the score changes, and
one that applies them in the old order. The single loop it replaces lost its time to one mispredicted branch per
clause (about 28 cycles per clause visit; the first pass now takes about 8).

It makes the same flips: on ten runs of the set above (the five with the most handoffs and five that solve)
handoffs, iterations, steps and models are identical, and the test named above holds 21 recorded searches.
Time of the local search on those runs, stopped at 30,000 steps, one run at a time on a quiet machine (Intel Xeon
2.30 GHz, family 6 model 167, cloud container; `tools/finisher-backoff/speed.csv`): the eight runs with handoffs
took 1.37 to 1.47 times less (median 1.46; for example 12.1 s to 8.7 s for 647 handoffs), about 191 ns to 137 ns
per iteration. Two timings of a run agree within 5%, most within 1%.

## Back-off after failed handoffs: built, tested, not kept

The table above suggested a rule: after a failed handoff wait `b` steps before the next, then `2b`, doubling up to a
cap, and clear the waiting after 1,000 steps without a near-miss. Late handoffs in a row look like a poor use of
time. The dynamics are untouched by it (tested: the same steps, and handoffs made plus handoffs held back equal the
handoffs of the plain run). The test says it does not help.

Plan, rules and verdicts were fixed before the rule was written (`tools/finisher-backoff/PLAN.md`). The setting was
picked on 48 practice formulas (240 runs of 20 s), where each of four settings beat the current behavior and the best,
8 steps doubling to 2,048, solved 38 against 36 with a PAR-2 0.88 times the current one. Confirming test on new
formulas: paired runs at equal time (`-t`), 50 formulas per arm, two or three seeds, `--preset planted`, three runs
at a time on a 4-CPU cloud container. PAR-2 counts an unsolved run as twice the limit; "ratio" is PAR-2 with the
back-off over PAR-2 without; 90% intervals from a bootstrap over formulas. All 585 models were checked.

| Arm | Pairs | Solved, current | Solved, back-off | Gained / lost | PAR-2 ratio [90%] | Local search's share of time | Verdict |
| --- | --- | --- | --- | --- | --- | --- | --- |
| N=1000, fast kernel, 30 s | 150 | 124 | 126 | 4 / 2 | 0.96 [0.88, 1.05] | 29% to 13% | undecided |
| N=1000, default kernel, 30 s | 150 | 108 | 107 | 0 / 1 | 1.02 [0.99, 1.06] | 20% to 8% | undecided |
| N=1600, fast kernel, 60 s | 100 | 61 | 59 | 0 / 2 | 1.04 [1.01, 1.08] | 6% to 5% | worse |

The registered claim needed two arms better and none worse. It got none better and one worse; pooled, the ratio is
1.02 [0.99, 1.05]. So the switch was taken out again. `tools/finisher-backoff/backoff.patch` holds it, with its
tests, for anyone who wants to repeat or extend the test.

- The pilot's 12% gain did not repeat: it was the best of four settings on 48 formulas.
- Why more steps bought no solves (read off the runs afterwards, not part of the plan). Every solve in every arm
  came from the local search. With the back-off, runs took 1.2 times the steps in the same time at N = 1000. But
  about 60% of solved runs solve at their very first handoff, where nothing changes; runs that solve within 2 to 19
  handoffs took 8% to 12% **longer**, because the back-off delays the handoff that would have solved; only runs with
  20 or more handoffs gained (about 20% less time). At N = 1600 handoffs are rare (6% of the time), so there is
  little to save, and the delay cost two solves.
- Not tested: the competition's 5,000 s limit, other families, a rule that waits only after many failures.
