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

## Measurements

See the pull request that added this file for the test plan, the results and
their limits. Raw rows and the plan fixed before any run are kept in the
project's shared folder (`sat-competition/portfolio-2026-12-27/`).
