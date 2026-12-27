import SpinSATProofs.FixedPoints

/-!
# The restricted solution orthant is invariant under the algorithm (SM Theorem VII.2, first half)

Let `a` be a satisfying assignment and `I` a set of variables such that every clause has a
literal on a variable of `I` that is true under `a` (this is what a "proper isolated index set"
gives: the other variables are free). The restricted orthant is
`J' = { v : ∀ i ∈ I, s_i v_i ≥ 1 - 2γ }` with `s_i = ±1` the sign of `a_i`.
With `x_s = 0`, one forward-Euler step with clamping, **for any step size**, keeps `x_s = 0`,
keeps `v` in `J'` and moves every `v_i`, `i ∈ I`, only towards `s_i`. Both rigidity forms, any
`x_l ≥ 1`, any gradient-like term (it is multiplied by `x_s = 0`).
-/

namespace SpinSAT
open Finset

variable {n m : ℕ}

noncomputable def sgnB (b : Bool) : ℝ := if b then 1 else -1

noncomputable def clampR' (lo hi x : ℝ) : ℝ := max lo (min hi x)

theorem orthant_step (P : Params) {p : ℕ} (F : Fin m → List (Lit n)) (σ : Fin m → Lit n)
    (G : Fin n → Fin m → ℝ) (v : Fin n → ℝ) (xl : Fin m → ℝ) (hxl : ∀ j, 1 ≤ xl j)
    (hv : ∀ i, |v i| ≤ 1)
    (hσ : ∀ j, σ j ∈ F j ∧ Lval v (σ j) = Cm v (F j))
    (a : Fin n → Bool) (I : Finset (Fin n))
    (hcov : ∀ j, ∃ l ∈ F j, l.var ∈ I ∧ l.holds a)
    (hJ : ∀ i ∈ I, 1 - 2 * P.γ ≤ sgnB (a i) * v i) (dt : ℝ) (hdt : 0 ≤ dt) :
    let xs : Fin m → ℝ := fun _ => 0
    let f := rawV P p F σ G v xs xl
    (∀ j, clampR' 0 1 (xs j + dt * rawS P F v xs j) = 0) ∧
    (∀ i ∈ I, sgnB (a i) * v i ≤ sgnB (a i) * clampR' (-1) 1 (v i + dt * f i)) := by
  intro xs f
  have hγpos : 0 < P.γ := lt_trans P.hδ P.hδγ
  -- every clause has C ≤ γ
  have hCγ : ∀ j, Cm v (F j) ≤ P.γ := by
    intro j
    obtain ⟨l, hl, hlI, hla⟩ := hcov j
    refine (Cm_le v (F j) hl).trans ?_
    have := hJ _ hlI
    unfold Lval; unfold Lit.holds at hla; unfold sgnB at this; unfold Lit.q
    rw [hla] at this
    split_ifs at this ⊢ <;> linarith
  refine ⟨fun j => ?_, fun i hi => ?_⟩
  · have : xs j + dt * rawS P F v xs j ≤ 0 := by
      unfold rawS; simp only [xs, zero_add]
      have h1 : 0 ≤ P.β * P.ε := (mul_pos P.hβ P.hε).le
      have h2 : Cm v (F j) - P.γ ≤ 0 := by linarith [hCγ j]
      have := mul_nonpos_of_nonneg_of_nonpos h1 h2
      nlinarith
    unfold clampR'; rw [min_eq_right (by linarith), max_eq_left this]
  · -- the pushes on v_i all point towards s_i
    have hsi : sgnB (a i) = 1 ∨ sgnB (a i) = -1 := by unfold sgnB; split_ifs <;> simp
    have hsv : 0 < sgnB (a i) * v i := by linarith [hJ i hi, P.hγ]
    have hf : 0 ≤ sgnB (a i) * f i := by
      simp only [f, rawV, mul_sum]
      apply sum_nonneg; intro k _
      simp only [xs, mul_zero, zero_mul, zero_add, sub_zero, mul_one]
      split_ifs with hk
      · have hqk : 0 < (σ k).q * v i := by
          have := q_mul_pos (c := Cm v (F k)) (by linarith [hCγ k, P.hγ]) (hσ k).2
          rwa [hk] at this
        have hsame : sgnB (a i) = (σ k).q := by
          rcases hsi with a1 | a1 <;> rcases (σ k).q_cases with c | c <;>
            simp only [a1, c] at hsv hqk ⊢ <;> linarith
        rw [hsame]
        have hpos : 0 < P.b + P.ζ * xl k := by
          have := P.hb; have := P.hζ; have := hxl k; positivity
        have e : (σ k).q * ((P.b + P.ζ * xl k) * ((σ k).q * Cm v (F k) ^ p)) =
            (P.b + P.ζ * xl k) * Cm v (F k) ^ p := by
          linear_combination ((P.b + P.ζ * xl k) * Cm v (F k) ^ p) * (σ k).q_sq
        rw [e]; exact mul_nonneg hpos.le (pow_nonneg (Cm_nonneg hv _) p)
      · simp
    have hvb := abs_le.mp (hv i)
    unfold clampR'
    rcases hsi with a1 | a1 <;> rw [a1] at hf ⊢
    · have : 0 ≤ dt * f i := mul_nonneg hdt (by linarith)
      simp only [one_mul]
      exact le_max_of_le_right (le_min hvb.2 (by linarith))
    · have : dt * f i ≤ 0 := mul_nonpos_of_nonneg_of_nonpos hdt (by linarith)
      have h3 : max (-1) (min 1 (v i + dt * f i)) ≤ v i :=
        max_le hvb.1 ((min_le_right _ _).trans (by linarith))
      linarith

end SpinSAT
