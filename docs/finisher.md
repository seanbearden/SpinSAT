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
On a solve, stderr reports `c finisher: <handoffs> handoffs, <solved> solved`.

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
  (shipped) of their CPU in about 1,600 and 870 failed searches. There is no back-off after repeated failures yet.
- Tested on random 3-SAT only (planted and uniform), one seed per formula.
