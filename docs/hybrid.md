# Kissat + SpinSAT portfolio (`spinsat-hybrid`)

A Main-track shape for SpinSAT: Kissat does the work, and SpinSAT gets a lane
only on formulas that look like random k-SAT, the one place its dynamics have
beaten a complete solver.

## How it works

1. **Router** (`src/route.rs`). Reads the CNF once. A formula is *random-like*
   when every clause has the same width k (3 to 7), no clause repeats a
   variable, at least 50 variables occur, and the spread of variable degrees is
   within 1.5x of what a random formula gives (Poisson: coefficient of
   variation 1/sqrt(kM/N)). Reading stops at the first clause of another
   width, so structured formulas cost only a few lines.
2. **Not random-like**: `exec` Kissat. Same process, same arguments, same
   proof file: Kissat runs exactly as it would alone.
3. **Random-like**: Kissat and SpinSAT run as two child processes that never
   run at the same time. One runs for a 1 s quantum while the other is held
   with SIGSTOP, then they swap (`--spinsat-share` sets the split, default
   50/50). Single core throughout.

## UNSAT and proofs

SpinSAT's dynamics cannot show that a formula has no solution. The lane never
claims it:

- SAT from SpinSAT is printed only after its model is checked against every
  clause. A model that fails is ignored and Kissat continues alone.
- UNSAT, and its DRAT proof, only ever come from Kissat, which gets the proof
  path unchanged. If SpinSAT stops without a model, Kissat gets the whole core.
- The price on a routed unsatisfiable formula is the CPU given to SpinSAT:
  about 2x Kissat's own time with the 50/50 split.

## Build and run

```bash
scripts/build_hybrid.sh          # Kissat sc2026 from the 2026 solver archive (SHA-256 checked) + SpinSAT
./run_hybrid.sh instance.cnf proof_dir
bin/spinsat-hybrid --route-only instance.cnf   # print the router's decision only
```

`run.sh` is unchanged (SpinSAT alone, Experimental track).

## Measurements (2026-12-27)

Cloud container, Xeon @ 2.1 GHz, 4 jobs on 4 cores; Kissat 100 s, SpinSAT its
50 s half. Hybrid times simulated from solo runs and checked on 32 formulas
with the real program (solved status 32/32 agree, all 8 Kissat proofs verified
by drat-trim).

| set | n | PAR-2 Kissat | PAR-2 portfolio | difference [95% CI] |
|---|---|---|---|---|
| 2026 Main (router fires on 0 of 400) | 400 | - | same as Kissat | 0 |
| 2017/18 random track, planted | 285 | 10.35 | 2.78 | -7.6 [-11.9, -3.9] |
| 2017/18 random track, uniform | 171 | 199.4 | 200.0 | +0.6 [0, 1.9] |
| fresh planted 3-SAT, N 500-1000 | 48 | 145.7 | 79.3 | -66.4 [-91.8, -40.8] |
| random 3-SAT, unsatisfiable | 48 | 20.7 | 56.2 | +35.5 [21.7, 50.7] |

The last row is the lane's price. `--spinsat-cap <secs>` bounds it
(exploratory: a 25 s cap kept most of the gain and cut the cost to about 13 s);
the default is still no cap until a test fixed in advance says otherwise.
These are 100 s runs, not 5000 s on competition hardware.
