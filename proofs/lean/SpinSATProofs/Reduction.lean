import SpinSATProofs.Symmetry

/-!
# Proposition 1, exactly: what the code's step depends on

The paper draft's Proposition 1 rewrites the equations in `s = β t`, `ξ = x_s / ζ`,
`y = ζ x_l / β` and says that `(α, β, ζ, ε)` act through three numbers
`κ = α ζ / β²`, `η = ε / ζ`, `b̂ = b / β` (with `γ, δ` unchanged). This file states and proves
exactly what is true of the code's step (forward Euler, clamps, adaptive `Δt`, linear `x_s`
update), and gives a counterexample for what is not.

* `reduce_step`: in the coordinates `(v, ξ, y)` the code's step **is** a reduced step whose only
  parameters are ten numbers, `CP.inv`: `κ, η, b̂`, and seven more that the draft lists as
  "corrections": the `x_s` cap `Ŝ = S/ζ` (also in the factor `1 - x_s/S`), the `x_l` floor and
  cap `ζℓ/β, ζX/β`, the step bounds `β Δt_min, β Δt_max`, and `γ, δ`. No approximation.
* `same_inv_same_run`: two parameter sets with the same ten numbers, started at the same reduced
  state, have the same voltages at every step, hence the same step count.
* `inv_qmap`, `inv_lmap`, `inv_eq_orbit`: the two exact symmetries, the `q`-map
  (`ζ, ε, S ↦ qζ, qε, qS`; `α, ℓ, X ↦ α/q, ℓ/q, X/q`; state `x_s ↦ q x_s`, `x_l ↦ x_l/q`) and the
  `λ`-map of `Symmetry.lean`, preserve the ten numbers, and every pair of parameter sets with the
  same ten numbers is related by one `q`-map followed by one `λ`-map. So these two symmetries are
  all the exact parameter symmetries of this kind, and `(κ, η, b̂)` are exact only when the
  corrections are rescaled with them.
* `inv_injective_defaults`: with the corrections held at the code's values (bare hold `b = 1`,
  `S = 1`, floor `ℓ = 1`, a fixed cap and fixed step bounds), the ten numbers determine
  `(α, β, ζ, ε)` completely. So in the code as shipped no rate drops out exactly.
* `field_gap`: at a fixed reduced state, the code's field differs from the three-number field
  (the corrections dropped) by exactly `Σ_m (b̂ + y_m) x_{s,m} R_{n,m}`: a bound on the part that
  is approximate, small only where `x_s` is small.
* `three_numbers_not_enough`: a counterexample. Two parameter sets with the same `κ, η, b̂`
  (SpinSAT's `β = 20`, `γ, δ`, step bounds, `b = S = ℓ = 1`; `ζ = 1/10` against `1/100`), two
  unit clauses, the same voltages and the same reduced memory `(ξ, y)`: after one step the first
  run is solved and the second is not, so their step counts differ.

Floating point: the real-number symmetries hold for every `q, λ > 0`. The binary64 code is
bit-identical only when the factors are powers of two, since multiplying by `2^k` is exact
(barring overflow and underflow); for other factors rounding differs in the last place and the
chaotic search amplifies it. That is a property of IEEE arithmetic, not proved here.
-/

namespace SpinSAT
open Finset

/-- `field_simp`, then `ring` if goals remain. -/
local macro "fs" : tactic => `(tactic| first | (field_simp; done) | (field_simp; ring))

variable {n m : ℕ}

/-- The code's parameters, with the `x_s` cap `S` made explicit (the code has `S = 1`). -/
structure CP where
  α : ℝ
  β : ℝ
  γ : ℝ
  δ : ℝ
  ε : ℝ
  ζ : ℝ
  b : ℝ
  S : ℝ
  ℓ : ℝ
  X : ℝ
  dtmin : ℝ
  dtmax : ℝ

/-- Voltage field `Σ_m x_l x_s G + (b + ζ x_l)(1 - x_s/S) R`. -/
noncomputable def fieldC (P : CP) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (v : Fin n → ℝ) (xs xl : Fin m → ℝ) (i : Fin n) : ℝ :=
  ∑ j, (xl j * xs j * G v i j + (P.b + P.ζ * xl j) * (1 - xs j / P.S) * R v i j)

noncomputable def dtC (lo hi mx : ℝ) : ℝ :=
  if 0 < mx then max lo (min hi (1 / mx)) else hi

/-- One step of the code: forward Euler, adaptive step, clamps, linear `x_s` update. -/
noncomputable def stepC (P : CP) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (C : (Fin n → ℝ) → Fin m → ℝ) (s : St n m) : St n m :=
  let f := fieldC P G R s.v s.xs s.xl
  let dt := dtC P.dtmin P.dtmax (maxAbs f)
  { v := fun i => clampR (-1) 1 (s.v i + dt * f i),
    xs := fun j => clampR 0 P.S (s.xs j + dt * (P.β * (s.xs j + P.ε) * (C s.v j - P.γ))),
    xl := fun j => clampR P.ℓ P.X (s.xl j + dt * (P.α * (C s.v j - P.δ))) }

def CP.toEP (P : CP) : EP :=
  ⟨P.α, P.β, P.γ, P.δ, P.ε, P.ζ, P.b, P.ℓ, P.X, P.dtmin, P.dtmax⟩

/-- With `S = 1` this is the step of `Symmetry.lean`. -/
lemma stepC_eq_step (P : CP) (hS : P.S = 1) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (C : (Fin n → ℝ) → Fin m → ℝ) (s : St n m) : stepC P G R C s = step P.toEP G R C s := by
  have hf : fieldC P G R s.v s.xs s.xl = fieldV P.toEP G R s.v s.xs s.xl := by
    funext i; simp [fieldC, fieldV, CP.toEP, hS]
  simp only [stepC, step, hf, hS]
  rfl

/-- The reduced parameters: the ten numbers. -/
structure RQ where
  κ : ℝ
  η : ℝ
  b : ℝ
  S : ℝ
  ℓ : ℝ
  X : ℝ
  smin : ℝ
  smax : ℝ
  γ : ℝ
  δ : ℝ

noncomputable def CP.inv (P : CP) : RQ :=
  ⟨P.α * P.ζ / P.β ^ 2, P.ε / P.ζ, P.b / P.β, P.S / P.ζ, P.ζ * P.ℓ / P.β, P.ζ * P.X / P.β,
   P.β * P.dtmin, P.β * P.dtmax, P.γ, P.δ⟩

/-- The reduced field `Σ_m y ξ G + (b̂ + y)(1 - ξ/Ŝ) R`. -/
noncomputable def rfield (Q : RQ) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (v : Fin n → ℝ) (ξ y : Fin m → ℝ) (i : Fin n) : ℝ :=
  ∑ j, (y j * ξ j * G v i j + (Q.b + y j) * (1 - ξ j / Q.S) * R v i j)

/-- The reduced step, in `s`-time. The state's `xs` field holds `ξ`, its `xl` field holds `y`. -/
noncomputable def rstep (Q : RQ) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (C : (Fin n → ℝ) → Fin m → ℝ) (s : St n m) : St n m :=
  let f := rfield Q G R s.v s.xs s.xl
  let ds := dtC Q.smin Q.smax (maxAbs f)
  { v := fun i => clampR (-1) 1 (s.v i + ds * f i),
    xs := fun j => clampR 0 Q.S (s.xs j + ds * ((s.xs j + Q.η) * (C s.v j - Q.γ))),
    xl := fun j => clampR Q.ℓ Q.X (s.xl j + ds * (Q.κ * (C s.v j - Q.δ))) }

/-- The change of coordinates `(v, x_s, x_l) ↦ (v, x_s/ζ, ζ x_l/β)`. -/
noncomputable def red (P : CP) (s : St n m) : St n m :=
  { v := s.v, xs := fun j => s.xs j / P.ζ, xl := fun j => P.ζ * s.xl j / P.β }

lemma fieldC_red (P : CP) (hβ : 0 < P.β) (hζ : 0 < P.ζ) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (v : Fin n → ℝ) (xs xl : Fin m → ℝ) (i : Fin n) :
    fieldC P G R v xs xl i =
      P.β * rfield P.inv G R v (fun j => xs j / P.ζ) (fun j => P.ζ * xl j / P.β) i := by
  unfold fieldC rfield CP.inv
  rw [mul_sum]; apply sum_congr rfl; intro j _
  simp only
  rw [div_div_div_cancel_right₀ hζ.ne']
  field_simp

lemma dtC_red {β : ℝ} (hβ : 0 < β) (lo hi mx : ℝ) :
    dtC lo hi (β * mx) = dtC (β * lo) (β * hi) mx / β := by
  unfold dtC
  by_cases h : 0 < mx
  · rw [if_pos (mul_pos hβ h), if_pos h, ← max_div_div_right hβ.le, ← min_div_div_right hβ.le,
      mul_div_cancel_left₀ _ hβ.ne', mul_div_cancel_left₀ _ hβ.ne', div_div, mul_comm mx β]
  · have : ¬ 0 < β * mx := fun h' => h (pos_of_mul_pos_right h' hβ.le)
    rw [if_neg this, if_neg h]; field_simp

/-- **Proposition 1 for the code, exactly.** In the coordinates `(v, ξ, y)` the code's step
is the reduced step with parameters `P.inv`. -/
theorem reduce_step (P : CP) (hβ : 0 < P.β) (hζ : 0 < P.ζ)
    (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ) (C : (Fin n → ℝ) → Fin m → ℝ) (s : St n m) :
    red P (stepC P G R C s) = rstep P.inv G R C (red P s) := by
  have hf : fieldC P G R s.v s.xs s.xl = fun i =>
      P.β * rfield P.inv G R s.v (fun j => s.xs j / P.ζ) (fun j => P.ζ * s.xl j / P.β) i :=
    funext (fieldC_red P hβ hζ G R _ _ _)
  have hdt : dtC P.dtmin P.dtmax (maxAbs (fieldC P G R s.v s.xs s.xl)) =
      dtC P.inv.smin P.inv.smax
        (maxAbs (rfield P.inv G R s.v (fun j => s.xs j / P.ζ) (fun j => P.ζ * s.xl j / P.β)))
        / P.β := by
    rw [hf, maxAbs_smul hβ.le, dtC_red hβ]; rfl
  unfold stepC rstep red
  simp only [St.mk.injEq]
  rw [hdt, hf]
  set d := dtC P.inv.smin P.inv.smax
    (maxAbs (rfield P.inv G R s.v (fun j => s.xs j / P.ζ) (fun j => P.ζ * s.xl j / P.β)))
  refine ⟨?_, ?_, ?_⟩
  · funext i; congr 2; field_simp
  · funext j
    have e := clampR_scale (c := 1 / P.ζ) (by positivity) 0 P.S
      (s.xs j + d / P.β * (P.β * (s.xs j + P.ε) * (C s.v j - P.γ)))
    rw [div_eq_mul_one_div _ P.ζ, mul_comm _ (1 / P.ζ), ← e]
    simp only [CP.inv]
    congr 1
    · ring
    · ring
    · fs
  · funext j
    have e := clampR_scale (c := P.ζ / P.β) (by positivity) P.ℓ P.X
      (s.xl j + d / P.β * (P.α * (C s.v j - P.δ)))
    rw [show P.ζ * clampR P.ℓ P.X (s.xl j + d / P.β * (P.α * (C s.v j - P.δ))) / P.β =
      P.ζ / P.β * clampR P.ℓ P.X (s.xl j + d / P.β * (P.α * (C s.v j - P.δ))) by ring, ← e]
    simp only [CP.inv]
    congr 1
    · ring
    · ring
    · fs

/-- Every step agrees in reduced coordinates. -/
theorem reduce_iterate (P : CP) (hβ : 0 < P.β) (hζ : 0 < P.ζ)
    (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ) (C : (Fin n → ℝ) → Fin m → ℝ) (s : St n m) (k : ℕ) :
    red P ((stepC P G R C)^[k] s) = (rstep P.inv G R C)^[k] (red P s) := by
  induction k generalizing s with
  | zero => rfl
  | succ k ih =>
    rw [Function.iterate_succ_apply, Function.iterate_succ_apply, ih, reduce_step P hβ hζ]

/-- **Same ten numbers, same run.** Two parameter sets with equal `CP.inv`, started at the same
reduced state, have identical voltages at every step: the same step count to a solution. -/
theorem same_inv_same_run (P P' : CP) (hβ : 0 < P.β) (hζ : 0 < P.ζ) (hβ' : 0 < P'.β)
    (hζ' : 0 < P'.ζ) (h : P.inv = P'.inv) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (C : (Fin n → ℝ) → Fin m → ℝ) (s s' : St n m) (hs : red P s = red P' s') (k : ℕ) :
    ((stepC P G R C)^[k] s).v = ((stepC P' G R C)^[k] s').v := by
  have h1 := reduce_iterate P hβ hζ G R C s k
  have h2 := reduce_iterate P' hβ' hζ' G R C s' k
  rw [h, hs] at h1
  have := congrArg St.v (h1.trans h2.symm)
  simpa [red] using this

/-- The `q`-map: `ζ, ε, S ↦ qζ, qε, qS` and `α, ℓ, X ↦ α/q, ℓ/q, X/q`. -/
noncomputable def CP.qmap (P : CP) (q : ℝ) : CP :=
  { P with α := P.α / q, ζ := q * P.ζ, ε := q * P.ε, S := q * P.S, ℓ := P.ℓ / q, X := P.X / q }

/-- The `λ`-map of `Symmetry.lean`, with `S` unchanged. -/
noncomputable def CP.lmap (P : CP) (l : ℝ) : CP :=
  { P with α := l ^ 2 * P.α, β := l * P.β, b := l * P.b, ℓ := l * P.ℓ, X := l * P.X,
           dtmin := P.dtmin / l, dtmax := P.dtmax / l }

theorem inv_qmap (P : CP) {q : ℝ} (hq : q ≠ 0) (hζ : P.ζ ≠ 0) : (P.qmap q).inv = P.inv := by
  simp only [CP.inv, CP.qmap, RQ.mk.injEq]
  and_intros <;> first | trivial | fs

theorem inv_lmap (P : CP) {l : ℝ} (hl : l ≠ 0) (hβ : P.β ≠ 0) : (P.lmap l).inv = P.inv := by
  simp only [CP.inv, CP.lmap, RQ.mk.injEq]
  and_intros <;> first | trivial | fs

/-- **These two symmetries are all of them.** Parameter sets with the same ten numbers are
related by one `q`-map and one `λ`-map (`q = ζ'/ζ`, `λ = β'/β`). -/
theorem inv_eq_orbit (P P' : CP) (hβ : 0 < P.β) (hζ : 0 < P.ζ) (hβ' : 0 < P'.β)
    (hζ' : 0 < P'.ζ) (h : P.inv = P'.inv) : P' = (P.qmap (P'.ζ / P.ζ)).lmap (P'.β / P.β) := by
  obtain ⟨α, β, γ, δ, ε, ζ, b, S, ℓ, X, d0, d1⟩ := P
  obtain ⟨α', β', γ', δ', ε', ζ', b', S', ℓ', X', d0', d1'⟩ := P'
  simp only [CP.inv, RQ.mk.injEq] at h hβ hζ hβ' hζ'
  obtain ⟨hκ, hη, hb, hS, hℓ, hX, h0, h1, hγ, hδ⟩ := h
  simp only [CP.qmap, CP.lmap, CP.mk.injEq]
  have hβn := hβ.ne'; have hζn := hζ.ne'; have hβn' := hβ'.ne'; have hζn' := hζ'.ne'
  refine ⟨?_, ?_, hγ.symm, hδ.symm, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [show α' = α' * ζ' / β' ^ 2 * β' ^ 2 / ζ' by fs, ← hκ]; fs
  · fs
  · rw [show ε' = ε' / ζ' * ζ' by fs, ← hη]; fs
  · fs
  · rw [show b' = b' / β' * β' by fs, ← hb]; fs
  · rw [show S' = S' / ζ' * ζ' by fs, ← hS]; fs
  · rw [show ℓ' = ζ' * ℓ' / β' * β' / ζ' by fs, ← hℓ]; fs
  · rw [show X' = ζ' * X' / β' * β' / ζ' by fs, ← hX]; fs
  · rw [show d0' = β' * d0' / β' by fs, ← h0]; fs
  · rw [show d1' = β' * d1' / β' by fs, ← h1]; fs

/-- The `q`-map is an exact symmetry of the code: with `x_s ↦ q x_s`, `x_l ↦ x_l / q` the
voltages are identical at every step. -/
theorem qmap_same_run (P : CP) (hβ : 0 < P.β) (hζ : 0 < P.ζ) {q : ℝ} (hq : 0 < q)
    (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ) (C : (Fin n → ℝ) → Fin m → ℝ) (s : St n m) (k : ℕ) :
    ((stepC (P.qmap q) G R C)^[k] ⟨s.v, fun j => q * s.xs j, fun j => s.xl j / q⟩).v =
      ((stepC P G R C)^[k] s).v := by
  refine same_inv_same_run (P.qmap q) P hβ (show 0 < q * P.ζ by positivity) hβ hζ
    (inv_qmap P hq.ne' hζ.ne') G R C _ _ ?_ k
  simp only [red, CP.qmap, St.mk.injEq]
  and_intros <;> first | trivial | (funext j; fs)

/-- **No rate drops out in the code as shipped.** Holding the corrections at fixed values
(`b, S, ℓ, X, Δt_min, Δt_max`, nonzero `b` and `S`), the ten numbers determine `(α, β, ζ, ε)`. -/
theorem inv_injective_defaults (P P' : CP) (hβ : 0 < P.β) (hζ : 0 < P.ζ) (hβ' : 0 < P'.β)
    (hζ' : 0 < P'.ζ) (hb0 : P.b ≠ 0) (hS0 : P.S ≠ 0) (hb : P.b = P'.b) (hS : P.S = P'.S)
    (h : P.inv = P'.inv) : P.β = P'.β ∧ P.ζ = P'.ζ ∧ P.α = P'.α ∧ P.ε = P'.ε := by
  simp only [CP.inv, RQ.mk.injEq] at h
  obtain ⟨hκ, hη, hbb, hSS, -⟩ := h
  rw [← hb] at hbb; rw [← hS] at hSS
  rw [div_eq_div_iff hβ.ne' hβ'.ne'] at hbb
  rw [div_eq_div_iff hζ.ne' hζ'.ne'] at hSS
  have e1 : P.β = P'.β := (mul_left_cancel₀ hb0 hbb).symm
  have e2 : P.ζ = P'.ζ := (mul_left_cancel₀ hS0 hSS).symm
  rw [← e1, ← e2] at hκ; rw [← e2] at hη
  rw [div_left_inj' (by positivity)] at hκ
  rw [div_left_inj' hζ.ne'] at hη
  exact ⟨e1, e2, mul_right_cancel₀ hζ.ne' hκ, hη⟩

/-- The three-number field: `rfield` with the corrections dropped (`1 - ξ/Ŝ` replaced by `1`). -/
noncomputable def rfield3 (Q : RQ) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (v : Fin n → ℝ) (ξ y : Fin m → ℝ) (i : Fin n) : ℝ :=
  ∑ j, (y j * ξ j * G v i j + (Q.b + y j) * R v i j)

/-- **The approximate part, exactly.** The code's reduced field differs from the three-number
field by `Σ_m (b̂ + y_m)(ξ_m/Ŝ) R_{n,m}`, where `ξ_m/Ŝ = x_{s,m}/S` is the clause's short-term
memory as a fraction of its cap; so the gap is at most `Σ_m (b̂ + y_m) x_{s,m} |R_{n,m}|`. -/
theorem field_gap (Q : RQ) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (v : Fin n → ℝ) (ξ y : Fin m → ℝ) (i : Fin n) :
    rfield3 Q G R v ξ y i - rfield Q G R v ξ y i = ∑ j, (Q.b + y j) * (ξ j / Q.S) * R v i j ∧
    |rfield3 Q G R v ξ y i - rfield Q G R v ξ y i| ≤
      ∑ j, |Q.b + y j| * |ξ j / Q.S| * |R v i j| := by
  have e : rfield3 Q G R v ξ y i - rfield Q G R v ξ y i =
      ∑ j, (Q.b + y j) * (ξ j / Q.S) * R v i j := by
    unfold rfield3 rfield; rw [← sum_sub_distrib]; apply sum_congr rfl; intro j _; ring
  refine ⟨e, ?_⟩
  rw [e]
  refine (abs_sum_le_sum_abs _ _).trans (le_of_eq ?_)
  apply sum_congr rfl; intro j _; rw [abs_mul, abs_mul]

/-! ## The counterexample -/

/-- Two unit clauses `(y₁) ∧ (y₂)`: `C_m = (1 - v_m)/2`. -/
noncomputable def Cu (v : Fin 2 → ℝ) (j : Fin 2) : ℝ := (1 - v j) / 2

/-- The code's gradient for a unit clause: `q · min_{others} L = 1` (an absent literal counts
as false, `src/dmm.rs`). -/
noncomputable def Gu (_v : Fin 2 → ℝ) (i j : Fin 2) : ℝ := if i = j then 1 else 0

/-- The code's rigidity for a unit clause: `C · ½(q - v) = C²`. -/
noncomputable def Ru (v : Fin 2 → ℝ) (i j : Fin 2) : ℝ := if i = j then Cu v j ^ 2 else 0

/-- SpinSAT's defaults with `ζ = 1/10` (and `α = 5`, `ε = 10⁻³`). -/
noncomputable def Pz1 : CP := ⟨5, 20, 1/4, 1/20, 1/1000, 1/10, 1, 1, 1, 20000, 1/128, 1024⟩

/-- The same `κ, η, b̂` with `ζ = 1/100` (`α = 50`, `ε = 10⁻⁴`). -/
noncomputable def Pz2 : CP := ⟨50, 20, 1/4, 1/20, 1/10000, 1/100, 1, 1, 1, 20000, 1/128, 1024⟩

/-- Start: `v = (-0.9, -0.9)`; reduced memory `ξ = (9, 0)`, `y = (1/200, 1/200)`. -/
noncomputable def sz1 : St 2 2 := ⟨![-9/10, -9/10], ![9/10, 0], ![1, 1]⟩
noncomputable def sz2 : St 2 2 := ⟨![-9/10, -9/10], ![9/100, 0], ![10, 10]⟩

def solvedU (v : Fin 2 → ℝ) : Prop := ∀ j, Cu v j < 1/2

lemma maxAbs_two (w : Fin 2 → ℝ) : maxAbs w = max |w 0| (max |w 1| 0) := by
  simp [maxAbs, List.finRange_succ]

lemma Pz_inv : Pz1.inv.κ = 1/800 ∧ Pz2.inv.κ = 1/800 ∧ Pz1.inv.η = 1/100 ∧ Pz2.inv.η = 1/100 ∧
    Pz1.inv.b = 1/20 ∧ Pz2.inv.b = 1/20 ∧ Pz1.inv.γ = Pz2.inv.γ ∧ Pz1.inv.δ = Pz2.inv.δ ∧
    Pz1.inv.smin = Pz2.inv.smin ∧ Pz1.inv.smax = Pz2.inv.smax := by
  simp only [CP.inv, Pz1, Pz2]; norm_num

lemma red_z : red Pz1 sz1 = red Pz2 sz2 := by
  simp only [red, Pz1, Pz2, sz1, sz2, St.mk.injEq]
  refine ⟨trivial, ?_, ?_⟩ <;> funext j <;> fin_cases j <;> simp <;> norm_num

lemma start_unsolved : ¬ solvedU sz1.v := by
  intro h; have := h 0; simp only [Cu, sz1] at this; norm_num at this

lemma step_z1_solved : solvedU (stepC Pz1 Gu Ru Cu sz1).v := by
  intro j
  fin_cases j <;>
  simp [stepC, fieldC, maxAbs_two, dtC, clampR, Cu, Gu, Ru, Pz1, sz1, Fin.sum_univ_two] <;>
  norm_num

lemma step_z2_unsolved : ¬ solvedU (stepC Pz2 Gu Ru Cu sz2).v := by
  intro h; have := h 1
  simp [stepC, fieldC, maxAbs_two, dtC, clampR, Cu, Gu, Ru, Pz2, sz2, Fin.sum_univ_two] at this
  norm_num at this

/-- **The three-number law is not exact.** Same `κ = 1/800`, `η = 1/100`, `b̂ = 1/20`, same
`γ, δ`, step bounds and cap in `t`, same voltages and same reduced memory; one step later the
`ζ = 1/10` run is solved and the `ζ = 1/100` run is not. -/
theorem three_numbers_not_enough :
    Pz1.inv.κ = Pz2.inv.κ ∧ Pz1.inv.η = Pz2.inv.η ∧ Pz1.inv.b = Pz2.inv.b ∧
    Pz1.inv.γ = Pz2.inv.γ ∧ Pz1.inv.δ = Pz2.inv.δ ∧ Pz1.inv.smin = Pz2.inv.smin ∧
    Pz1.inv.smax = Pz2.inv.smax ∧ red Pz1 sz1 = red Pz2 sz2 ∧
    ¬ solvedU sz1.v ∧ solvedU (stepC Pz1 Gu Ru Cu sz1).v ∧ ¬ solvedU (stepC Pz2 Gu Ru Cu sz2).v := by
  obtain ⟨h1, h2, h3, h4, h5, h6, h7, h8, h9, h10⟩ := Pz_inv
  exact ⟨h1.trans h2.symm, h3.trans h4.symm, h5.trans h6.symm, h7, h8, h9, h10, red_z,
    start_unsolved, step_z1_solved, step_z2_unsolved⟩

end SpinSAT
