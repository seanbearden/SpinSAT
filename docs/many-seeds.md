# Many seeds of one formula: `--seeds`

```bash
spinsat formula.cnf --seeds 1-64 --max-steps 200000 > rows.csv
spinsat formula.cnf --seeds 3,7,20-29 --timeout 600
```

For measuring how often, and after how many steps, a formula is solved. It
runs eight seeds side by side on one core and prints one CSV line for each as
it ends:

```
seed,status,steps,restarts,integration_time,peak_xl_max,final_dt,best_unsat
4,SATISFIABLE,1822,0,8.211954e2,1.514822e1,3.217735e-1,0
```

**Every seed takes exactly the steps it takes alone.** The line for seed 4 has
the numbers that `spinsat formula.cnf -s 4` with the same options prints, so
rows from both can be pooled and compared, and older single runs of the same
version stay valid.

What it does not do:

* **It does not solve one formula sooner.** `spinsat formula.cnf` is still the
  way to get an answer. Each of the eight runs advances more slowly than it
  would alone; together they advance faster.
* **It has no time per seed.** Eight runs share the core, so there is no such
  number. Compare steps, or time single runs.
* It prints no assignments. Each one is checked against the formula before its
  line says `SATISFIABLE`.

Details:

* `--max-steps` is each seed's own limit. `--timeout` is for the whole
  command. A seed cut off by it is `TIMEOUT`, and its step count then depends
  on the machine; a seed that reaches `--max-steps` is `UNKNOWN`.
* Lines come in the order in which seeds end, not in the order given.
* Only plain Euler (the default method), with any restarts, parameters and the
  finisher. The program refuses other methods, `--fast-kernel`, `--ser`,
  `--sparse-engine`, `--activity-threshold`, CaDiCaL, `--proof` and
  `--maxsat`.
* If the input or preprocessing settles the formula, no seed matters and the
  usual `s ...` answer is printed instead of the lines.
* The runs' state takes about 256 bytes per clause and 256 per variable.

## Why it is faster

A step reads three voltages per clause from anywhere in memory and adds three
numbers back. With one run, a vector instruction has to collect its eight
values from eight places, and two of the eight sums may hit the same variable,
which needs care (`docs/kernels.md`). With eight runs of one formula, the
eight values of a variable lie side by side and belong to different runs: one
plain load, one plain store, no conflicts. The price is eight times the
state, so the gain shrinks once that no longer fits the caches.

Three more things keep it close to that ideal (`src/batch.rs`):

* a clause's memories, weight and `C_m` for all eight runs lie on four
  neighbouring cache lines. In arrays of their own they were a multiple of
  4,096 bytes apart, and the processor took a store to one for a store to
  another;
* the memories are brought up to date when the next step reads them, so a step
  passes over the clauses once;
* when a run ends, the next seed takes its place. The last two runs are
  finished one at a time.

## Measured speed

Wall time of one program start per seed, divided by the wall time of one
`--seeds` run over the same seeds, on one core; start-up, reading and
preprocessing count in both. Median of 5 rounds (3 for scalar), lowest and
highest in brackets. Intel Xeon at 2.10 GHz (family 6, model 207), a shared
cloud machine, 2026-12-29; version 0.5.23 plus this change. The formulas have
a hidden solution and are otherwise like random ones, at 4.3 clauses per
variable (3-SAT), 20 (5-SAT) and 85 (7-SAT).

| Formula | Seeds, solved | AVX-512 | AVX2 | scalar |
|---|---|---|---|---|
| 3-SAT, 100 variables | 64, 64 | 5.67 (5.54 to 5.86) | 3.64 (3.60 to 3.67) | 2.68 (2.64 to 2.72) |
| 3-SAT, 250 variables | 32, 29 | 2.75 (2.65 to 2.89) | 1.71 (0.93 to 1.73) | 2.10 (2.09 to 2.11) |
| 3-SAT, 500 variables | 24, 16 | 2.38 (2.34 to 2.39) | 1.59 (0.85 to 1.71) | 1.87 (1.86 to 1.88) |
| 3-SAT, 1,000 variables | 24, 0 | 2.26 (2.22 to 2.29) | 1.66 (1.58 to 1.98) | 2.22 (2.16 to 2.27) |
| 3-SAT, 2,000 variables | 24, 0 | 2.35 (2.33 to 2.44) | 1.73 (1.19 to 1.93) | 2.44 (2.44 to 2.52) |
| 3-SAT, 8,000 variables | 16, 0 | 3.25 (3.13 to 3.30) | 1.91 (1.78 to 1.92) | 2.56 (2.42 to 2.56) |
| 3-SAT, 50,000 variables | 16, 0 | 2.30 (2.09 to 2.47) | 1.28 (1.22 to 1.36) | 1.58 (1.58 to 1.61) |
| 5-SAT, 200 variables | 24, 1 | 3.45 (3.00 to 3.61) | 2.88 (1.97 to 2.98) | 3.03 (2.93 to 3.09) |
| 7-SAT, 90 variables | 24, 0 | 4.84 (4.02 to 5.14) | 4.32 (4.18 to 4.36) | 3.70 (3.22 to 3.74) |

All 248 seeds of all three kernels gave the same line as their single run, in
every round. At 100 variables much of the gain is that the program starts
once. A few AVX2 rounds took twice as long as their neighbours (the lowest
numbers in brackets): the machine is shared, and seven more rounds each at 250
and 500 variables gave medians of 1.73 and 1.60 with no round below 1.24.

AVX2 gains less because four runs fit in one of its registers, so each step is
two halves. Not timed: AMD, ARM (tested for equal bits only, in an emulator),
and the competition's machine.

## Tests

`tests/batch.rs` compares every seed with its single run, on the raw bits of
every number, for each kernel the machine has: clause widths 1 to 70, clauses
with a variable twice, all restart modes, changed parameters, step limits, and
0 to 21 seeds. It compares solutions with `solver::solve` after several
restarts, with and without the finisher, and the program's lines with what
single runs of the program print. Of 45 errors planted in the code it catches
42; the other three change no answer. Separately, 384 seeds of 16 combinations
of formula and options were compared with single runs, and none differed.
