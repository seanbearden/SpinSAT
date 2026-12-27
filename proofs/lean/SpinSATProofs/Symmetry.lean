import Mathlib

/-!
# The exact symmetry of the DMM equations, and why `α/β²` appears

For any `λ > 0` the map

  `α ↦ λ² α,  β ↦ λ β,  b ↦ λ b,  x_l ↦ λ x_l  (floor ℓ ↦ λ ℓ, cap X ↦ λ X),  t ↦ t / λ`

(with `ζ, ε, γ, δ` unchanged; `b` is the bare "1" in `1 + ζ x_l`) sends solutions to solutions.
For the *algorithm* (forward Euler, clamping, adaptive step `Δt = clamp(1/max|v̇|)` with the step
bounds divided by `λ`) the voltages and `x_s` are **identical at every step**, so the number of
steps to solution is identical. `G` and `R` are arbitrary functions of `v`, so this covers both
rigidity forms (`C` and `C²`). The SpinSAT default changes `α, β` but keeps `b = 1` and `ℓ = 1`:
that breaks the symmetry, which is the "bare hold 1/β" found in the experiments.
-/

namespace SpinSAT
open Finset

structure EP where
  α : ℝ
  β : ℝ
  γ : ℝ
  δ : ℝ
  ε : ℝ
  ζ : ℝ
  b : ℝ
  ℓ : ℝ
  X : ℝ
  dtmin : ℝ
  dtmax : ℝ

/-- The transformed parameters. -/
noncomputable def EP.scale (P : EP) (s : ℝ) : EP :=
  { P with α := s^2 * P.α, β := s * P.β, b := s * P.b, ℓ := s * P.ℓ, X := s * P.X,
           dtmin := P.dtmin / s, dtmax := P.dtmax / s }

variable {n m : ℕ}

/-- Voltage field `v̇_i = Σ_j x_l x_s G_ij(v) + (b + ζ x_l)(1 - x_s) R_ij(v)`. -/
noncomputable def fieldV (P : EP) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (v : Fin n → ℝ) (xs xl : Fin m → ℝ) (i : Fin n) : ℝ :=
  ∑ j, (xl j * xs j * G v i j + (P.b + P.ζ * xl j) * (1 - xs j) * R v i j)

noncomputable def clampR (lo hi x : ℝ) : ℝ := max lo (min hi x)

noncomputable def maxAbs (w : Fin n → ℝ) : ℝ :=
  (List.finRange n).foldr (fun i acc => max |w i| acc) 0

noncomputable def dtOf (P : EP) (mx : ℝ) : ℝ :=
  if 0 < mx then max P.dtmin (min P.dtmax (1 / mx)) else P.dtmax

structure St (n m : ℕ) where
  v : Fin n → ℝ
  xs : Fin m → ℝ
  xl : Fin m → ℝ

/-- One forward-Euler step of SpinSAT with clamping and the adaptive step
(`src/integrator.rs`: `adaptive_dt`, `euler_step`; `x_s` by the linear update). -/
noncomputable def step (P : EP) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (C : (Fin n → ℝ) → Fin m → ℝ) (s : St n m) : St n m :=
  let f := fieldV P G R s.v s.xs s.xl
  let dt := dtOf P (maxAbs f)
  { v := fun i => clampR (-1) 1 (s.v i + dt * f i),
    xs := fun j => clampR 0 1 (s.xs j + dt * (P.β * (s.xs j + P.ε) * (C s.v j - P.γ))),
    xl := fun j => clampR P.ℓ P.X (s.xl j + dt * (P.α * (C s.v j - P.δ))) }

/-- The state map: memory `x_l` scaled by `λ`. -/
def St.scale (s : St n m) (c : ℝ) : St n m := { s with xl := fun j => c * s.xl j }

lemma fieldV_scale (P : EP) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ) (c : ℝ)
    (v : Fin n → ℝ) (xs xl : Fin m → ℝ) (i : Fin n) :
    fieldV (P.scale c) G R v xs (fun j => c * xl j) i = c * fieldV P G R v xs xl i := by
  unfold fieldV EP.scale; rw [mul_sum]; apply sum_congr rfl; intro j _; ring

lemma maxAbs_smul {c : ℝ} (hc : 0 ≤ c) (w : Fin n → ℝ) :
    maxAbs (fun i => c * w i) = c * maxAbs w := by
  unfold maxAbs
  induction (List.finRange n) with
  | nil => simp
  | cons a t ih =>
    simp only [List.foldr_cons] at *
    rw [ih, abs_mul, abs_of_nonneg hc, mul_max_of_nonneg _ _ hc]

lemma dtOf_scale (P : EP) {c : ℝ} (hc : 0 < c) (mx : ℝ) :
    dtOf (P.scale c) (c * mx) = dtOf P mx / c := by
  unfold dtOf EP.scale
  simp only
  by_cases h : 0 < mx
  · have : 0 < c * mx := mul_pos hc h
    rw [if_pos this, if_pos h]
    have e : 1 / (c * mx) = (1 / mx) / c := by field_simp
    rw [e, min_div_div_right hc.le, max_div_div_right hc.le]
  · have : ¬ 0 < c * mx := by
      intro h'; exact h (pos_of_mul_pos_right h' hc.le)
    rw [if_neg this, if_neg h]

lemma clampR_scale {c : ℝ} (hc : 0 ≤ c) (lo hi x : ℝ) :
    clampR (c * lo) (c * hi) (c * x) = c * clampR lo hi x := by
  unfold clampR; rw [mul_max_of_nonneg _ _ hc, mul_min_of_nonneg _ _ hc]

/-- **One step commutes with the symmetry.** -/
theorem step_scale (P : EP) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (C : (Fin n → ℝ) → Fin m → ℝ) {c : ℝ} (hc : 0 < c) (s : St n m) :
    step (P.scale c) G R C (s.scale c) = (step P G R C s).scale c := by
  have hf : fieldV (P.scale c) G R s.v s.xs (fun j => c * s.xl j) =
      fun i => c * fieldV P G R s.v s.xs s.xl i := funext (fieldV_scale P G R c _ _ _)
  have hdt : dtOf (P.scale c) (maxAbs (fieldV (P.scale c) G R s.v s.xs (fun j => c * s.xl j)))
      = dtOf P (maxAbs (fieldV P G R s.v s.xs s.xl)) / c := by
    rw [hf, maxAbs_smul hc.le, dtOf_scale P hc]
  unfold step St.scale
  simp only [St.mk.injEq]
  rw [hf, maxAbs_smul hc.le, dtOf_scale P hc]
  refine ⟨?_, ?_, ?_⟩
  · funext i; congr 2; field_simp
  · funext j; congr 2; unfold EP.scale; simp only; field_simp
  · funext j
    rw [← clampR_scale hc.le]
    unfold EP.scale; simp only; congr 1; field_simp

/-- **Every step agrees**: the voltages and short-term memories of the scaled run equal those of
the original run at every step, and its long-term memories are `λ` times the original. -/
theorem iterate_scale (P : EP) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (C : (Fin n → ℝ) → Fin m → ℝ) {c : ℝ} (hc : 0 < c) (s : St n m) (k : ℕ) :
    (step (P.scale c) G R C)^[k] (s.scale c) = ((step P G R C)^[k] s).scale c := by
  induction k generalizing s with
  | zero => rfl
  | succ k ih =>
    rw [Function.iterate_succ_apply, Function.iterate_succ_apply, step_scale P G R C hc, ih]

/-- Corollary: same voltages at every step, hence the same step at which `C_m < 1/2` for all `m`
first holds (the stopping test reads only `v`). -/
theorem voltages_identical (P : EP) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (C : (Fin n → ℝ) → Fin m → ℝ) {c : ℝ} (hc : 0 < c) (s : St n m) (k : ℕ) :
    ((step (P.scale c) G R C)^[k] (s.scale c)).v = ((step P G R C)^[k] s).v ∧
    ((step (P.scale c) G R C)^[k] (s.scale c)).xs = ((step P G R C)^[k] s).xs := by
  rw [iterate_scale P G R C hc]; exact ⟨rfl, rfl⟩

/-- **Continuous time.** If `(v, x_s, x_l)` solves the unprojected equations (2)–(4) with
parameters `P`, then `t ↦ (v(λt), x_s(λt), λ x_l(λt))` solves them with `P.scale λ`. -/
theorem flow_scale (P : EP) (G R : (Fin n → ℝ) → Fin n → Fin m → ℝ)
    (C : (Fin n → ℝ) → Fin m → ℝ) {c : ℝ}
    (v : ℝ → Fin n → ℝ) (xs xl : ℝ → Fin m → ℝ)
    (hv : ∀ t i, HasDerivAt (fun t => v t i) (fieldV P G R (v t) (xs t) (xl t) i) t)
    (hs : ∀ t j, HasDerivAt (fun t => xs t j) (P.β * (xs t j + P.ε) * (C (v t) j - P.γ)) t)
    (hl : ∀ t j, HasDerivAt (fun t => xl t j) (P.α * (C (v t) j - P.δ)) t) (t : ℝ) :
    (∀ i, HasDerivAt (fun t => v (c * t) i)
        (fieldV (P.scale c) G R (v (c*t)) (xs (c*t)) (fun j => c * xl (c*t) j) i) t) ∧
    (∀ j, HasDerivAt (fun t => xs (c * t) j)
        ((P.scale c).β * (xs (c*t) j + (P.scale c).ε) * (C (v (c*t)) j - (P.scale c).γ)) t) ∧
    (∀ j, HasDerivAt (fun t => c * xl (c * t) j)
        ((P.scale c).α * (C (v (c*t)) j - (P.scale c).δ)) t) := by
  have hlin : HasDerivAt (fun t : ℝ => c * t) c t := by
    simpa using (hasDerivAt_id t).const_mul c
  refine ⟨fun i => ?_, fun j => ?_, fun j => ?_⟩
  · have := (hv (c*t) i).comp t hlin
    rw [fieldV_scale]; convert this using 1 <;> first | rfl | ring
  · have := (hs (c*t) j).comp t hlin
    convert this using 1 <;> first | rfl | (simp only [EP.scale]; ring)
  · have := ((hl (c*t) j).comp t hlin).const_mul c
    convert this using 1 <;> first | rfl | (simp only [EP.scale]; ring)

end SpinSAT
