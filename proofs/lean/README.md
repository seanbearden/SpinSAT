# Machine-checked math behind SpinSAT

Lean 4 (v4.37.0) proofs, on Mathlib `v4.37.0` (commit `b19a33db3379b26e9dd8e640ee93c4f0548fca0a`),
of statements about the digital memcomputing dynamics in Bearden, Pei & Di Ventra,
*Sci. Rep.* 10, 19741 (2020) ("the paper", "SM" = its supplement) and in `src/dmm.rs` /
`src/integrator.rs`.

```bash
cd proofs/lean
lake exe cache get      # prebuilt Mathlib
lake build              # builds every file
lake env lean SpinSATProofs/Audit.lean   # prints the axioms of each main theorem
./check.sh              # all of the above, each file elaborated synchronously; fails on any doubt
```

No `sorry`, no added axioms: `Audit.lean` reports only Lean's standard three,
`[propext, Classical.choice, Quot.sound]`, for all 80 main theorems (`gauge_holds` needs only
`propext`).

`#print axioms` alone is not enough on Lean 4.37+: with asynchronous elaboration, a theorem whose
proof failed at a heartbeat limit can still be listed as depending on no axioms. `check.sh`
elaborates every file with `-D Elab.async=false`, fails on any error or `sorry` in any file, and
fails unless every line of the audit names only the three standard axioms. All 80 pass it
(the first 55 were rebuilt this way on 2026-12-30 with Lean 4.37.0 and Mathlib `b19a33db`).

## Model as formalised

- Literal value `(1 - q v_i)/2`; `C_m = min` over the clause's literals (an empty clause gives 1,
  as the code's fold does).
- Voltage field `v̇_i = Σ_m x_l x_s G_{i,m} + (b + ζ x_l)(1 - x_s) R_{i,m}` with the bare constant
  `b` (the paper's "1") kept as a parameter, and rigidity `R = q · C^p` on the holding literal:
  `p = 1` is the paper's Eq. 6 / SM Eq. 17, `p = 2` is the code's default (`rigidity_linear = false`).
- `ẋ_s = β(x_s + ε)(C - γ)`, `ẋ_l = α(C - δ)`, with `0 < δ < γ < 1/2`.
- The box is kept by projection (continuous time) or by clamping (Euler, as the code does).

## Results

| File | Theorem | Statement | Status |
|---|---|---|---|
| Basic | `Cm_mem_Icc` | `C_m ∈ [0,1]` whenever `v ∈ [-1,1]^n` | proved |
| Basic | `stop_sound` | if every `C_m < 1/2` then thresholding `v` satisfies every clause (no box needed) | proved |
| FixedPoints | `fixed_uncapped_iff` | without the `x_l` cap, for `p ≥ 1` and any gradient term: a point of the box is a fixed point of the projected flow **iff** every `C_m = 0`, `x_s = 0`, `x_l = 1` | proved |
| Capped | `capped_spurious_fixed_point` | **with** the cap `x_l ≤ X` (the code's `10^4 M`), the satisfiable formula `(y1∨y2∨y3)∧(¬y1∨¬y2∨¬y3)` has the fixed point `v = 0, x_s = 1, x_l = X` with every `C_m = 1/2`, for all parameters, both rigidity forms, any `X ≥ 1` | **counterexample** to "the only equilibria are solutions" (SM Sec. VI) once the cap is included |
| Capped | `uncapped_voltages_frozen` | without the cap, the same formula from `v = 0, x_s = 1`, equal `x_l`: voltage and `x_s` fields vanish while `x_l` grows linearly, so the voltages never move and the instance is never solved | **exception** to SM Prop. XI.1 (a measure-zero set of starts) |
| Memory | `violated_budget` | clamped-Euler `x_l` (start 1, fixed `α`, no cap): `Σ_k dt_k · #{m : C_m ≥ 1/2} ≤ 2δ M T + (2/α) Σ_m (x_l,m(K) - 1)` | proved |
| Symmetry | `step_scale`, `iterate_scale`, `voltages_identical` | one Euler step of the code's scheme (linear `x_s` update, clamps, adaptive `dt = clamp(1/max|v̇|)`) commutes with `α→λ²α, β→λβ, b→λb, x_l→λx_l` (floor and cap scaled), `dt` bounds `/λ`; so voltages and `x_s` agree at every step and step counts are identical | proved |
| Symmetry | `flow_scale` | the same symmetry for the unprojected ODE with `t → t/λ` | proved |
| Basin | `orthant_step` | if each clause has a true literal (under assignment `a`) on a variable in `I`, `sgn(a_i) v_i ≥ 1 - 2γ` on `I` and `x_s = 0`, then after one Euler step of any size `x_s` stays 0 and each `sgn(a_i) v_i` (i ∈ I) does not decrease | proved (the invariance half of SM Thm. VII.2) |
| Gauge | `Cm_gauge`, `Ggrad_gauge`, `gauge_holds` | SM Lemma III.3: the gauge map `q_{i,m} → s_i q_{i,m}`, `v_i → s_i v_i` (`s = ±1` from any assignment `a`) leaves every `C_m` unchanged, multiplies the gradient-like term on `v_i` by `s_i` (written out as `q · C` of the clause without that literal), and sends `a` to the all-true assignment | proved |
| Gauge | `euler_gauge` | SM Prop. VI.3 (a sketch there) for the code's step: one Euler step with clamps, linear `x_s` update, rigidity `C^p`, any `dt`, commutes with the gauge map (`v` mapped, `x_s`, `x_l` equal); every `|v̇_i|` is equal, so the adaptive `dt` is equal, and the holding literals correspond. So "WLOG `v⁰ = +1`" is exact for runs of the code | proved |
| Gauge | `orthant_C_le`, `lemma_VII_1_second_half_false` | SM Lemma VII.1: the first half holds (every `C_m ≤ γ` in a restricted orthant). The second half is false: on `y₁` over `(y₁, y₂)`, `v = (0.9, 0.3)` has `C = 0.05 ≤ γ`, its sign vector is a solution with the proper index set `{y₁}` (SM Def. VI.2, written out), and `v` lies in no solution plane of any isolated index set | **counterexample** |
| Converge | `basin_step`, `basin_converges`, `orthant_converges` | SM Thm. VII.2, convergence half, for the code's step: from any state of the box with `x_s = 0`, `x_l ≥ 1` and every `C_m ≤ γ` (so from every restricted orthant), step sizes `≥ d > 0`, any holding literal at ties, rigidity `C^p`, any cap: `x_s` stays 0, each clause gets `C_{k+1} ≤ max(0, C_k - dt·b·C_k^p/2)`, every voltage moves monotonically away from 0 keeping its sign, every `C_m → 0`, and `v` converges to a point with every `C_m = 0` | proved |
| Converge | `basin_plane_false` | SM's proof of Thm. VII.2 says `v_i → v⁰_i` on the **given** proper index set `I`. False: on `y₁ ∨ y₂` from `v = (0.6, 0.7)`, `x_s = 0`, `I = {y₁}` is proper and the start is in its restricted orthant (`γ ≥ 1/5`, so the paper's `1/4`), yet on every run `v₁ = 0.6` for ever. The run reaches the plane of `{y₂}` instead | **counterexample** (to the proof; the theorem holds with "some solution face") |
| Volume | `hasDerivAt_phi`, `Phi_det`, `euler_v_eq_phi` | in that region (`x_s = 0`), at fixed memory and holding literals, the code's voltage update is a map of each `v_i` alone; its Jacobian is diagonal and `det(I + dt J) = ∏_i (1 - dt/2 · Σ_{k held by i} p K_k C_k^{p-1})`, `K = b + ζ x_l` | proved |
| Volume | `dphi_paper`, `abs_det_le_one`, `dphi_at_solution` | paper rigidity: factor `1 - dt/2 · Σ K` (the discrete SM Sec. X divergence), so `|det| ≤ 1` when `0 ≤ dt Σ K ≤ 4` on every variable; code rigidity `C²`: the factor is exactly 1 at a solution face, so the step stops contracting volume there | proved |
| Lipschitz | `Lval_lipschitz`, `Cm_lipschitz` | SM Sec. IV: every literal value and clause function is `1/2`-Lipschitz in the sup norm, so `ẋ_s` and `ẋ_l` depend on `v` through Lipschitz functions | proved |
| Lipschitz | `rigidity_discontinuous`, `field_discontinuous` | the voltage field is **not continuous**, so Picard–Lindelöf (SM Thm. IV.1) does not apply to it: on `y₁ ∨ y₂` with `x_s = 0`, both rigidity forms, any memory and **any** rule for the holding literal at ties, the push on `v₁` jumps between `K C^p` and `0` across every tie point `v₁ = v₂ < 1`. This is why SM Sec. V needs Carathéodory solutions | proved |
| Lipschitz | `p_product_not_metric` | SM Lemma IV.2 allows a "p-product metric" for every `p ∈ (0, ∞)`; for `p = 1/2` on `ℝ²` the triangle inequality fails (`4 > 1 + 1`). The lemma holds for `p ≥ 1` | **counterexample** (minor) |
| Trace | `Ggrad_diag_const`, `gradient_diag_zero` | SM Sec. VIII.C: on clauses with distinct variables, the gradient-like push on `v_i` does not depend on `v_i`, for any memory; so the diagonal of its Jacobian is `0` | proved |
| Trace | `zero_diag_not_hurwitz`, `rotation_conserves` | zero diagonal ⇒ some eigenvalue has real part `≥ 0` (they sum to the trace), so such a fixed point is never asymptotically stable by linearisation. But SM's "cannot be stable" is too strong: `[[0,1],[-1,0]]` has zero diagonal and conserves `|v|²`, a stable (not attracting) fixed point | proved |
| Divergence | `div_paper`, `div_code`, `div_xs` | `∂/∂v_i` of the rigidity term is `-K/2` (paper) and `-K·C` (code, `p = 2`); `∂ẋ_s/∂x_s = β(C - γ)` | proved |
| Periodic | `mean_C_xl`, `mean_C_xs`, `no_periodic_unclamped` | on a closed orbit of period `T`, a clause whose `x_l` stays off its bounds has `∫₀ᵀ C = δT`, one whose `x_s` stays off its bounds has `∫₀ᵀ C = γT`; since `δ < γ`, **no periodic orbit lets any clause keep both memories unclamped for a whole period** | proved |
| Balance | `balance`, `avg_C_free`, `tendsto_avg_C_free`, `int_C_le`, `violated_time_le`, `violated_fraction_le` | projected flow, `ẋ_l = α(C - δ)` off the floor and held at 1 while `C ≤ δ`, cap never reached, fixed `α`: total memory gained `Σ_m (x_l,m(T) - x_l,m(0)) = α Σ_m ∫ A_m`; a clause that stays off its floor has `∫₀ᵀ C = δT + (x_l(T) - x_l(0))/α`, so its time mean of `C` tends to `δ` whenever `x_l(T)/T → 0`; every clause has `∫₀ᵀ C ≤` the same bound; so the time-averaged violated fraction is at most `2δ + 2(mean x_l(T) - mean x_l(0))/(αT)` | proved |
| Balance | `euler_sum_C_le`, `euler_sum_free`, `euler_violated_le` | the same for SpinSAT's own Euler step `x_l ← max(1, x_l + α dt (C - δ))` with any nonnegative step sizes: `Σ dt C ≤ δ Σ dt + Δx_l/α`, equality with `C - δ` when the floor is never touched, and the step-weighted violated count is at most `2(Mδ Σ dt + Σ_m Δx_l,m/α)` (generalises `violated_budget` to any start) | proved |
| Unsolved | `euler_unsolved_growth`, `flow_unsolved_growth` | while unsolved (at every time some clause has `C ≥ 1/2`), cap not reached, fixed `α`: total memory grows at least as `α (1/2 - Mδ) T` | proved |
| Unsolved | `no_unsolved_periodic`, `solve_or_cap_time` | if `Mδ < 1/2`: no periodic orbit that never solves and never reaches the cap, and every run solves or reaches the cap `X` within time `M(X - 1)/(α(1/2 - Mδ))`. With `δ = 1/20` this covers only `M < 10` clauses | proved |
| Unsolved | `euler_periodic_xs_touches_zero` | any `M`: on a periodic orbit of the code's Euler scheme that never reaches the cap, every clause's `x_s` is clamped to 0 at some step of each period | proved |
| Core | `sum_Cm_ge_of_vertices`, `sum_Cm_ge_of_violations` | `Σ_m C_m` is concave on the box, so its minimum is at a Boolean vertex: if every assignment violates at least `K` clauses of a set `s`, then `Σ_{m∈s} C_m(v) ≥ K` at every `v` in the box | proved |
| Core | `euler_core_growth`, `core_memory_unbounded` | for any trajectory in the box (whatever moves the voltages) with the code's `x_l` step: if every assignment violates at least `K` clauses of `s` and `|s|δ < K`, the memory of `s` grows at least as `α(K - |s|δ)t`, so it is unbounded on every run. With `δ = 1/20`, `K = 1`: any formula containing an unsatisfiable set of fewer than 20 clauses | proved |
| WCore | `wsum_Cm_ge_of_vertices`, `euler_wcore_growth` | the same with clause weights `w ≥ 0`: if `Σ w_m C_m ≥ K` at every vertex, the weighted memory grows at least as `α(K - δΣw)t`. With `Σw = 1` the best `K` is the LP value `val(F) = max_w min_a Σ w_m [a violates m]`, so memory is unbounded on every run whenever `val(F) > δ`, whatever the number of clauses | proved |
| Pure | `push_sign`, `push_violated`, `pure_no_trap`, `pure_unsolved_steps` | on a pure formula (each variable has one polarity) under the code's clamped Euler step, any step sizes, any `x_s ∈ [0,1]`, `x_l ≥ 1`, `ζ ≥ 0`, rigidity `C²`: `Φ = Σ s_i v_i` never decreases and rises by `min(dt/4, 1)` in every unsolved step, so `Σ_unsolved min(dt/4,1) ≤ 2n`; with `dt ≥ 2^-7`, at most `1024 n` unsolved steps on every run | proved |
| Floor | `Fp_satisfiable`, `floor_trap`, `PA_nonempty` | counterexample for the code's step: on the satisfiable `(¬y₁ ∨ ¬y₂ ∨ y₃) ∧ (y₁ ∨ y₂ ∨ ¬y₃)`, from every state with `v = (1,1,-1)`, the violated clause's `x_s ≥ 0.95`, the other's `x_s = 1` and both `x_l ≥ 600`, SpinSAT's Euler step with its floor `dt ≥ 2^-7` alternates forever between `(1,1,-1)` and `(-1,-1,1)` and never solves (code parameters, any `ζ ≥ 0`, cap `≥ 601`, gradient scale `κ ≥ 1/2`, any holding literal at ties) | proved |
| Reduction | `reduce_step`, `reduce_iterate`, `same_inv_same_run` | Proposition 1 for the code, exactly: in `s = βt`, `ξ = x_s/ζ`, `y = ζx_l/β` the code's step (Euler, clamps, adaptive `dt`, linear `x_s`) **is** a step that depends on ten numbers only: `κ = αζ/β²`, `η = ε/ζ`, `b/β`, the `x_s` cap `S/ζ` (also in `1 - x_s/S`), the `x_l` floor and cap `ζℓ/β`, `ζX/β`, the step bounds `β dt_min`, `β dt_max`, and `γ, δ`. Equal ten numbers and equal reduced start give equal voltages at every step, so equal step counts | proved |
| Reduction | `inv_qmap`, `inv_lmap`, `qmap_same_run`, `inv_eq_orbit` | the two exact symmetries: the `q`-map (`ζ, ε, S → qζ, qε, qS`; `α, ℓ, X → α/q, ℓ/q, X/q`; `x_s → q x_s`, `x_l → x_l/q`) and the `λ`-map above keep the ten numbers, and **any** two parameter sets with the same ten numbers differ by one `q`-map and one `λ`-map, so there are no others of this kind | proved |
| Reduction | `inv_injective_defaults` | with the corrections held at the code's values (`b = 1`, `S = 1`, `ℓ = 1`, a fixed cap and step bounds) the ten numbers determine `α, β, ζ, ε`: in the solver as shipped, no rate drops out exactly | proved |
| Reduction | `field_gap` | at a fixed reduced state the code's field minus the three-number field (corrections dropped) is exactly `Σ_m (b/β + y_m) x_s,m R_n,m`, so the gap is at most `Σ_m (b/β + y_m) x_s,m |R_n,m|`: small only while every `x_s` is small | proved |
| Reduction | `three_numbers_not_enough` | **counterexample** to "`(α, β, ζ, ε)` act through `(κ, η, b/β)`": SpinSAT's defaults (`β = 20`, `γ, δ`, `b = S = ℓ = 1`, step bounds) with `ζ = 1/10, α = 5, ε = 10⁻³` against `ζ = 1/100, α = 50, ε = 10⁻⁴` (both `κ = 1/800`, `η = 1/100`, `b/β = 1/20`); two unit clauses, `v = (-0.9, -0.9)`, the same reduced memory `ξ = (9, 0)`, `y = (1/200, 1/200)`. One step later the first run is solved and the second is not, so their step counts differ. The gap comes from the factor `1 - x_s` (`x_s` = 0.9 against 0.09) | proved |

### The memory identities behind the large-size theory

The steady-state picture of SpinSAT at large N rests on three identities that were so far only
checked numerically (to 0.21% in 248 runs). `Balance.lean` proves them exactly, under these
assumptions: fixed `α` (the per-clause `α_m` clock off), the cap `10⁴ M` never reached (runs reach
`x_l` of about 6·10³), and `C` read from the state at the start of each step (Euler) or continuous
(flow). No lower bound on the violated fraction follows from them, and the bound is only useful
when memory grows sublinearly in time.

### Periodic and never-solving orbits between small caps and the code's cap

The paper's supplement (Sec. IX) and Traversa & Di Ventra (arXiv:1512.05064, Sec. VI-H) argue that
periodic orbits cannot coexist with solutions; the latter says itself that it gives "arguments"
(a statistical, physical one), not a proof. At small caps the claim is false (`certify_cycle.py`).
`Unsolved.lean` proves what memory balance gives below the cap:

- With `Mδ < 1/2`, no periodic orbit avoids both the solution and the cap, and the time to solve or
  reach the cap is bounded. This is sharp for this argument: with `Mδ ≥ 1/2`, balance alone allows an
  orbit on which one clause at a time sits at `C = 1/2`, each clause's mean `C` is `1/(2M) ≤ δ`, and
  no memory grows. Ruling that out needs the voltage equations, which no proof here uses.
- For any `M`, on such an orbit every clause's mean `C` is at most `δ` (so its violated time is at
  most `2δ`) and every clause's `x_s` drops to 0 in each period.

Numerically (`proofs/numerics/unsolved_orbits.py`, `unsolved_orbits.jsonl`, 10⁷ steps a run, the
code's adaptive Euler step, no cap in effect): on 72 unsatisfiable formulas, n = 4–12 and M = 8–120,
none of which can be solved, total memory grows linearly in every run (rate 2.9 to 70 per unit time,
the last quarter's rate 0.83 to 1.42 times the second quarter's), including the 68 with `Mδ ≥ 1/2`
where the theorem gives no bound. No run settled on a bounded orbit. All 40 unique-solution formulas
(n = 8–16, ratio 5) solved within 428 steps. Together with the sublinear but unbounded memory of
the large-N runs, this supports the conjecture that a never-solving run always has unbounded memory,
which at the code's cap would rule out periodic orbits until memory reaches `10⁴ M`. It is a
conjecture: no counterexample was found and no proof exists.

`Core.lean` proves the conjecture for formulas with a small unsatisfiable core, using only that
the voltages stay in the box: `Σ C` over a set that every assignment violates `K` times is at least
`K` everywhere in the box, so that set's memory grows at least as `α(K - |s|δ)t`. On the 12
unsatisfiable formulas of `unsolved_orbits.jsonl` where this applies to the whole formula, the
measured growth rate is above the bound in all 12, and the bound is nearly tight on the 8-clause
complete formula on 3 of 4 variables (bound 3.0, measured 3.003 to 3.26). It says nothing about
satisfiable formulas (`K = 0`), so for them any proof must use the voltage equations themselves.
`core_search.py` found no counterexample there either: 54 "gated core" formulas (an unsatisfiable
2-variable core that only a gate variable `z = true` satisfies, started at `z = -0.99`) and 24
2-hidden planted formulas at n = 100–300, all at the code's cap, all solved (within 143 and 15,566
steps).

### Past the 20-clause limit, and the satisfiable case

`WCore.lean` weights the clauses. The best weighted bound is a linear program, and its value
`val(F)` is also `min_p max_m P(violate m)` over distributions `p` on assignments (LP duality), so
`val(F) ≥ 1/M` for any unsatisfiable formula and `val(F) ≤ 1/8` for 3-SAT. Memory is then unbounded
on every run whenever `val(F) > δ = 1/20`. On the 72 unsatisfiable formulas of
`unsolved_orbits.jsonl` (n = 4–12, M = 8–120) `val(F)` is 0.056 to 0.125, above `δ` in all 72
(`sat_trap_classify.json`), so the conjecture is now proved for all of them, against 12 with the
unweighted core. `val(F)` falls with n (0.056 at n = 10, M = 50), so this does not reach large
random formulas.

For satisfiable formulas, `sat_trap_search.py` ran 854 formulas (all 254 satisfiable sets of
distinct clauses on 3 variables, 300 random satisfiable ones on 4 and 300 on 5), 30 starts each
(24 random, 6 placed where a trap would sit: `v` at or near 0, `x_s` all 0 or all 1, `x_l = 1000`),
each with the code's adaptive step and with a fixed `2^-7`: 51,240 runs. 74 formulas had a run
that had not solved after 5·10⁶ steps. `sat_trap_classify.py` sorts them:

- **Period-2 jumps between box corners (107 runs): an artifact of the code's step floor, not of the
  equations.** `integrator.rs` uses `dt = max(2^-7, min(dt_max, 1/max|v̇|))`. Once `max|v̇| > 128`
  (for one violated clause, `x_l x_s/2 > 128`) the floor makes `dt·|v̇| > 1` and the clamp throws `v`
  across the box. On the complementary pair `(¬y1 ∨ ¬y2 ∨ y3) ∧ (y1 ∨ y2 ∨ ¬y3)` the state then
  alternates between `(-1,-1,1)` and `(1,1,-1)`, each violating one clause; memory grows without
  bound but the run never solves. 104 of these started at `x_l = 1000`, 3 from `x_l = 1` with `v`
  near 0. All 107 solve with fixed steps `2^-10` and `2^-13`. So the floor, not the dynamics, can
  trap SpinSAT once memory passes about 256; a cap on `dt·max|v̇|` (shrink `dt` below the floor, or
  clip the step) would remove it. `Floor.lean` proves the trap for the code's step on a whole
  region of states. In the Rust solver's own `euler_step` the same start (`x_l = 1000`) traps 3 of 5
  seeds. On hard planted formulas it hardly arises: Barthel and q-hidden at n = 1000 to 2000 sit at
  the floor in at most 31 of 300k steps, and q-hidden n = 1000 in 0.25 to 2.3% of steps over 1.2M
  steps, never with a corner-to-corner jump; and the full solver with `--dt-min 2^-10` solved 4 of 18
  against 5 of 18 for the default at 300 s each (6 q-hidden n = 1000 formulas, 3 seeds). So no
  solver change is proposed.
- **Exact symmetric starts (40 runs): measure-zero invariant sets.** Starting exactly at `v = 0` on a
  formula that a sign flip or a variable swap maps to itself, the symmetry keeps the voltages (or
  some of them) at 0, every clause sits at `C = 1/2` or below and memory grows without bound, at every
  step size. They are not traps: after letting memory grow to 880 on the set, a perturbation of
  `10⁻¹²` escapes and solves within one step (`2^-10`), in all 133 tries that were not already
  solved by the perturbation.
- The remaining 8 runs from `x_l = 1000` that kept moving solve at the smaller steps.

So no bounded never-solving orbit of the equations was found, and every never-solving run had
unbounded memory, as conjectured. `Pure.lean` proves there is no trap at all for pure formulas, for
the code's discrete step and any memory dynamics. The obvious extension, the potential
`Σ a_i v_i` for a solution `a`, fails in general: literals false under `a` push the other way.

### What this changes in the paper's claims

1. **Fixed points.** The equivalence "fixed point ⇔ solution" holds for the uncapped flow (proved
   above, both rigidity forms). The capped system that the code runs has spurious fixed points at
   non-solutions, so the claim needs "without the cap" or an argument that they are unstable.
2. **Scaling (Proposition 1).** Exact: the code depends on `(α, β, ζ, ε)` and its corrections
   only through ten numbers (`reduce_step`), and the parameter maps that keep them are exactly the
   `q`-map and the `λ`-map (`inv_eq_orbit`). So `(κ, η, b/β)` are exact **only if** the corrections
   (`x_s` cap and the factor `1 - x_s/S`, `x_l` floor, start and cap, step bounds) are rescaled with
   them. With the corrections at the code's values nothing drops out (`inv_injective_defaults`),
   and the three-number law fails on a two-clause example (`three_numbers_not_enough`). The part
   that is approximate is bounded at each state by `field_gap`: it is the rigidity push weighted by
   `x_s`. No bound over a whole run follows, since the search is transiently chaotic (positive
   Lyapunov exponents, measured by the referee). The per-clause `α_m` clock is outside all of this.
   Floating point: the real-number maps hold for every factor; the binary64 code repeats a run
   bit for bit only for powers of two (multiplying by `2^k` is exact), which is what the referee
   measured (factors 2, 1/2, 1/4 identical on 10 of 10; 1.7, 3, 0.3 on 1 of 10).
3. **Convergence rate near a solution.** With `x_s = 0` the paper's rigidity gives exponential decay
   of `C` (rate `b/2`); the code's `C²` rigidity gives only `~1/t` (follows from `div_code`, written
   out, not machine-checked).
4. **No periodic orbits (SM Sec. IX, Thms. IX.3/IX.4): false for the capped system.** The SM
   arguments are genericity arguments on a simplified, uncapped flow, while SM Eq. 17 allows any
   cap `x_max > 1`. A full-system simulation (`../numerics/periodic_orbits.py`; 400 planted
   satisfiable formulas, n = 3 to 10, projected Euler) finds stable limit cycles in the voltages at
   small caps: with the code's `C²` rigidity at `x_max = 2` (period 7.8 at dt 0.005 and 7.65 at
   dt 0.0025 on a 6-variable, 37-clause formula), with the paper's rigidity at `x_max = 5`.
   In the 6-variable cycle every clause has a memory clamp active, as `no_periodic_unclamped`
   requires (all 37 `x_l` sit at the cap). The script's scan of the formulas that do not settle
   (16 with `C²` at `x_max = 2`, 23 with the paper's rigidity at `x_max = 5`): no `C²` run
   cycles at `x_max ≥ 5`, and all solve there; with the paper's rigidity one still cycles at
   `x_max = 10`, and all solve at `x_max ≥ 30`. At the code's
   cap (`10^4 M`) and uncapped, all 400 solved (dt 0.02, 3,000 time units). Numerical evidence, not a proof: the cycles are
   not proved to exist, and nothing here rules out cycles at large caps on larger formulas.

   **Follow-up (`../numerics/certify_cycle.py`, `../numerics/large_caps.py`).** Newton shooting on
   the 6-variable cycle (return map through `v_0 = s`, crossed twice a period) converges at every
   step size tried: period 7.594, 7.586, 7.583, 7.581 at dt 4e-4, 2e-4, 1e-4, 5e-5 (O(dt)), with
   residual below 5e-5 in every case and 1e-14 at dt 4e-4. All `x_l` stay pinned at the cap with
   margin `min C − δ = 0.011`, 11 `x_s` stay at 0 (`C − γ ≤ −0.078`) and one stays at 1
   (`C − γ ≥ 0.28`). The other multipliers are at most 0.17 in size, apart from three equal to 1.
   Those three come from an exact invariant: clauses that share the same `C(t)` keep the ratio
   `(x_s + ε)/(x_s' + ε)` fixed while unclamped, so the cycle sits in a family of cycles and is
   attracting across the family. This is a numerical verification, not an interval-arithmetic
   proof. Two limits matter for the solver. First, under SpinSAT's own adaptive step,
   `dt = clip(1/max|v̇|, 2⁻⁷, 2¹⁰)`, all 8 small cycling formulas solve at `x_max = 2`: the cycles
   belong to the flow, and the coarse adaptive Euler step does not follow them. Second, on
   2-hidden planted 3-SAT at ratio 4.3 with that step (8 formulas per cell, 500k steps, no
   restarts), caps 100, 10³ and the code's 10⁴ M solve 240 of 240 runs at n = 50 to 800, with
   both rigidities. Caps 3 and 10 fail more often as n grows (0 of 8 solved at n = 800 with
   `x_max = 3`). Those failures are spurious fixed points with violated clauses (18), regular
   cycles (9) and wandering (59). So small caps break the dynamics. At the code's cap, nothing
   here shows a cycle or a stall.

   **Harder families at the code's cap (`../numerics/hard_families.py`).** Barthel planting
   (ratio 4.3, p0 = 0.08) and q-hidden-style planting (ratio 5.5, q = 0.34, the competition files'
   implied value), n = 1000 (16 each) and n = 2000 (6 each), cap 10⁴ M, `C²` rigidity, adaptive
   step, 1M steps, no restarts. 4 of 44 solved (3 Barthel, 1 q-hidden, all at n = 1000). All 40
   unsolved runs were wandering. None was periodic or fixed. Between 0.6% and 3.1% of clauses were
   still violated at the end. The largest `x_l` reached 5,864, far below the cap (4.3·10⁷ to
   1.1·10⁸), so the cap mechanism behind the small cycles never engages here. What stops SpinSAT
   on these families is the wandering steady state, not cycles or spurious equilibria.
   An interval-arithmetic proof of the 6-variable cycle was judged out of reach for now. The
   cycle is a hybrid orbit in 31 free dimensions, with 58 changes of the minimizing literal and
   20 free `x_s` touching a bound in each period. A proof would need validated integration
   through every switch and sliding segment.
5. **SM Lemma VII.1, second half** is false as stated (`lemma_VII_1_second_half_false`). The
   earlier one-variable example `(y1)`, `v1 = 0.9` does not meet SM Def. VI.2 (an isolated index
   set needs a non-empty free set), so the Lean example adds a free variable `y2`.
6. **SM Thm. VII.2.** The theorem holds for the code's step, in the form "converges to a point
   where every `C_m = 0`" (`basin_converges`), from a larger set than the SM's (any `x_s = 0` state
   with all `C_m ≤ γ`). Its proof does not: the final step ("the restricted solution orthant is
   unique") is not an argument, and the intermediate claim that every voltage of the given index
   set reaches its solution value is false (`basin_plane_false`). Corollary VII.2.1 cites it, but
   `fixed_uncapped_iff` already proves that corollary directly.
7. **Gauge invariance (SM Prop. VI.3)** is exact for the code's discrete step, adaptive `dt`
   included (`euler_gauge`), so results proved for the all-true solution hold for every solution.
8. **SM Sec. IV.** Picard–Lindelöf needs a Lipschitz field, and the DMM voltage field is not
   even continuous at the ties of the holding literal (`field_discontinuous`), whatever tie rule is
   used. The SM handles this in Sec. V (Carathéodory solutions), not in Sec. IV. Lemma IV.2's
   "p-product metric" needs `p ≥ 1`.
9. **SM Sec. VIII.C.** The zero trace of the gradient-like Jacobian is proved; it rules out
   asymptotic stability by linearisation, not stability.

Not covered: the Euler `x_s` update's exponential variant used by the non-Euler methods, floating
point (a power-of-two `λ` should make the symmetry exact in floats too; unproved), and the `α_m` clock.
