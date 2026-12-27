import Mathlib

/-!
# Periodic orbits: a time-average obstruction

On a periodic orbit, a clause whose memories never touch their bounds obeys the unprojected
equations `ẋ_s = β(x_s+ε)(C-γ)` and `ẋ_l = α(C-δ)` for a whole period. Then
`∫ (C-γ) = 0` (from `log(x_s+ε)`) and `∫ (C-δ) = 0`, which is impossible when `δ < γ`.
So on every periodic orbit, every clause has a memory clamp (x_s at 0 or 1, or x_l at its
floor or cap) active at some time in each period.
-/

namespace SpinSAT

theorem mean_C_xl {α δ T : ℝ} (hα : α ≠ 0) (C xl : ℝ → ℝ) (hC : Continuous C)
    (hxl : ∀ t, HasDerivAt xl (α * (C t - δ)) t) (hper : xl T = xl 0) :
    ∫ t in (0:ℝ)..T, C t = δ * T := by
  have hint : IntervalIntegrable (fun t => α * (C t - δ)) MeasureTheory.volume 0 T :=
    (by fun_prop : Continuous fun t => α * (C t - δ)).intervalIntegrable _ _
  have h := intervalIntegral.integral_eq_sub_of_hasDerivAt (fun t _ => hxl t) hint
  rw [hper, sub_self] at h
  have hCi : IntervalIntegrable C MeasureTheory.volume 0 T := hC.intervalIntegrable _ _
  rw [intervalIntegral.integral_const_mul, intervalIntegral.integral_sub hCi
    intervalIntegrable_const] at h
  simp at h
  rcases h with h | h
  · exact absurd h hα
  · linarith

theorem mean_C_xs {β ε γ T : ℝ} (hβ : β ≠ 0) (C xs : ℝ → ℝ) (hC : Continuous C)
    (hxs : ∀ t, HasDerivAt xs (β * (xs t + ε) * (C t - γ)) t) (hpos : ∀ t, 0 < xs t + ε)
    (hper : xs T = xs 0) :
    ∫ t in (0:ℝ)..T, C t = γ * T := by
  have hlog : ∀ t, HasDerivAt (fun s => Real.log (xs s + ε)) (β * (C t - γ)) t := by
    intro t
    have h1 : HasDerivAt (fun s => xs s + ε) (β * (xs t + ε) * (C t - γ)) t :=
      (hxs t).add_const ε
    have h2 := h1.log (hpos t).ne'
    convert h2 using 1
    field_simp [(hpos t).ne']
  have hint : IntervalIntegrable (fun t => β * (C t - γ)) MeasureTheory.volume 0 T :=
    (by fun_prop : Continuous fun t => β * (C t - γ)).intervalIntegrable _ _
  have h := intervalIntegral.integral_eq_sub_of_hasDerivAt (fun t _ => hlog t) hint
  simp only [hper, sub_self] at h
  have hCi : IntervalIntegrable C MeasureTheory.volume 0 T := hC.intervalIntegrable _ _
  rw [intervalIntegral.integral_const_mul, intervalIntegral.integral_sub hCi
    intervalIntegrable_const] at h
  simp at h
  rcases h with h | h
  · exact absurd h hβ
  · linarith

/-- **No periodic orbit with an unclamped clause.** If on `[0,T]` a clause's `x_s` and `x_l`
both follow the unprojected memory equations (no clamp active) and return to their values,
then `γ = δ`, contradicting `δ < γ`. -/
theorem no_periodic_unclamped {α β ε γ δ T : ℝ} (hα : α ≠ 0) (hβ : β ≠ 0) (hδγ : δ < γ)
    (hT : 0 < T) (C xs xl : ℝ → ℝ) (hC : Continuous C)
    (hxs : ∀ t, HasDerivAt xs (β * (xs t + ε) * (C t - γ)) t) (hpos : ∀ t, 0 < xs t + ε)
    (hxl : ∀ t, HasDerivAt xl (α * (C t - δ)) t)
    (hps : xs T = xs 0) (hpl : xl T = xl 0) : False := by
  have h1 := mean_C_xs hβ C xs hC hxs hpos hps
  have h2 := mean_C_xl hα C xl hC hxl hpl
  have : γ * T = δ * T := by rw [← h1, ← h2]
  have := mul_right_cancel₀ hT.ne' this
  linarith

end SpinSAT
