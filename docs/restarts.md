# Restarts and the rigidity term above 1,000 variables (2026-12-24)

Planted 3-SAT (Barthel et al. 2002), ratio 4.3, p0 0.08, ζ = 0.01, forward Euler, seed 42, on a 4-core container with
4 solves at a time. Every model was checked. The plan was fixed before the runs, with dated addenda. Raw rows and the
harness are kept with the project's lab notes (`large-n-2026-12-24`).

## Restarts

"On" is the default: `cycling` restarts after 20 checks of 5,000 steps with no new best. "Off" is `--no-restart`.

| Stage | N | Limit | On | Off | Split pairs (off wins / on wins) |
|---|---|---|---|---|---|
| screen | 1000 | 120 s | 1/8 | 4/8 | 3 / 0 |
| screen | 1500 | 120 s | 0/8 | 1/8 | 1 / 0 |
| confirm | 1000 | 200 s | 9/24 | 14/24 | 5 / 0, exact sign test p = 0.0625 |
| confirm | 2000 | 300 s | 3/24 | 3/24 | 2 / 2, p = 1 |
| benchmarks/submission files 09-20 (exploratory) | 1000-2000 | 300 s | 3/12 | 5/12 | 4 / 2 |

The confirmatory test (Holm, 0.05) was not met at either size, so the default stays. At N = 1000, turning restarts off
never lost a formula, and it took a median 0.76 of the steps when both settings solved. At N = 2000, two formulas were
solved only after one or two restarts. A restart is triggered after 100,000 steps, and a solve at N = 1000 takes a
median of 350,000 to 400,000 steps, so that limit is probably too short at this size. A patience that grows with N is
the next thing to test. Use `--stagnation-patience N` to set it.

## Rigidity term

The code's rigidity term is (1 + ζx_l)·C_m·(1 − x_s)·½(q − v), which has size C_m². The paper's Eq. (6) gives size
C_m. `--rigidity paper` switches to the paper's form. At N ≥ 1000 it cut the median x_l about twelvefold and raised the
max/median x_l contrast about eightfold, as predicted. It did not solve more formulas, which was the prediction that
mattered: 1/16 against 1/16 in the screen, and 0/16 combined with β = 5. The code's form stays the default.

## α and β

Rescaling (α, β) = (5, 20) to (20, 40), which keeps a = α/β², solved 15/24 against 14/24 at N = 1000. The median step
ratio was 0.65 over the 11 formulas both solved, with a spread of 0.24 to 2.15. That is outside the [0.7, 1.4] band
predicted for exact equivalence.
