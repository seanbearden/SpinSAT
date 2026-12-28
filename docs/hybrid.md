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

## Belief propagation first (optional, `--bp`)

`run_hybrid.sh` passes `--bp bin/bp5`. On a routed formula whose clauses all
have 3 literals, the hybrid first runs `bp5` (belief propagation with clause
weights learned from the formula, rounded marginals, then WalkSAT; source in
`tools/bp/`) for at most `--bp-cap` seconds (default 10). A model it returns is
checked against every clause before `s SATISFIABLE` is printed. A failure, a
wrong model or the cap hands the core to the Kissat + SpinSAT portfolio. It
never answers UNSAT. Structured formulas never reach it (the router sends them
straight to Kissat).

Simulated from solo runs (Xeon 2.1 GHz cloud container, 100 s limit, PAR-2, BP
10 s cap; plan fixed before computing, exploratory because BP was picked after
another study on the same public formulas):

| Set | Formulas | Solved: Kissat / portfolio / BP first | PAR-2 BP first minus portfolio [95% CI] |
|---|---|---|---|
| 2017/18 random track, planted | 285 | 275 / 285 / 285 | -2.61 [-3.33, -1.99] |
| 2017/18 uniform | 171 | 1 / 0 / 10 | -11.68 [-18.69, -4.67] |
| Fresh planted N 500-1000 (C) | 48 | 15 / 34 / 48 | -78.5 [-102.5, -56.0] |
| Fresh planted (C2) | 48 | 18 / 27 / 48 | -97.9 [-123.7, -71.7] |
| Unsatisfiable random 3-SAT (D) | 48 | 48 / 38 / 38 | +0.30 [0.24, 0.37] |
| Unsatisfiable random 3-SAT (D2) | 48 | 45 / 37 / 37 | +0.35 [0.28, 0.43] |

BP solved every planted formula here in under 0.6 s except one (b-750-11,
which SpinSAT solves). It does not help on unsatisfiable formulas: there the
cost is the portfolio's (Kissat's time doubles), plus about 0.3 s for BP.

## The SpinSAT lane's settings (2026-12-28)

`run_hybrid.sh` runs SpinSAT with `--preset planted` (zeta 0.003, the paper's rigidity, no
restarts, the PAWS finisher), starts it only after Kissat has had 10% of the limit alone
(`--spinsat-delay 500`), and then gives it a quarter of the core (`--spinsat-share 0.25`).
Sean chose this lane on 2026-12-28 over Sparrow and an empty slot.

Fresh formulas, Xeon 2.1 GHz cloud container, simulated from solo runs (plan fixed before the
runs; scaled to a 60 s and 100 s limit, so the delay was 6 s and 10 s):

| Entry after BP and Kissat | Fresh hard planted 3-SAT solved (48, Barthel 4.3, p0 .105-.12, N 1000/2000, 60 s) |
|---|---|
| nothing in the slot | 10 |
| SpinSAT `--preset planted`, v0.5.15 speed | 13 |
| SpinSAT `--preset planted`, with the faster kernels of PR 84 | 15 |
| Sparrow (for comparison) | 18 |

Cost on 48 fresh unsatisfiable random 3-SAT formulas (ratio 4.6, 100 s): +4.46 s PAR-2
[1.47, 9.52] with this schedule, against +13.03 [8.03, 19.03] for a plain 50/50 split.

## Measurements (2026-12-27)

Cloud container, Xeon @ 2.1 GHz, 4 jobs on 4 cores; Kissat 100 s, SpinSAT its
50 s half. Hybrid times simulated from solo runs and checked on 32 formulas
with the real program (solved status 32/32 agree, all 8 Kissat proofs verified
by drat-trim). This table measures the SpinSAT lane alone, without Satsuma.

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

Satsuma in front of the same Kissat, on a Xeon @ 2.3 GHz container, 3 to 4 jobs
at once, every model and proof checked against the original formula except where
noted:

| set | n | limit (s) | solved with | solved without |
|---|---|---|---|---|
| 2026 Main, sent in by three teams that break symmetry | 41 | 300 | 41 | 3 (published, 5000 s there) |
| 2026 Main, others where Satsuma uses symmetry | 27 | 300 | 18 | 17 |
| 2024 Main, not solved by plain Kissat in 2024 | 94 | 120 | 16 | 1 |
| 2023 Main, not solved by plain Kissat in 2023 | 146 | 120 | 40 | 26 |

Two of the proof checks (one in each of the first two rows) did not finish in
900 s. "Without" was run in the last two rows only where "with" gave an answer,
so those rows count gains and cannot show losses.
