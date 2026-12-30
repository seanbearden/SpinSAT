# Which planted formulas are hard: the Kesten-Stigum number (2026-12-30)

A planted formula hides a solution. How much its clauses give away about that solution decides whether it is
hard for every method we know, or only for some solvers. One number tells the two apart, so state it with every
planted benchmark:

    kappa = 6 a lam^2,    lam = (4 p0 - 1) / 3

Here a is the clause-to-variable ratio, p0 Barthel et al.'s parameter, and lam the mean product of two literals of a
clause (true +1, false -1). kappa = 1 at a = 3 / (2 (1 - 4 p0)^2). At ratio 4.3 that is p0 = 0.102.

| | What is known |
|---|---|
| kappa > 1 | A spectral algorithm finds an assignment that correlates with the hidden one, shown for a close variant of the model (Liu, Mohanty, Raghavendra, as cited by Pei). Belief propagation solves these files in seconds. |
| kappa < 1, p0 < 1/4 | No estimator of low degree does better than a constant at telling whether two hidden variables agree (Pei 2026, Theorem 1.1). |
| kappa < 1, p0 > 0.1212 | In a window of ratios below the threshold the formula does hold the information: a search without a time limit finds an assignment that correlates with the hidden one (Pei 2026, Theorem 1.3). At ratio 4.3 the window is p0 > 0.138, at 5.0 p0 > 0.1285. |
| kappa < 1, p0 > 0.0729 | The same close enough below the threshold, but only in the tree model of the formula (Pei 2026). At p0 0.12 it is proved from kappa 0.694. That it carries over to real formulas is open. |

`python3 scripts/planted_threshold.py --p0 0.12 --ratio 4.3` prints the number; `--kappa 0.9` instead of `--ratio`
gives the ratio to use.

## Our own runs, sorted by it

Files solved, N = 2,000, from the planted-family study of 2026-12-27/28 (Xeon at 2.3 GHz). SpinSAT and Kissat had
120 s a file, and 600 s on 8 of the 12 files of the sixth row. Belief propagation had up to 60 starts below the
threshold and 6 above it.

| Family | Ratio | kappa | Belief propagation | SpinSAT | Kissat |
|---|---|---|---|---|---|
| p0 0.16 | 4.3 | 0.37 | 0/4 | 0/4 | 1/4 |
| p0 0.16 | 5.0 | 0.43 | 0/4 | 0/4 | 0/4 |
| p0 0.12 | 4.3 | 0.78 | 1/4 | 0/4 | 0/4 |
| p0 0.12 | 5.0 | 0.90 | 3/4 | 1/4 | 0/4 |
| p0 0.08 | 4.3 | 1.33 | 4/4 | 0/4 | 0/4 |
| p0 0.08 | 5.0 | 1.54 | 12/12 | 12/12 | 3/12 |
| q-hidden 0.618 | 5.5 | 1.84 | 4/4 | 4/4 | 0/4 |

- **p0 0.08 at ratio 4.3 is above the threshold.** It is the family of the 2020 paper, of `benchmarks/submission` and of
  the studies of how SpinSAT slows down with size. That slowdown is a property of the solver, not of the formulas.
- **A family for a claim about hard problems needs kappa < 1.** Report the count of files that belief propagation solves
  beside it, because at these sizes the change is gradual.
- **The p0 0.16 rows are the clearest hard cases.** They lie in the window: the information is provably there, and
  low-degree methods provably miss it for large N. The p0 0.12 rows lie below the threshold but outside the window.

## Limits

- The bound concerns finding the hidden assignment. A solver may return any solution, and there may be others.
- It is a statement for N to infinity. Its constants are far too large to say anything about N = 2,000; there the table above
  is the evidence.
- It covers low-degree estimators. That is evidence of hardness, not a proof against every algorithm. Families whose pairs
  give nothing away can be easy for another reason: p0 = 1/4 is XOR-SAT, which Gaussian elimination solves.
- It holds for large N and for families without a bias of single literals. The 2017/18 komb files have a small
  one (about -0.04, in our imitation of them), so kappa = 2.4 is only a guide there.
- Pei's papers are preprints of November 2026. The hardness paper was read in full. Of the other,
  the results, the sections on reconstruction and the open problems were read, not the proofs in its sections 3 to 6. We
  checked no proof line by line.

## Sources

- W. Barthel et al., Hiding solutions in random satisfiability problems, Phys. Rev. Lett. 88, 188701 (2002).
- F. Krzakala, M. Mézard, L. Zdeborová, Reweighted belief propagation and quiet planting for random K-SAT, JSAT 8, 149
  (2014): the same line, as the stability limit of belief propagation.
- Yan Ru Pei, Low-degree hardness of recovery below the Kesten-Stigum threshold in planted 3-SAT (2026),
  https://doi.org/10.5281/zenodo.24023137
- Yan Ru Pei, Log-concavity and Kesten-Stigum tightness for planted 3-SAT broadcasts (2026),
  https://doi.org/10.5281/zenodo.24023169
