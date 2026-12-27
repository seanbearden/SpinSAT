import Mathlib

/-!
# Long-term memory balance: exact identities behind the large-size theory

The long-term memory of clause `m` obeys `ẋ_l = α (C_m - δ)` while it is off its floor 1,
and is held at the floor while `C_m ≤ δ` pushes it down. With no cap reached (SpinSAT's cap
`10⁴ M` is far above the `x_l` seen in runs), the projected flow in integral form is

  `x_l(T) = x_l(0) + α ∫₀ᵀ A`,   where at each time either `A = C - δ` (free)
                                  or `A = 0` and `C ≤ δ` (held at the floor).

From this alone:
* `balance`: summed over clauses, the total memory gained is `α` times the summed integral of
  `A` (so mean `x_l - 1 = (α/M) Σ ∫ A_m` when every `x_l` starts at 1);
* `avg_C_free`, `tendsto_avg_C_free`: a clause that stays off its floor has
  `∫₀ᵀ C = δ T + (x_l(T) - x_l(0))/α`, so its time-averaged `C` tends to `δ` whenever its
  `x_l` stays bounded;
* `int_C_le`, `violated_time_le`, `violated_fraction_le`: every clause has
  `∫₀ᵀ C ≤ δ T + (x_l(T) - x_l(0))/α`, its time spent violated (`C ≥ 1/2`) is at most twice
  that, and the time-averaged fraction of violated clauses is at most
  `2δ + 2 (mean x_l(T) - mean x_l(0)) / (α T)`.
-/

namespace SpinSAT

open MeasureTheory intervalIntegral Filter Topology

/-- The projected long-term-memory rate with no cap: free, or held at the floor. -/
def FloorRate (δ : ℝ) (C A : ℝ → ℝ) : Prop :=
  ∀ t, A t = C t - δ ∨ (A t = 0 ∧ C t ≤ δ)

lemma sub_le_rate {δ : ℝ} {C A : ℝ → ℝ} (h : FloorRate δ C A) (t : ℝ) : C t - δ ≤ A t := by
  rcases h t with h | ⟨h0, hC⟩
  · exact h.ge
  · rw [h0]; linarith

/-- **Balance.** Total memory gained over a finite set of clauses equals `α` times the summed
integral of the rates. -/
theorem balance {ι : Type*} (s : Finset ι) {α T : ℝ} (xl A : ι → ℝ → ℝ)
    (hxl : ∀ m ∈ s, xl m T = xl m 0 + α * ∫ t in (0:ℝ)..T, A m t) :
    ∑ m ∈ s, (xl m T - xl m 0) = α * ∑ m ∈ s, ∫ t in (0:ℝ)..T, A m t := by
  rw [Finset.mul_sum]
  exact Finset.sum_congr rfl fun m hm => by rw [hxl m hm]; ring

/-- **Off the floor, the mean of `C` is `δ` up to the memory drift.** -/
theorem avg_C_free {α δ T : ℝ} (hα : α ≠ 0) (C xl : ℝ → ℝ) (hC : Continuous C)
    (hxl : xl T = xl 0 + α * ∫ t in (0:ℝ)..T, (C t - δ)) :
    ∫ t in (0:ℝ)..T, C t = δ * T + (xl T - xl 0) / α := by
  have hCi : IntervalIntegrable C volume 0 T := hC.intervalIntegrable _ _
  rw [integral_sub hCi intervalIntegrable_const] at hxl
  simp only [intervalIntegral.integral_const, smul_eq_mul, sub_zero] at hxl
  field_simp
  linarith

/-- A clause that never returns to its floor, with `x_l` growing sublinearly
(`x_l(T)/T → 0`; bounded `x_l` is a special case), has time-averaged `C → δ`. -/
theorem tendsto_avg_C_free {α δ : ℝ} (hα : α ≠ 0) (C xl : ℝ → ℝ) (hC : Continuous C)
    (hxl : ∀ T, xl T = xl 0 + α * ∫ t in (0:ℝ)..T, (C t - δ))
    (hsub : Tendsto (fun T => xl T / T) atTop (𝓝 0)) :
    Tendsto (fun T => (∫ t in (0:ℝ)..T, C t) / T) atTop (𝓝 δ) := by
  have hev : ∀ᶠ T in atTop, δ + (xl T / T - xl 0 * T⁻¹) / α = (∫ t in (0:ℝ)..T, C t) / T := by
    filter_upwards [eventually_gt_atTop 0] with T hT
    rw [avg_C_free hα C xl hC (hxl T)]
    field_simp
  have h0 : Tendsto (fun T : ℝ => (xl T / T - xl 0 * T⁻¹) / α) atTop (𝓝 0) := by
    have := (hsub.sub (tendsto_inv_atTop_zero.const_mul (xl 0))).div_const α
    simpa using this
  have := (tendsto_const_nhds (x := δ)).add h0
  rw [add_zero] at this
  exact this.congr' hev

/-- **SpinSAT's own Euler step, any step sizes.** With `x_l ← max 1 (x_l + α dt (C - δ))`
(the projected Euler step with the cap never reached), the step-weighted sum of `C`
obeys `Σ dt C ≤ δ Σ dt + (x_l(n) - x_l(0))/α`. -/
theorem euler_sum_C_le {α δ : ℝ} (hα : 0 < α) (dt C xl : ℕ → ℝ)
    (hstep : ∀ k, xl (k + 1) = max 1 (xl k + α * dt k * (C k - δ))) (n : ℕ) :
    ∑ k ∈ Finset.range n, dt k * C k
      ≤ δ * ∑ k ∈ Finset.range n, dt k + (xl n - xl 0) / α := by
  induction n with
  | zero => simp
  | succ n ih =>
    rw [Finset.sum_range_succ, Finset.sum_range_succ]
    have h1 : xl n + α * dt n * (C n - δ) ≤ xl (n + 1) := by rw [hstep n]; exact le_max_right _ _
    have h2 : dt n * C n ≤ δ * dt n + (xl (n + 1) - xl n) / α := by
      have h3 : dt n * C n - δ * dt n ≤ (xl (n + 1) - xl n) / α := by
        rw [le_div_iff₀ hα]; nlinarith
      linarith
    calc _ ≤ δ * ∑ k ∈ Finset.range n, dt k + (xl n - xl 0) / α + (δ * dt n + (xl (n+1) - xl n) / α) :=
          add_le_add ih h2
      _ = _ := by ring

/-- With the floor never reached, the Euler sum is an equality: `Σ dt (C - δ) = (x_l(n) - x_l(0))/α`. -/
theorem euler_sum_free {α δ : ℝ} (hα : α ≠ 0) (dt C xl : ℕ → ℝ)
    (hstep : ∀ k, xl (k + 1) = xl k + α * dt k * (C k - δ)) (n : ℕ) :
    ∑ k ∈ Finset.range n, dt k * (C k - δ) = (xl n - xl 0) / α := by
  induction n with
  | zero => simp
  | succ n ih =>
    rw [Finset.sum_range_succ, ih, hstep n]
    field_simp
    ring

/-- **Violated fraction for SpinSAT's Euler steps.** Over a finite set of clauses, with
nonnegative steps and `C ≥ 0`, the step-weighted count of violated clauses (`C ≥ 1/2`) is at
most `2 (M δ Σ dt + Σ_m (x_l,m(n) - x_l,m(0))/α)`. -/
theorem euler_violated_le {ι : Type*} (s : Finset ι) {α δ : ℝ} (hα : 0 < α) (dt : ℕ → ℝ)
    (hdt : ∀ k, 0 ≤ dt k) (C xl : ι → ℕ → ℝ) (hC0 : ∀ m k, 0 ≤ C m k)
    (hstep : ∀ m k, xl m (k + 1) = max 1 (xl m k + α * dt k * (C m k - δ))) (n : ℕ) :
    ∑ m ∈ s, ∑ k ∈ Finset.range n, dt k * (if 1/2 ≤ C m k then 1 else 0)
      ≤ 2 * (s.card * δ * ∑ k ∈ Finset.range n, dt k
        + (∑ m ∈ s, (xl m n - xl m 0)) / α) := by
  have key : ∀ m, ∑ k ∈ Finset.range n, dt k * (if 1/2 ≤ C m k then 1 else 0)
      ≤ 2 * (δ * ∑ k ∈ Finset.range n, dt k + (xl m n - xl m 0) / α) := by
    intro m
    refine le_trans ?_ (mul_le_mul_of_nonneg_left (euler_sum_C_le hα dt (C m) (xl m) (hstep m) n)
      (by norm_num))
    rw [Finset.mul_sum]
    refine Finset.sum_le_sum fun k _ => ?_
    split_ifs with h
    · nlinarith [hdt k]
    · nlinarith [hdt k, hC0 m k]
  refine (Finset.sum_le_sum fun m (_ : m ∈ s) => key m).trans (le_of_eq ?_)
  simp only [mul_add, Finset.sum_add_distrib, Finset.sum_const, nsmul_eq_mul,
    ← Finset.mul_sum, ← Finset.sum_div]
  ring

/-- **Every clause:** `∫₀ᵀ C ≤ δ T + (x_l(T) - x_l(0))/α`, floor visits included. -/
theorem int_C_le {α δ T : ℝ} (hα : 0 < α) (hT : 0 ≤ T) (C A xl : ℝ → ℝ) (hC : Continuous C)
    (hA : IntervalIntegrable A volume 0 T) (hrate : FloorRate δ C A)
    (hxl : xl T = xl 0 + α * ∫ t in (0:ℝ)..T, A t) :
    ∫ t in (0:ℝ)..T, C t ≤ δ * T + (xl T - xl 0) / α := by
  have hCi : IntervalIntegrable C volume 0 T := hC.intervalIntegrable _ _
  have hmono : ∫ t in (0:ℝ)..T, (C t - δ) ≤ ∫ t in (0:ℝ)..T, A t :=
    integral_mono_on hT (hCi.sub intervalIntegrable_const) hA fun t _ => sub_le_rate hrate t
  rw [integral_sub hCi intervalIntegrable_const] at hmono
  simp only [intervalIntegral.integral_const, smul_eq_mul, sub_zero] at hmono
  have : ∫ t in (0:ℝ)..T, A t = (xl T - xl 0) / α := by
    field_simp; linarith
  linarith

/-- Time violated (`C ≥ 1/2`) is at most `2 ∫ C`, as `C ≥ 0`. -/
theorem violated_time_le {T : ℝ} (hT : 0 ≤ T) (C : ℝ → ℝ) (hC : Continuous C)
    (hC0 : ∀ t, 0 ≤ C t) :
    ∫ t in (0:ℝ)..T, Set.indicator {t | 1/2 ≤ C t} (fun _ => (1:ℝ)) t
      ≤ 2 * ∫ t in (0:ℝ)..T, C t := by
  have hS : MeasurableSet {t | (1:ℝ)/2 ≤ C t} := measurableSet_le measurable_const hC.measurable
  have hI : IntervalIntegrable (Set.indicator {t | 1/2 ≤ C t} (fun _ => (1:ℝ))) volume 0 T := by
    rw [intervalIntegrable_iff]
    exact (integrableOn_const (by simp)).indicator hS
  rw [← intervalIntegral.integral_const_mul]
  refine integral_mono_on hT hI ((hC.intervalIntegrable _ _).const_mul 2) fun t _ => ?_
  by_cases h : (1:ℝ)/2 ≤ C t
  · rw [Set.indicator_of_mem (by exact h)]; linarith
  · rw [Set.indicator_of_notMem (by exact h)]; linarith [hC0 t]

/-- **Violated fraction.** Over `M` clauses that start at the floor, the time average of the
number of violated clauses is at most `M (2δ + 2 (mean x_l(T) - 1)/(α T))`, written here
without division by `M`. -/
theorem violated_fraction_le {ι : Type*} (s : Finset ι) {α δ T : ℝ} (hα : 0 < α) (hT : 0 < T)
    (C A xl : ι → ℝ → ℝ) (hC : ∀ m, Continuous (C m)) (hC0 : ∀ m t, 0 ≤ C m t)
    (hA : ∀ m, IntervalIntegrable (A m) volume 0 T) (hrate : ∀ m, FloorRate δ (C m) (A m))
    (hxl : ∀ m, xl m T = xl m 0 + α * ∫ t in (0:ℝ)..T, A m t) :
    (∑ m ∈ s, ∫ t in (0:ℝ)..T, Set.indicator {t | 1/2 ≤ C m t} (fun _ => (1:ℝ)) t) / T
      ≤ s.card * (2 * δ) + 2 * (∑ m ∈ s, (xl m T - xl m 0)) / (α * T) := by
  have key : ∀ m, ∫ t in (0:ℝ)..T, Set.indicator {t | 1/2 ≤ C m t} (fun _ => (1:ℝ)) t
      ≤ 2 * (δ * T + (xl m T - xl m 0) / α) := fun m =>
    (violated_time_le hT.le (C m) (hC m) (hC0 m)).trans
      (by linarith [int_C_le hα hT.le (C m) (A m) (xl m) (hC m) (hA m) (hrate m) (hxl m)])
  have hsum := Finset.sum_le_sum fun m (_ : m ∈ s) => key m
  rw [div_le_iff₀ hT]
  calc _ ≤ ∑ m ∈ s, 2 * (δ * T + (xl m T - xl m 0) / α) := hsum
    _ = (s.card * (2 * δ) + 2 * (∑ m ∈ s, (xl m T - xl m 0)) / (α * T)) * T := by
      simp only [mul_add, Finset.sum_add_distrib, Finset.sum_const, nsmul_eq_mul,
        ← Finset.mul_sum, ← Finset.sum_div]
      field_simp

end SpinSAT
