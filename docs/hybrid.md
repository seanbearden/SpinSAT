# Kissat + SpinSAT portfolio (`spinsat-hybrid`)

A Main-track shape for SpinSAT: Kissat does the work, and SpinSAT gets a lane
only on formulas that look like random k-SAT, the one place its dynamics have
beaten a complete solver. On all other formulas Satsuma breaks symmetry before
Kissat starts, as in the 2026 winner (satsuma-iter + Kissat).

## How it works

1. **Router** (`src/route.rs`). Reads the CNF once. A formula is *random-like*
   when every clause has the same width k (3 to 7), no clause repeats a
   variable, at least 50 variables occur, and the spread of variable degrees is
   within 1.5x of what a random formula gives (Poisson: coefficient of
   variation 1/sqrt(kM/N)). Reading stops at the first clause of another
   width, so structured formulas cost only a few lines.
2. **Not random-like**: Satsuma looks for symmetry (`src/symmetry.rs`), see
   below. If it finds none, `exec` Kissat on the original formula. Same
   process, same arguments, same proof file: Kissat runs exactly as it would
   alone.
3. **Random-like**: Kissat and SpinSAT run as two child processes that never
   run at the same time. One runs for a 1 s quantum while the other is held
   with SIGSTOP, then they swap (`--spinsat-share` sets the split, default
   50/50). Single core throughout.

## Symmetry breaking

Satsuma (`satsuma fix`, with the flags its authors entered in 2026) adds
clauses that rule out mirror images of the same case. Kissat solves the new
formula.

- **Order.** The router reads the original formula, before Satsuma. Satsuma
  also simplifies, and of 442 random formulas with one clause width only 262
  still had one afterwards. When the router fires, Satsuma does not run: it
  found symmetry in none of 449 formulas from the 2017 and 2018 random tracks.
- **Limits.** 300 s of CPU (`--satsuma-cpu`, 0 switches it off) and three
  quarters of the machine's memory, at most 24 GB (`--satsuma-mem`). On the 400
  formulas of 2026 Main, 7 did not finish in 300 s and 14 GB.
- **When something goes wrong** (Satsuma missing, killed or out of memory,
  Kissat stopping on the new formula, a model or proof that fails its check),
  the proof is emptied and Kissat solves the original formula.
- **SAT** is printed only after the model is checked against the original
  formula.
- **UNSAT**: the proof starts with Satsuma's SR steps and Kissat appends its
  own. Kissat normally overwrites the file, so the build applies
  `scripts/kissat-append-proof.patch`. The program checks that Satsuma's part is
  still there before it prints UNSATISFIABLE. Register the proof checker `sr`,
  which accepts Kissat's DRAT steps too.
- **Licence.** Satsuma is MIT but links Cliquer (GPL-2.0-or-later), so a
  package that contains `bin/satsuma` is GPL. It is a separate program: nothing
  in this repository links to it. Built without Cliquer (`-DCLIQUES=0`) it
  missed 8 of the 12 graph colouring formulas of 2026 in 60 s.

## UNSAT and proofs

SpinSAT's dynamics cannot show that a formula has no solution. The lane never
claims it:

- SAT from SpinSAT is printed only after its model is checked against every
  clause. A model that fails is ignored and Kissat continues alone.
- UNSAT only ever comes from Kissat, and its proof from Kissat or from Satsuma
  and Kissat together. If SpinSAT stops without a model, Kissat gets the whole core.
- The price on a routed unsatisfiable formula is the CPU given to SpinSAT:
  about 2x Kissat's own time with the 50/50 split.

## Build and run

```bash
scripts/build_hybrid.sh          # Kissat sc2026 and Satsuma from the 2026 solver archives (SHA-256 checked) + SpinSAT
./run_hybrid.sh instance.cnf proof_dir
bin/spinsat-hybrid --route-only instance.cnf   # print the router's decision only
scripts/verify_hybrid.py --checker dsr-trim *.cnf   # run the entry, check every model and proof
```

`run.sh` is unchanged (SpinSAT alone, Experimental track).

## Measurements

See the pull request that added this file for the test plan, the results and
their limits. Raw rows and the plan fixed before any run are kept in the
project's shared folder (`sat-competition/portfolio-2026-12-27/`).
