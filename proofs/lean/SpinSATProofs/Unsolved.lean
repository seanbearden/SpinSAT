import SpinSATProofs.Balance

/-!
# What memory balance rules out: never-solving orbits below the cap

SpinSAT stops as soon as every clause has `C_m < 1/2`. A trajectory "has not solved" on a time
window if at every time some clause has `C_m ≥ 1/2`. Combined with the memory identities of
`Balance.lean` (fixed `α`, `x_l` floor 1, cap never reached):

* `euler_unsolved_growth`, `flow_unsolved_growth`: while unsolved, the total long-term memory grows
  at least at rate `α (1/2 - M δ)`: `α (1/2 - Mδ) T ≤ Σ_m (x_l,m(T) - x_l,m(0))`.
* `no_unsolved_periodic`: so if `M δ < 1/2`, no periodic orbit that never solves and never touches
  the cap exists, and (`solve_or_cap_time`) every trajectory solves or reaches the cap `X` within
  time `M (X - 1) / (α (1/2 - Mδ))`. For SpinSAT's `δ = 1/20` this needs `M < 10` clauses.
* `euler_periodic_xs_touches_zero`: for any `M`, on a periodic orbit of the code's Euler scheme
  that never reaches the `x_l` cap, every clause's short-term memory `x_s` is clamped to 0 at
  some step of each period (otherwise `Σ dt C ≥ γ Σ dt`, against `Σ dt C ≤ δ Σ dt`, `δ < γ`).
-/

namespace SpinSAT

open MeasureTheory intervalIntegral

/-- **Euler, unsolved steps.** If at each of the first `n` steps some clause of `s` is violated,
the total memory gained is at least `α (1/2 - |s| δ) Σ dt`. -/
theorem euler_unsolved_growth {ι : Type*} (s : Finset ι) {α δ : ℝ} (hα : 0 < α) (dt : ℕ → ℝ)
    (hdt : ∀ k, 0 ≤ dt k) (C xl : ι → ℕ → ℝ) (hC0 : ∀ m k, 0 ≤ C m k)
    (hstep : ∀ m k, xl m (k + 1) = max 1 (xl m k + α * dt k * (C m k - δ))) (n : ℕ)
    (hun : ∀ k < n, ∃ m ∈ s, 1/2 ≤ C m k) :
    α * (1/2 - s.card * δ) * ∑ k ∈ Finset.range n, dt k ≤ ∑ m ∈ s, (xl m n - xl m 0) := by
  -- each unsolved step: Σ_m C ≥ 1/2
  have hstepC : ∀ k ∈ Finset.range n, dt k * (1/2) ≤ ∑ m ∈ s, dt k * C m k := by
    intro k hk
    obtain ⟨m, hm, hCm⟩ := hun k (Finset.mem_range.mp hk)
    rw [← Finset.mul_sum]
    apply mul_le_mul_of_nonneg_left _ (hdt k)
    exact hCm.trans (Finset.single_le_sum (fun i _ => hC0 i k) hm)
  have h1 := Finset.sum_le_sum hstepC
  rw [Finset.sum_comm] at h1
  have h2 : ∀ m ∈ s, ∑ k ∈ Finset.range n, dt k * C m k
      ≤ δ * ∑ k ∈ Finset.range n, dt k + (xl m n - xl m 0) / α :=
    fun m _ => euler_sum_C_le hα dt (C m) (xl m) (hstep m) n
  have h3 := (h1.trans (Finset.sum_le_sum h2))
  simp only [Finset.sum_add_distrib, Finset.sum_const, nsmul_eq_mul, ← Finset.sum_mul,
    ← Finset.sum_div] at h3
  have h4 : (∑ k ∈ Finset.range n, dt k) * (1/2) - s.card * (δ * ∑ k ∈ Finset.range n, dt k)
      ≤ (∑ m ∈ s, (xl m n - xl m 0)) / α := by linarith
  rw [le_div_iff₀ hα] at h4
  linarith

/-- **Flow, unsolved window.** The same for the projected flow in integral form. -/
theorem flow_unsolved_growth {ι : Type*} (s : Finset ι) {α δ T : ℝ} (hα : 0 < α) (hT : 0 ≤ T)
    (C A xl : ι → ℝ → ℝ) (hC : ∀ m, Continuous (C m)) (hC0 : ∀ m t, 0 ≤ C m t)
    (hA : ∀ m, IntervalIntegrable (A m) volume 0 T) (hrate : ∀ m, FloorRate δ (C m) (A m))
    (hxl : ∀ m, xl m T = xl m 0 + α * ∫ t in (0:ℝ)..T, A m t)
    (hun : ∀ t ∈ Set.Icc 0 T, ∃ m ∈ s, 1/2 ≤ C m t) :
    α * (1/2 - s.card * δ) * T ≤ ∑ m ∈ s, (xl m T - xl m 0) := by
  have hsumint : ∫ t in (0:ℝ)..T, ∑ m ∈ s, C m t = ∑ m ∈ s, ∫ t in (0:ℝ)..T, C m t :=
    intervalIntegral.integral_finsetSum fun m _ => (hC m).intervalIntegrable _ _
  have hlow : (1/2 : ℝ) * T ≤ ∫ t in (0:ℝ)..T, ∑ m ∈ s, C m t := by
    have := intervalIntegral.integral_mono_on hT (intervalIntegrable_const (μ := volume) (c := (1/2 : ℝ)))
      ((continuous_finsetSum s fun m _ => hC m).intervalIntegrable 0 T) fun t ht => by
        obtain ⟨m, hm, hCm⟩ := hun t (by simpa [Set.uIcc_of_le hT] using ht)
        exact hCm.trans (Finset.single_le_sum (fun i _ => hC0 i t) hm)
    simpa [intervalIntegral.integral_const, mul_comm] using this
  have hup : ∀ m ∈ s, ∫ t in (0:ℝ)..T, C m t ≤ δ * T + (xl m T - xl m 0) / α :=
    fun m _ => int_C_le hα hT (C m) (A m) (xl m) (hC m) (hA m) (hrate m) (hxl m)
  have h3 := hlow.trans (hsumint ▸ Finset.sum_le_sum hup)
  simp only [Finset.sum_add_distrib, Finset.sum_const, nsmul_eq_mul, ← Finset.sum_div] at h3
  have h4 : (1/2) * T - s.card * (δ * T) ≤ (∑ m ∈ s, (xl m T - xl m 0)) / α := by linarith
  rw [le_div_iff₀ hα] at h4
  linarith

/-- **No never-solving periodic orbit below the cap when `Mδ < 1/2`** (Euler form; the flow form
follows from `flow_unsolved_growth` the same way). -/
theorem no_unsolved_periodic {ι : Type*} (s : Finset ι) {α δ : ℝ} (hα : 0 < α)
    (hMδ : s.card * δ < 1/2) (dt : ℕ → ℝ) (hdt : ∀ k, 0 ≤ dt k) (C xl : ι → ℕ → ℝ)
    (hC0 : ∀ m k, 0 ≤ C m k)
    (hstep : ∀ m k, xl m (k + 1) = max 1 (xl m k + α * dt k * (C m k - δ))) (n : ℕ)
    (hpos : 0 < ∑ k ∈ Finset.range n, dt k)
    (hun : ∀ k < n, ∃ m ∈ s, 1/2 ≤ C m k) (hper : ∀ m ∈ s, xl m n = xl m 0) : False := by
  have h := euler_unsolved_growth s hα dt hdt C xl hC0 hstep n hun
  rw [Finset.sum_eq_zero (s := s) (f := fun m => xl m n - xl m 0)
    fun m hm => by simp [hper m hm]] at h
  have : 0 < α * (1/2 - s.card * δ) * ∑ k ∈ Finset.range n, dt k :=
    mul_pos (mul_pos hα (by linarith)) hpos
  linarith

/-- **Solve or reach the cap.** If `Mδ < 1/2`, memory starts at the floor and stays `≤ X`, then
the time spent unsolved is at most `M (X - 1) / (α (1/2 - Mδ))`. -/
theorem solve_or_cap_time {ι : Type*} (s : Finset ι) {α δ X : ℝ} (hα : 0 < α)
    (hMδ : s.card * δ < 1/2) (dt : ℕ → ℝ) (hdt : ∀ k, 0 ≤ dt k) (C xl : ι → ℕ → ℝ)
    (hC0 : ∀ m k, 0 ≤ C m k)
    (hstep : ∀ m k, xl m (k + 1) = max 1 (xl m k + α * dt k * (C m k - δ))) (n : ℕ)
    (hun : ∀ k < n, ∃ m ∈ s, 1/2 ≤ C m k) (h0 : ∀ m ∈ s, xl m 0 = 1) (hX : ∀ m ∈ s, xl m n ≤ X) :
    ∑ k ∈ Finset.range n, dt k ≤ s.card * (X - 1) / (α * (1/2 - s.card * δ)) := by
  have h := euler_unsolved_growth s hα dt hdt C xl hC0 hstep n hun
  have hb : ∑ m ∈ s, (xl m n - xl m 0) ≤ s.card * (X - 1) := by
    calc ∑ m ∈ s, (xl m n - xl m 0) ≤ ∑ m ∈ s, (X - 1) :=
          Finset.sum_le_sum fun m hm => by rw [h0 m hm]; linarith [hX m hm]
      _ = s.card * (X - 1) := by simp [mul_sub]
  rw [le_div_iff₀ (mul_pos hα (by linarith))]
  linarith

/-- **On any periodic orbit below the cap, every `x_s` touches 0.** Code's Euler step for one
clause: `x_s ← clamp(x_s + dt β (x_s + ε)(C - γ), 0, 1)` and `x_l ← max 1 (x_l + α dt (C - δ))`.
If both return to their values after `n` steps with `Σ dt > 0` and `δ < γ`, then `x_s` is
clamped to 0 at some step. -/
theorem euler_periodic_xs_touches_zero {α β ε γ δ : ℝ} (hα : 0 < α) (hβ : 0 < β) (hε : 0 < ε)
    (hδγ : δ < γ) (dt C xs xl : ℕ → ℝ) (hxs0 : ∀ k, 0 ≤ xs k)
    (hs : ∀ k, xs (k + 1) = max 0 (min 1 (xs k + dt k * β * (xs k + ε) * (C k - γ))))
    (hl : ∀ k, xl (k + 1) = max 1 (xl k + α * dt k * (C k - δ))) (n : ℕ)
    (hpos : 0 < ∑ k ∈ Finset.range n, dt k) (hps : xs n = xs 0) (hpl : xl n = xl 0) :
    ∃ k < n, xs (k + 1) = 0 := by
  by_contra hno
  push Not at hno
  -- each step: log(xs' + ε) - log(xs + ε) ≤ dt β (C - γ)
  have hlog : ∀ k < n, Real.log (xs (k + 1) + ε) - Real.log (xs k + ε) ≤ dt k * β * (C k - γ) := by
    intro k hk
    have hpos' : 0 < xs (k + 1) := lt_of_le_of_ne (hxs0 _) (Ne.symm (hno k hk))
    set y := xs k + dt k * β * (xs k + ε) * (C k - γ)
    have hle : xs (k + 1) ≤ y := by
      rw [hs k] at hpos' ⊢
      rcases le_total (min 1 y) 0 with h | h
      · rw [max_eq_left h] at hpos'; exact absurd hpos' (lt_irrefl 0)
      · rw [max_eq_right h]; exact min_le_right _ _
    have he : 0 < xs k + ε := by linarith [hxs0 k]
    have hfac : y + ε = (xs k + ε) * (1 + dt k * β * (C k - γ)) := by simp only [y]; ring
    have hu : 0 < 1 + dt k * β * (C k - γ) := by
      have : 0 < (xs k + ε) * (1 + dt k * β * (C k - γ)) := by rw [← hfac]; linarith
      exact pos_of_mul_pos_right this he.le
    have h1 : Real.log (xs (k + 1) + ε) ≤ Real.log (y + ε) :=
      Real.log_le_log (by linarith) (by linarith)
    rw [hfac, Real.log_mul he.ne' hu.ne'] at h1
    have h2 := Real.log_le_sub_one_of_pos hu
    linarith
  have hsum := Finset.sum_le_sum fun k hk => hlog k (Finset.mem_range.mp hk)
  rw [Finset.sum_range_sub (fun k => Real.log (xs k + ε)), hps, sub_self] at hsum
  -- so Σ dt C ≥ γ Σ dt
  have hge : γ * ∑ k ∈ Finset.range n, dt k ≤ ∑ k ∈ Finset.range n, dt k * C k := by
    have : 0 ≤ β * (∑ k ∈ Finset.range n, dt k * C k - γ * ∑ k ∈ Finset.range n, dt k) := by
      rw [Finset.mul_sum, mul_sub, Finset.mul_sum, Finset.mul_sum, ← Finset.sum_sub_distrib]
      refine hsum.trans (le_of_eq (Finset.sum_congr rfl fun k _ => by ring))
    nlinarith [(mul_nonneg_iff_of_pos_left hβ).mp this]
  have hle := euler_sum_C_le hα dt C xl hl n
  rw [hpl, sub_self, zero_div, add_zero] at hle
  nlinarith

end SpinSAT
