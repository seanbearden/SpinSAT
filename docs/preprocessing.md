# Preprocessing

Before the first integration step the solver simplifies the formula (`src/preprocess.rs`). `--no-preprocess` turns
this off, and so do `--proof`, `--maxsat` and `--preset wide`.

## What runs

In this order. Unit propagation and pure-literal elimination run to a fixed point before step 1 and after steps
2, 3 and 4:

1. Subsumption: a clause that contains another clause is removed.
2. Self-subsuming resolution: a clause loses a literal when another clause makes that literal useless.
3. Bounded variable elimination: a variable is resolved away when that does not add clauses (at most 1,000 pairs).
4. Failed-literal probing: a variable is fixed when one of its values propagates to a conflict, or when both values
   force the same value on another variable.

Limits, unchanged since v0.5.20: a formula above 100,000 clauses is not preprocessed at all, and above 50,000 active
clauses steps 1, 2 and 4 are skipped. Preprocessing may use a tenth of the time limit (`-t`). When that runs out the
passes stop where they are, which is sound, and the formula is less reduced.

On planted 3-SAT at ratio 4.3 the passes remove about 2% of the variables (43 of 2,000 on
`benchmarks/submission/spinsat-17`), nearly all by variable elimination.

## The output is part of the recorded behavior

The integration starts from the formula these passes return. Which clauses are left, in which order, with which
literal first, and how the variables are renumbered all decide the order of the sums in a step, and so every step
count. A change to the output is a change to the recorded benchmarks and to the paper's measurements, like a change
of rounding in a kernel (`docs/kernels.md`).

**Keep it that way.** `src/preprocess_reference.rs` is the code of v0.5.20, compiled for the tests only. The tests in
`src/preprocess.rs` run both on the same formulas and require the same clauses in the same places, the same
assignments, the same eliminations, the same counts and the same number of deadline polls:

- `small_formulas_match_the_reference_at_every_poll`: 500 formulas of 1 to 14 variables with repeated literals,
  tautologies, units and repeated clauses. Each pass alone, the pipeline, and the passes in two orders the pipeline
  never uses. For a quarter of them, each pass is also stopped at every deadline poll.
- `odd_formulas_match_the_reference`: empty clauses, contradicting units, a variable in no clause, and a ring of
  exactly-one groups.
- `larger_formulas_match_the_reference`: 60 formulas of 20 to 80 variables at ratios 1.2 to 6 with 0% to 100%
  two-literal clauses, and two planted 3-SAT formulas of 200 variables.

A faster pass that returns a different formula needs a switch, off by default, like `--fast-kernel`.

One thing is not compared: the order of `fixed_vars`. v0.5.20 took it from a hash map, so it changed from run to
run, and nothing reads it in order.

## Speed (2026-12-28)

Until v0.5.20 every pass walked all clauses for each thing it did: each assignment, each candidate for elimination,
each clause checked against every other, and two copies of the whole formula per probed variable. The time grew
with the square of the formula's size. The passes now keep, for every literal, the list of clauses it is in, and
look only there.

Preprocessing alone, time limit off, best of 3 runs (old) and 5 runs (new). Machine: cloud container, Intel Xeon at
2.30 GHz (family 6, model 167), one run at a time, Rust 1.100.1, release build. Planted 3-SAT at ratio 4.3; the
first five rows are the medians of the four files of that size in `benchmarks/submission/`, with the lowest and
highest file in brackets.

| Variables | v0.5.20 | now | times faster |
| --- | --- | --- | --- |
| 500 | 0.147 s (0.146 to 0.216) | 0.0060 s (0.0058 to 0.0064) | 25 |
| 750 | 0.259 s (0.255 to 0.276) | 0.0091 s (0.0090 to 0.0092) | 28 |
| 1,000 | 0.461 s (0.451 to 0.469) | 0.0125 s (0.0125 to 0.0126) | 37 |
| 1,500 | 1.05 s (1.00 to 1.26) | 0.018 s (0.018 to 0.020) | 58 |
| 2,000 | 1.80 s (1.77 to 1.93) | 0.024 s (0.023 to 0.027) | 75 |
| 3,000 | 4.2 s | 0.031 s | 136 |
| 5,000 | 12.9 s | 0.055 s | 233 |
| 8,000 | 34.6 s | 0.109 s | 318 |

A second timing of the first five rows gave 147, 278, 527, 1,243 and 2,127 ms for the old code and 7.2, 11.3, 16.0,
24.4 and 22.8 ms for the new: the machine's spread between two timings is up to 20% for the old code and 35% for
the new.

Other formulas, same method (one file each):

| Formula | Clauses | What the passes find | v0.5.20 | now | times faster |
| --- | --- | --- | --- | --- | --- |
| Uniform 3-SAT, 2,000 variables, ratio 2.5 | 5,000 | 129 pure literals, 404 eliminations | 0.80 s | 0.015 s | 55 |
| Uniform 3-SAT, 2,000 variables, ratio 5.5 | 11,000 | 11 eliminations | 3.1 s | 0.024 s | 130 |
| Exactly-one groups with implications, 1,200 variables | 6,000 | 460 failed literals, 302 subsumptions, 60 strengthenings, 153 eliminations | 7.4 s | 0.089 s | 82 |
| 3-coloring of a random graph, 500 vertices | 5,150 | 661 eliminations, 24 subsumptions | 0.70 s | 0.0095 s | 74 |
| Uniform 5-SAT, 400 variables | 7,200 | nothing | 0.91 s | 0.024 s | 38 |
| Uniform 7-SAT, 150 variables | 10,500 | nothing | 1.9 s | 0.12 s | 16 |
| Uniform 3-SAT, 2,000 variables, ratio 1.5 | 3,000 | everything, by pure literals | 0.016 s | 0.0051 s | 3 |

On all 33 files the new code returns the formula the old code returns, and whole solver runs stopped at 20,000 steps
print the same lines (default settings and `--preset planted --fast-kernel`, 66 pairs of runs).

### What it is worth

The steps themselves are unchanged, so the gain is the time saved before the first step. In the 30-second runs of
`tools/finisher-backoff/` at 1,000 variables (`--preset planted --fast-kernel`), the 124 solved runs took a median of
2.6 s, of which about 0.5 s was preprocessing. At 1,600 variables and 60 s the median solved run took 9.2 s, of
which about 1.2 s was preprocessing. A run that is not solved loses the same seconds from its limit, which matters
little.

Measured directly: the 36 formulas of 1,000 variables that the pilot of `tools/finisher-backoff/` solved, run whole
with both builds, twice each, with a 20-second limit. 35 were solved all four times, with the same step count and
the same model from both builds. Taking the faster of each build's two runs, the median run went from 1.26 s to
0.82 s, the median saving was 0.50 s, and the total over the 35 fell from 107 s to 94 s. The machine was noisy
during these runs (two timings of the same build differed by 17% at the median), so a single pair says little; the
median saving is the preprocessing time of the table. The 36th formula sits at the limit: unsolved in both old runs
and in one new run, solved in the other.

### One case where a run changes

Where v0.5.20 ran out of its tenth of the time limit, it stopped partway and integrated a less reduced formula,
which one depending on the machine's speed. The same run now finishes preprocessing and starts from the formula
that a long limit always gave, so its step counts differ from v0.5.20's. From the table: that was any limit under
about 5 s at 1,000 variables, 18 s at 2,000 and 130 s at 5,000. `docs/kernels.md` notes one such case (an 8-second
limit).

## Not done

- The 50,000 and 100,000 clause limits were set for the old passes' cost and are kept, because lifting them would
  change the formula for every instance above them.
- Pure-literal elimination still reads every clause once per round. Formulas that dissolve by pure literals in many
  rounds are the cheap ones, and it was left alone.
- Not timed on a formula between 50,000 and 100,000 clauses, where only variable elimination runs.

Timing program and rows: `tools/preprocess-speed/`.
