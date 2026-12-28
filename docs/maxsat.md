# MaxSAT mode (`--maxsat`)

Off by default. With `--maxsat`, SpinSAT runs the same equations of motion for the whole time limit and reports
the assignment that left the least clause weight false.

**Measured result: it does not compete.** At equal time on the same machine it scored 0.62 against 0.98 for a
current local-search MaxSAT solver (NuWLS) and was better on none of 66 files. Ten times the time moved its
score to 0.64. The flag is kept as a measuring tool, not as a recommended solver. Details below.

## What it does

On a formula with no satisfying assignment the dynamics never stop, but the thresholded voltages
`y_n = sign(v_n)` still pass through assignments with few false clauses. The mode

- integrates with forward Euler and the SAT solver's step rule, parameters and per-clause `alpha_m` rule;
- counts the cost of `y` at every step from the clause functions (`C_m >= 1/2` means false) and keeps the best
  assignment, ordered by false hard clauses first and false soft weight second; every new best is recounted
  exactly;
- multiplies a soft clause's pull on the voltages by its weight divided by the mean soft weight (hard clauses
  pull with 1);
- skips preprocessing, restarts, the finisher and the CDCL fallback (the preprocessing keeps satisfiability, not
  the number of false clauses);
- stops early only at cost 0.

| flag | default | meaning |
| --- | --- | --- |
| `--maxsat` | off | run as an anytime optimizer |
| `--maxsat-cap <v>` | none | upper bound on a soft clause's long-term memory `x_l` (at least 1) |
| `--maxsat-leak <v>` | 0 | leak rate `lambda` in `dx_l/dt = alpha (C - delta) - lambda (x_l - 1)` for soft clauses |

`-t`, `-s`, `-z` and `--rigidity` apply as in the SAT solver. Input is plain `p cnf` (every clause soft, weight
1), the pre-2022 `p wcnf` format, or the 2022 format with `h` lines. Output follows the MaxSAT Evaluation:
`o <cost>` at every improvement, then `s SATISFIABLE` (or `s OPTIMUM FOUND` at cost 0, `s UNKNOWN` when no
assignment satisfied every hard clause) and `v <bit string>`.

The cap and the leak exist because, with no solution, `x_l` grows on every clause without limit. A leak makes
`x_l` settle at `1 + alpha (C - delta) / lambda`, so that memory follows recent frustration. Neither helped in
the tuning round below.

## Published memcomputing work on MaxSAT

- Traversa, Cicotti, Sheldon and Di Ventra, *Complexity* 2018 (arXiv:1710.09278), and Sheldon, Cicotti, Traversa
  and Di Ventra, *IEEE Trans. Neural Netw. Learn. Syst.* (arXiv:1807.00107): the Falcon solver of MemComputing
  Inc. against the local-search solvers CCLS and DeciLS on "delta-Max-E3SAT" (random 3-XORSAT with 1.25
  equations per variable, every variable in 3 or 4 equations, each equation written as 4 clauses). The measure
  is the time to reach 1.5% false clauses. The claim is linear time for Falcon up to millions of variables and
  exponential time for local search, which stalls above a few thousand variables. Falcon integrates
  self-organizing logic gates, not the 2020 equations SpinSAT uses, and its code is not public.
- Pei, Manukian and Di Ventra, *J. Mach. Learn. Res.* 21 (2020) (arXiv:1905.05334): weighted MAX-2-SAT with a
  planted optimum, built from frustrated loops on a bipartite graph. It is the MAX-SAT form of the mode problem
  of a restricted Boltzmann machine, which Manukian, Pei, Bearden and Di Ventra, *Commun. Phys.* 3, 105 (2020)
  (arXiv:2001.05559) use in training. The generator paper measures simulated annealing only.
- Not memcomputing but close in kind: Molnár, Kovács, Sumi and Ercsey-Ravasz, *Nat. Commun.* 9, 4864 (2018), a
  continuous-time analog MaxSAT solver.

Nothing published runs the 2020 SAT equations on MaxSAT. Sets C and D below rebuild the two published problem
families.

## The test

Fixed in writing before any test run (`tools/maxsat/PLAN.md`, with timestamped addenda): solvers, time limit,
files, measure, pass mark, and a stop rule of one tuning round and one test run.

**Solvers.** S0 is `spinsat --maxsat` as shipped. S1 is the one setting picked in the tuning round. NuWLS (Chu,
Cai and Luo, AAAI 2023; the local search inside the 2022 and 2023 MaxSAT Evaluation anytime winners) built from
its authors' source with defaults. CP-SAT of Google OR-Tools 9.15 with one worker. RC2 from python-sat only as a
source of proven optima. Loandra, CCLS, DeciLS and SATLike could not be fetched or built in this environment.

**Machine and time.** One cloud container, Intel Xeon 2.30 GHz, 4 cores; three runs at a time, each pinned to
its own core. Every solver gets 20 s of wall clock per file from process start, parsing included. These seconds
are not converted to any evaluation's hardware or time limit.

The SpinSAT binary under test was built once from commit `9d9e9e9` (version 0.5.15) and not rebuilt during the
test. A build of this branch after merging `main` at 0.5.18 printed the same sequence of costs on one set D file
(3 s, seed 1); nothing else was rerun with it.

**Files (67).**

| set | files | what |
| --- | --- | --- |
| A | 30 | MaxSAT Evaluation files without hard clauses, from benchmark-database.de: 16 random (2016), 8 max-cut and spin-glass (2016 crafted), 6 set covering (2022 incomplete unweighted) |
| B | 16 | MaxSAT Evaluation 2024 anytime unweighted track (hard and soft clauses), at most 1,000,000 clauses |
| C | 9 | delta-Max-E3SAT by the published recipe, 1,000, 10,000 and 100,000 variables, 3 seeds each |
| D | 12 | frustrated-loop weighted MAX-2-SAT (loop weights +4, +4, +4, -3), 200 and 2,000 nodes a side, loop density 0.3 and 1.0, 3 seeds each; planted optimum known |

Files were drawn with a fixed seed. The database did not serve about half of the 2024 files it lists, so set B
is a sample of the served ones.

**Measure.** Cost is the false soft weight of the last assignment a solver printed, recounted by the harness; a
run with no assignment satisfying every hard clause scores 0. Score per file is the MaxSAT Evaluation's
incomplete score `(1 + best known) / (1 + cost)`, with best known the lowest of RC2's proven optimum, the
planted optimum and every cost seen in the test.

**Pass mark.** Per set and pooled: mean score of SpinSAT minus mean score of the best reference solver of that
set, with a paired bootstrap 95% interval over files (10,000 resamples). "Competes" if the interval's upper end
is at or above -0.01.

**Tuning round** (10 practice files, 10 s, 13 settings, `tools/maxsat/runs/tune.jsonl`). Mean score:

| setting | mean score |
| --- | --- |
| `-z 0.1` | 0.859 |
| `-z 0.1 --rigidity paper` | 0.853 |
| `-z 0.1 --maxsat-cap 100` | 0.799 |
| `-z 0.01` | 0.790 |
| `-z 0.1 --maxsat-leak 0.01` | 0.765 |
| the other 8 cap and leak settings | 0.652 to 0.703 |

So S1 is `--maxsat -z 0.1`: the plain dynamics with the larger learning rate. Bounding the memory, the one
change made for optimization, lowered the score at every value tried. The tuning ran on an earlier container
(Xeon 2.10 GHz) before a restart; the test did not.

## Results

310 runs, `tools/maxsat/runs/test.jsonl`. No file ran twice, and the recount never came out above a solver's
own last reported cost (CP-SAT's final assignment was 2 to 11 below its last reported objective on 6 files; the
recount is used).

Mean score (1 is best known on every file):

| set | files scored | S0 shipped | S1 `-z 0.1` | NuWLS | CP-SAT |
| --- | --- | --- | --- | --- | --- |
| A | 30 | 0.796 | 0.819 | 1.000 | 0.640 |
| B | 15 | 0.203 | 0.203 | 0.913 | 0.801 |
| C | 9 | 0.313 | 0.404 | 1.000 | 0.250 |
| D | 12 | 0.797 | 0.809 | 0.992 | 0.804 |
| all | 66 | 0.596 | 0.621 | 0.979 | 0.653 |

One file of set B is left out because no solver found an assignment satisfying its hard clauses in 20 s.

Pass mark, S1 against the best reference solver (NuWLS in every set):

| set | S1 minus NuWLS | 95% interval | S1 better / equal / worse | verdict |
| --- | --- | --- | --- | --- |
| A | -0.181 | -0.222 to -0.143 | 0 / 1 / 29 | does not compete |
| B | -0.709 | -0.900 to -0.495 | 0 / 1 / 14 | does not compete |
| C | -0.596 | -0.661 to -0.533 | 0 / 0 / 9 | does not compete |
| D | -0.183 | -0.215 to -0.155 | 0 / 0 / 12 | does not compete |
| all | -0.358 | -0.436 to -0.287 | 0 / 2 / 64 | does not compete |

S0 fails the mark the same way (pooled -0.383, interval -0.463 to -0.307). NuWLS reached the best known cost on
56 of 66 files, CP-SAT on 4, S0 on 2 and S1 on 1.

What the sets show:

- **A.** The median cost of S1 is 1.21 times the best known. By family the mean score is 0.91 on max-cut, 0.84
  on random and 0.65 on set covering.
- **B (hard clauses).** SpinSAT found an assignment satisfying every hard clause on 4 of 16 files, NuWLS on 14
  and CP-SAT on 13. On those 4 files it improved on its first feasible assignment at most once in 20 s: the
  dynamics did not lower the soft cost while holding the hard clauses. S0 and S1 are the same run on those 4
  files, because the shipped rule already sets zeta to 0.1 at 6 or more clauses per variable.
- **C (the published delta-Max-E3SAT family).** False clauses after 20 s, mean of 3 files:

  | variables | S0 | S1 | NuWLS | CP-SAT | runs at or under 1.5% within 20 s |
  | --- | --- | --- | --- | --- | --- |
  | 1,000 | 2.92% | 2.64% | 1.35% | 3.83% | NuWLS 3 of 3 (0.2 to 0.4 s), others 0 |
  | 10,000 | 5.58% | 3.72% | 1.54% | 3.91% | none |
  | 100,000 | 8.63% | 6.04% | 1.70% | no assignment | none |

  SpinSAT never reached the 1.5% mark of the published tests. NuWLS reached it at 1,000 variables and stopped
  just short at 10,000 (1.52% to 1.56%), which matches the published statement that local search slows with
  size on this family, but the solver that scales past it there is Falcon, not these equations at this speed.
- **D (the frustrated-loop family).** Cost over the planted optimum, mean of 3 files:

  | nodes a side, loop density | S0 | S1 | NuWLS | CP-SAT |
  | --- | --- | --- | --- | --- |
  | 200, 0.3 | 1.154 | 1.144 | 1.000 | 1.031 |
  | 200, 1.0 | 1.211 | 1.234 | 1.000 | 1.395 |
  | 2,000, 0.3 | 1.227 | 1.218 | 1.029 | 1.141 |
  | 2,000, 1.0 | 1.474 | 1.372 | 1.0035 | 1.532 |

  NuWLS found the planted optimum on all 6 files with 200 nodes a side (RC2 proved it optimal on the 3 at
  density 0.3). SpinSAT found it on none.

Against CP-SAT, which was not the mark, S1 was better on sets A (28 of 30 files) and C (9 of 9), level on D (6
better, 6 worse) and worse on B (0 of 15); pooled difference -0.033, interval -0.138 to 0.062.

## Follow-up: ten times the time (exploratory)

The plan allowed one follow-up after the test: S1 with 200 s on the 64 files where it scored below NuWLS, to
bound what a 10 times faster implementation of the same dynamics could change. The reference solvers keep their
20 s runs (`tools/maxsat/runs/follow.jsonl`).

| set | S1 at 20 s | S1 at 200 s | NuWLS at 20 s | S1 at 200 s better / equal / worse than NuWLS at 20 s |
| --- | --- | --- | --- | --- |
| A | 0.819 | 0.844 | 1.000 | 0 / 3 / 27 |
| B | 0.203 | 0.203 | 0.913 | 0 / 1 / 14 |
| C | 0.404 | 0.483 | 1.000 | 0 / 0 / 9 |
| D | 0.809 | 0.809 | 0.992 | 0 / 0 / 12 |
| all | 0.621 | 0.643 | 0.979 | 0 / 4 / 62 |

Ten times the time moved the pooled score by 0.02 (difference to NuWLS at 20 s: -0.336, interval -0.414 to
-0.263). Of the 54 files with a feasible assignment at both limits, the cost at 200 s was the same on 37 and
lower on 17. No file of set B became feasible. The runs say why: outside set C the best assignment comes early
and then nothing better is visited. The median time of the last improvement in the 200 s runs was 1.2 s on set
A, 9.1 s on B and 5.6 s on D. Only set C was still improving (median 155 s), and there the false clauses after
200 s were 2.43%, 3.25% and 4.11% at 1,000, 10,000 and 100,000 variables, still above NuWLS at 20 s and above
the 1.5% mark.

So speed is not what holds this mode back. A faster integrator would reach the same plateau sooner.

![Score per file by problem set](maxsat-scores.png)

Score per file for SpinSAT (S1) at 20 s and 200 s, NuWLS at 20 s and CP-SAT at 20 s, by problem set. Dots are
files; diamonds are means with a 95% bootstrap interval over files. The 200 s series reran the 64 files where
SpinSAT scored below NuWLS; the other 2 scored files keep their 20 s run.

## Reading the result

- The comparison is against one strong incomplete solver and one general solver at 20 s. Loandra and the
  other anytime-track entrants were not available, and they would only move the reference up.
- SpinSAT's Rust integrator is slow per step, but the follow-up shows that speed is not the limit on three of
  the four sets: the trajectory stops finding better assignments within seconds.
- The memory cap and leak were meant to keep the dynamics moving on formulas with no solution. They were tried
  at 3 and 4 values each in one tuning round of 10 s runs, and each lowered the score. A different way of
  adapting the dynamics to optimization is not ruled out; these two are, at these values.
- With hard clauses the mode mostly fails to find any feasible assignment (4 of 16 files). A SAT call on the
  hard clauses first would be the obvious repair, and it would not be these dynamics doing the work.
- Set B is a sample of the 2024 files the database served, and sets C and D are generated here from the
  published recipes, not the authors' own files. The published tests of set C's family ran Falcon, whose code
  is not public, so this test says nothing about Falcon.

## Reproducing

`tools/maxsat/` holds the plan, the generators for sets C and D (`gen.py`), the downloader for sets A and B
(`fetch.py`, needs the three `wcnf_*` databases of benchmark-database.de), the timed harness (`run.py`,
`pool.py`, `mkjobs.py`), the wrappers for CP-SAT and RC2, the analysis (`analyze.py`), the figure (`plot.py`)
and every run record (`runs/`).
