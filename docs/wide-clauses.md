# Long clauses (`--preset wide`)

`--preset wide` is short for `--no-preprocess --rigidity paper -z 1 --finisher --finisher-k 10`. Restarts stay on,
and options given after the preset override it. The default settings are unchanged.

The settings were tuned on Ramsey colorings (one variable per edge, clauses of 3 to 15 literals). They were then
tested, with the pass mark fixed first (`tools/wide-clauses/PLAN.md`), on 24 satisfiable puzzles of other kinds:
van der Waerden partitions, uniform random 5- and 7-SAT below the threshold, and random two-colorings of
hypergraphs.

## Result

3 seeds, 30 s each, 3 runs at a time, spinsat 0.5.19, cloud container (4 cores, AVX-512). Solved runs, then PAR-2 in
seconds. Every solution was checked against the clauses.

| puzzles | runs | default | default + finisher | equations alone | `--preset wide` | Kissat | probSAT |
| --- | --- | --- | --- | --- | --- | --- | --- |
| van der Waerden | 30 | 28 / 7.3 | 28 / 5.5 | 27 / 8.7 | 28 / 4.3 | 30 / 0.4 | 26 / 8.1 |
| random 5-SAT | 12 | 8 / 22.5 | 12 / 0.5 | 5 / 39.6 | 12 / 0.2 | 7 / 33.4 | 12 / 0.0 |
| random 7-SAT | 12 | 0 / 60.0 | 5 / 37.6 | 5 / 40.7 | 12 / 0.6 | 4 / 44.2 | 12 / 0.2 |
| two-colorings | 18 | 12 / 22.3 | 18 / 0.4 | 18 / 0.6 | 18 / 0.0 | 18 / 1.0 | 18 / 0.0 |
| all | 72 | 48 / 22.4 | 63 / 8.7 | 55 / 17.2 | 70 / 1.9 | 59 / 13.4 | 68 / 3.4 |

PAR-2 of the preset minus the default: -20.5 s, 95% interval -30.7 to -11.0 (bootstrap over puzzles). No family got worse,
so the mark was met.

## What it does and does not show

- "Equations alone" is the preset without the finisher, "default + finisher" is the default with the finisher from 10
  violated clauses and no preprocessing. These two columns and probSAT were added after the main result was known.
- Both parts are needed: the dynamics with these settings solve 55 and the finisher on the default dynamics 63, against
  70 together. The finisher is the larger part.
- The finisher is a local search, and a plain local search does about as well: against probSAT the preset is 1.5 s
  better in PAR-2, interval -3.9 to +0.1. On random k-SAT probSAT is slightly faster.
- Kissat is a weak yardstick on random formulas. On the structured family, van der Waerden, it is the best of the six.
- On Ramsey colorings themselves the preset ties Kissat and loses to NuWLS and probSAT.
- 24 small puzzles (34 to 200 variables), all satisfiable, one time limit. Nothing here covers 3-SAT, larger puzzles or
  industrial formulas.

Harness and raw runs: `tools/wide-clauses/`.
