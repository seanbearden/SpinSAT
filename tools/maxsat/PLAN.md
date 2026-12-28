# SpinSAT on MaxSAT: plan, fixed before any test run

Written 2026-12-28 00:57 UTC (container clock), before any solver was run on a test file. Changes after
this point go in timestamped addenda at the bottom; nothing above them is edited.

## Question

Is SpinSAT, or its dynamics adapted for optimization, competitive on MaxSAT (leave as
little clause weight false as possible) against strong existing solvers, at equal time
on the same machine, on public problems?

## Prior published work this is measured against

- Traversa, Cicotti, Sheldon, Di Ventra, Complexity 2018 (arXiv:1710.09278), and
  Sheldon, Cicotti, Traversa, Di Ventra, IEEE TNNLS 2019 (arXiv:1807.00107): the
  Falcon memcomputing solver (MemComputing Inc., MATLAB, self-organizing logic gates;
  not the 2020 Bearden-Pei-Di Ventra equations SpinSAT integrates) against CCLS and
  DeciLS on "delta-Max-E3SAT": random 3-XORSAT, 1.25 equations per variable, every
  variable in 3 or 4 equations, each equation written as 4 clauses (5 clauses per
  variable). Metric: time to reach 1.5% false clauses. Claim: Falcon linear in size up
  to 2e6 (later 64e6) variables, local search exponential and stuck above a few
  thousand variables.
- Pei, Manukian, Di Ventra, JMLR 21 (2020) (arXiv:1905.05334): weighted MAX-2-SAT with
  a planted optimum from frustrated loops on a bipartite (RBM) graph. This is the
  MAX-SAT form of the RBM mode problem behind Manukian, Pei, Bearden, Di Ventra,
  Commun. Phys. 3, 105 (2020). Only simulated annealing was measured there.
- Related, not memcomputing: Molnar, Kovacs, Sumi, Ercsey-Ravasz, Nat. Commun. 9, 4864
  (2018), a continuous-time analog MaxSAT solver tested on MaxSAT 2016 files.
- Nothing in project memory or the SpinSAT repo has run SpinSAT on MaxSAT before.

## Solvers

- S0 `spinsat --maxsat`, shipped parameters (zeta by ratio, no cap, no leak, seed 42).
- S1 `spinsat --maxsat` with ONE setting chosen in the tuning round below.
- NuWLS (Chu, Cai, Luo, AAAI 2023; local search behind the 2022/2023 anytime-track
  winners), source from the authors' GitHub, default parameters, seed 1.
- CP-SAT (Google OR-Tools 9.15, PyPI), one worker, default parameters.
- RC2 (python-sat, PyPI), used only as a source of proven optima where it finishes.
- Not available: Loandra (a submodule is on a host this session cannot reach), CCLS,
  DeciLS, SATLike binaries (hosts not reachable). Said so in the report.

## Machine and time

This cloud container (Intel Xeon 2.10 GHz, 4 cores, AVX-512). Three jobs at a time, each
pinned to its own core. Every solver gets 20 s of wall clock per file from process start,
parsing included; SIGTERM at 20 s, SIGKILL 5 s later. SpinSAT's Rust code is about 10x
slower per clause update than the AVX-512 port another thread wrote; that is why the
one allowed follow-up below exists.

## Test files (67)

- A (30), MaxSAT Evaluation files from benchmark-database.de, unweighted, no hard
  clauses: 16 of track maxsat-random-2016, 8 maxcut of maxsat-crafted-2016, 6
  set-covering of incomplete-unweighted-2022. Drawn with Python random.Random(20261228)
  from the sorted hash lists.
- B (16), MaxSAT Evaluation 2024 anytime unweighted track (hard clauses), drawn the same
  way from the files with at most 1,000,000 clauses.
- C (9), delta-Max-E3SAT by the published recipe, N = 1,000, 10,000, 100,000, seeds 1-3.
- D (12), frustrated-loop weighted MAX-2-SAT by Algorithm 1 of arXiv:1905.05334,
  frustration index 0.2 (loop weights +4, +4, +4, -3), n = m = 200 and 2,000 nodes a
  side, loop density 0.3 and 1.0, seeds 1-3. Planted optimum cost = 3 x loops.

## Tuning round (one, on practice files only)

Practice files: the next 2 random-2016, 1 maxcut, 1 set-covering and 2 anytime-2024
files in the same shuffled lists, delta N = 1,000 and 10,000 with seed 900, frustrated
loops n = 200 and 2,000 at density 0.3 with seed 900. 10 s per run.
Grid: cap in {none, 10, 100} x leak in {0, 0.01, 0.1, 1} (cap and leak not combined),
each at zeta 0.01 and 0.1; then the best of those also with `--rigidity paper`.
S1 = the setting with the highest mean score on the practice files (score defined
below, best known = best over the grid). No second round.

## Measures

- Cost = weight of false soft clauses of the solver's last reported assignment,
  recounted by my own checker from the printed assignment. A run with no assignment
  that satisfies every hard clause scores 0.
- Score per file = (1 + best known) / (1 + cost), the MaxSAT Evaluation's incomplete
  score. Best known = lowest of: RC2's proven optimum, the planted optimum (D), and
  every cost seen in this test.
- Set C also: whether and when each solver first reports at most 1.5% false clauses.

## Marks, fixed now

- M1 (competes on quality), judged per set and pooled: difference in mean score, S1
  minus the best reference solver of that set (picked after the fact, which favours
  the references), with a paired bootstrap 95% interval over files (10,000 resamples).
  "Competes" if the interval's upper end is at or above -0.01. "Does not compete"
  otherwise. S0 is reported the same way.
- M2 (published claim, set C): count of files on which each solver reaches 1.5% within
  20 s, by size. The published claim predicts local search fails from a few thousand
  variables up.

## Stop rule

One tuning round, one test run, no retuning or reruns after test results are seen.
A clear "does not compete" is reported as the result. One follow-up is allowed and
labelled exploratory: S1 with 200 s (10x) on the files where it lost, to bound what a
10x faster implementation could change.

## Addendum 1 (2026-12-28 00:59 UTC, before any solver run)

The benchmark database lists some hashes it does not serve ("Hash not found"). Such a
file is skipped and the next one in the same shuffled list takes its place. fetch.py
prints every skip.

## Addendum 2 (2026-12-28 01:01 UTC, before the tuning round finished and before any test run)

- Harness smoke test at 00:59-01:00 UTC used practice files only (P-loops n=200,
  P-delta n=10,000, the two practice A-random / B files), 5-8 s, to check that costs
  are recounted correctly. No test file has been opened by any solver.
- Half of the drawn 2024 anytime files were not served by the database (12 skipped
  for 18 kept), so set B is a sample of the served files only.
- Set A's "maxcut" family label in the database also covers `s2v*` spin-glass files.

## Addendum 3 (2026-12-28 01:08 UTC, tuning round done, before the test run)

Tuning (130 runs, tune.jsonl): the best setting on the practice files is `-z 0.1` with
no cap and no leak (mean score 0.859); `-z 0.1 --rigidity paper` 0.853; every cap and
every leak scored lower (0.66 to 0.80). So S1 = `--maxsat -z 0.1`. On files with at
least 6 clauses per variable S0 already uses zeta 0.1, so S0 and S1 are the same run
there. One practice file (B-anytime24-6cc15c48) got no assignment satisfying its hard
clauses under any setting. Test run starts now: 310 jobs.

## Addendum 4 (2026-12-28 04:04 UTC)

The session was cut off at 01:14 UTC by a usage limit and the container was frozen
until 04:03 UTC. 97 of the 310 test runs had finished. On waking, the container reports
a different CPU (Intel Xeon 2.30 GHz, 4 cores; before: 2.10 GHz), so those 97 runs were
not on the machine the rest would use. They are kept in test_partial_machine1.jsonl
and not used. All 310 test runs start again now on the 2.30 GHz machine, same job
list and order (test.jobs), into test.jsonl. No test result had been looked at beyond
the harness's progress lines; settings and marks are unchanged. The tuning round ran
on the 2.10 GHz machine and is not repeated.

## Addendum 5 (2026-12-28 04:39 UTC, after the test run was analysed)

The test run (310 runs, test.jsonl) finished at 04:38 UTC on the 2.30 GHz machine and
was analysed once, as fixed above. Result of mark M1: "does not compete" in every set
and pooled, for S0 and S1 (best reference solver is NuWLS in every set). No retuning.

The one allowed follow-up starts now and is exploratory: S1 (`--maxsat -z 0.1`) with
200 s on the 64 files where its score was below NuWLS's (A 29, B 14, C 9, D 12), same
harness, three at a time on cores 1-3, into follow.jsonl (job list follow.jobs). The
reference solvers are not rerun: the comparison is S1 at 200 s against the references
at 20 s, as a bound on what a 10x faster implementation of the same dynamics could
change. If S1 at 200 s finds a cost below the best known, the best known is lowered for
that comparison.
