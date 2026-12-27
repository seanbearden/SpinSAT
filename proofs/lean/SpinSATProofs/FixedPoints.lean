import SpinSATProofs.Basic

/-!
# Fixed points of the bounded DMM flow

The SM (Sect. VI.B) keeps the state in the box `O = [-1,1]^n × [0,1]^m × [1, x_max]^m` by
cancelling the outward component of the field on each face (Corollary VI.2.1); the code does
the same by clamping. We model that projection coordinate by coordinate.

The voltage field is SM Eq. (17), with the bare "1" of `1 + ζ x_l` written `b` and the
rigidity of size `C^p`: `p = 1` is the paper's Eq. (6)/(17), `p = 2` is the SpinSAT default
(`rigidity_linear = false`). The gradient-like values `G i j` are left arbitrary: at a fixed point
`x_s = 0` removes them, so the result holds for any gradient-like term.
-/

namespace SpinSAT
open Finset

/-- Projection of one coordinate on `[lo, hi]`: an outward push on a face is cancelled. -/
noncomputable def proj (lo hi x f : ℝ) : ℝ :=
  if x ≤ lo ∧ f < 0 then 0 else if hi ≤ x ∧ 0 < f then 0 else f

/-- Projection with no upper face (the SM's `x_l ∈ [1, +∞)`). -/
noncomputable def projLo (lo x f : ℝ) : ℝ := if x ≤ lo ∧ f < 0 then 0 else f

structure Params where
  α : ℝ
  β : ℝ
  γ : ℝ
  δ : ℝ
  ε : ℝ
  ζ : ℝ
  b : ℝ
  hα : 0 < α
  hβ : 0 < β
  hδ : 0 < δ
  hδγ : δ < γ
  hγ : γ < 1/2
  hε : 0 < ε
  hζ : 0 ≤ ζ
  hb : 0 < b

variable {n m : ℕ}

/-- Raw voltage field (SM Eq. 17). `σ j` is the literal of clause `j` that holds the clause
(the `argmin`); `G i j` the gradient-like value. -/
noncomputable def rawV (P : Params) (p : ℕ) (F : Fin m → List (Lit n)) (σ : Fin m → Lit n)
    (G : Fin n → Fin m → ℝ) (v : Fin n → ℝ) (xs xl : Fin m → ℝ) (i : Fin n) : ℝ :=
  ∑ j, (xl j * xs j * G i j +
    (P.b + P.ζ * xl j) * (1 - xs j) * (if (σ j).var = i then (σ j).q * Cm v (F j) ^ p else 0))

noncomputable def rawS (P : Params) (F : Fin m → List (Lit n)) (v : Fin n → ℝ) (xs : Fin m → ℝ)
    (j : Fin m) : ℝ := P.β * (xs j + P.ε) * (Cm v (F j) - P.γ)

noncomputable def rawL (P : Params) (F : Fin m → List (Lit n)) (v : Fin n → ℝ) (j : Fin m) : ℝ :=
  P.α * (Cm v (F j) - P.δ)

/-- The state is a fixed point of the projected flow with **no cap** on `x_l`. -/
def IsFixedUncapped (P : Params) (p : ℕ) (F : Fin m → List (Lit n)) (σ : Fin m → Lit n)
    (G : Fin n → Fin m → ℝ) (v : Fin n → ℝ) (xs xl : Fin m → ℝ) : Prop :=
  (∀ i, proj (-1) 1 (v i) (rawV P p F σ G v xs xl i) = 0) ∧
  (∀ j, proj 0 1 (xs j) (rawS P F v xs j) = 0) ∧
  (∀ j, projLo 1 (xl j) (rawL P F v j) = 0)

/-- The same with the cap `x_l ≤ X` of the main text (`X = 10^4 M`). -/
def IsFixedCapped (P : Params) (p : ℕ) (X : ℝ) (F : Fin m → List (Lit n)) (σ : Fin m → Lit n)
    (G : Fin n → Fin m → ℝ) (v : Fin n → ℝ) (xs xl : Fin m → ℝ) : Prop :=
  (∀ i, proj (-1) 1 (v i) (rawV P p F σ G v xs xl i) = 0) ∧
  (∀ j, proj 0 1 (xs j) (rawS P F v xs j) = 0) ∧
  (∀ j, proj 1 X (xl j) (rawL P F v j) = 0)

lemma projLo_eq_zero {lo x f : ℝ} (h : projLo lo x f = 0) : f = 0 ∨ (x ≤ lo ∧ f < 0) := by
  unfold projLo at h; split_ifs at h with h1
  · exact Or.inr h1
  · exact Or.inl h

lemma proj_eq_zero {lo hi x f : ℝ} (h : proj lo hi x f = 0) :
    f = 0 ∨ (x ≤ lo ∧ f < 0) ∨ (hi ≤ x ∧ 0 < f) := by
  unfold proj at h; split_ifs at h with h1 h2
  · exact Or.inr (Or.inl h1)
  · exact Or.inr (Or.inr h2)
  · exact Or.inl h

/-- Clauses where variable `i` holds the clause agree in polarity once `C ≤ δ < 1/2`:
`q v_i ≥ 1 - 2δ > 0`. -/
lemma q_mul_pos {v : Fin n → ℝ} {l : Lit n} {c : ℝ} (hc : c < 1/2) (h : Lval v l = c) :
    0 < l.q * v l.var := by unfold Lval at h; linarith

/-- **Fixed points of the uncapped bounded flow are exactly the solutions** (SM Prop. VI.5 and
Cor. VII.2.1, sharpened): a state is fixed iff every clause has `C_m = 0` (some literal sits
exactly at its true value `±1`), `x_s = 0` and `x_l = 1`. This holds for both rigidity forms and
for any gradient-like term. -/
theorem fixed_uncapped_iff (P : Params) {p : ℕ} (hp : 1 ≤ p) (F : Fin m → List (Lit n))
    (σ : Fin m → Lit n) (G : Fin n → Fin m → ℝ) (v : Fin n → ℝ) (xs xl : Fin m → ℝ)
    (hv : ∀ i, |v i| ≤ 1) (hxs : ∀ j, 0 ≤ xs j ∧ xs j ≤ 1) (hxl : ∀ j, 1 ≤ xl j)
    (hσ : ∀ j, σ j ∈ F j ∧ Lval v (σ j) = Cm v (F j)) :
    IsFixedUncapped P p F σ G v xs xl ↔
      (∀ j, Cm v (F j) = 0) ∧ (∀ j, xs j = 0) ∧ (∀ j, xl j = 1) := by
  have hpos : ∀ j, 0 < P.b + P.ζ * xl j := fun j => by
    have := P.hb; have := P.hζ; have := hxl j; positivity
  constructor
  · rintro ⟨hV, hS, hL⟩
    -- step 1: C_j ≤ δ
    have hCδ : ∀ j, Cm v (F j) ≤ P.δ := by
      intro j
      rcases projLo_eq_zero (hL j) with h | ⟨_, h⟩ <;> unfold rawL at h
      · have := P.hα
        have : Cm v (F j) - P.δ = 0 := by
          rcases mul_eq_zero.mp h with h' | h'
          · linarith
          · exact h'
        linarith
      · have := P.hα; nlinarith
    have hChalf : ∀ j, Cm v (F j) < 1/2 := fun j => by
      linarith [hCδ j, P.hδγ, P.hγ]
    -- step 2: x_s = 0
    have hS0 : ∀ j, xs j = 0 := by
      intro j
      have hneg : rawS P F v xs j < 0 := by
        unfold rawS
        have h1 : 0 < P.β * (xs j + P.ε) := by
          have := P.hβ; have := P.hε; have := (hxs j).1; positivity
        have h2 : Cm v (F j) - P.γ < 0 := by linarith [hCδ j, P.hδγ]
        exact mul_neg_of_pos_of_neg h1 h2
      rcases proj_eq_zero (hS j) with h | ⟨h, _⟩ | ⟨_, h⟩
      · linarith
      · linarith [(hxs j).1]
      · linarith
    -- step 3: every C_j = 0
    have hC0 : ∀ j, Cm v (F j) = 0 := by
      intro j
      set i := (σ j).var with hi
      have hqi : 0 < (σ j).q * v i := q_mul_pos (hChalf j) (hσ j).2
      -- every term of q * rawV i is ≥ 0
      have hterm : ∀ k, 0 ≤ (σ j).q * ((xl k * xs k * G i k) + (P.b + P.ζ * xl k) * (1 - xs k) *
          (if (σ k).var = i then (σ k).q * Cm v (F k) ^ p else 0)) := by
        intro k
        rw [hS0 k]; simp only [mul_zero, zero_add, sub_zero, mul_one]
        split_ifs with hk
        · have hqk : 0 < (σ k).q * v i := by
            have := q_mul_pos (hChalf k) (hσ k).2; rwa [hk] at this
          have hsame : (σ j).q = (σ k).q := by
            rcases (σ j).q_cases with a | a <;> rcases (σ k).q_cases with c | c <;>
              simp only [a, c] at hqi hqk ⊢ <;> linarith
          have hC := Cm_nonneg hv (F k)
          rw [hsame, show (σ k).q * (0 * G i k + (P.b + P.ζ * xl k) * ((σ k).q * Cm v (F k) ^ p))
            = (P.b + P.ζ * xl k) * Cm v (F k) ^ p by
              linear_combination ((P.b + P.ζ * xl k) * Cm v (F k) ^ p) * (σ k).q_sq]
          exact mul_nonneg (hpos k).le (pow_nonneg hC p)
        · simp
      have hsum : (σ j).q * rawV P p F σ G v xs xl i =
          ∑ k, (σ j).q * ((xl k * xs k * G i k) + (P.b + P.ζ * xl k) * (1 - xs k) *
            (if (σ k).var = i then (σ k).q * Cm v (F k) ^ p else 0)) := by
        unfold rawV; rw [Finset.mul_sum]
      have hj_term : (σ j).q * ((xl j * xs j * G i j) + (P.b + P.ζ * xl j) * (1 - xs j) *
            (if (σ j).var = i then (σ j).q * Cm v (F j) ^ p else 0)) =
            (P.b + P.ζ * xl j) * Cm v (F j) ^ p := by
        rw [hS0 j, if_pos hi.symm]; simp only [mul_zero, zero_add, sub_zero, mul_one]
        linear_combination ((P.b + P.ζ * xl j) * Cm v (F j) ^ p) * (σ j).q_sq
      rcases proj_eq_zero (hV i) with h | ⟨hb, _⟩ | ⟨hb, _⟩
      · -- raw field is zero: all nonnegative terms vanish
        have hz : ∑ k, (σ j).q * ((xl k * xs k * G i k) + (P.b + P.ζ * xl k) * (1 - xs k) *
            (if (σ k).var = i then (σ k).q * Cm v (F k) ^ p else 0)) = 0 := by
          rw [← hsum, h, mul_zero]
        have := (Finset.sum_eq_zero_iff_of_nonneg (fun k _ => hterm k)).mp hz j (mem_univ j)
        rw [hj_term] at this
        rcases mul_eq_zero.mp this with h1 | h1
        · exact absurd h1 (hpos j).ne'
        · exact pow_eq_zero_iff (by omega) |>.mp h1
      · -- v_i = -1 : then q = -1 and the literal is exactly true
        have hvi : v i = -1 := le_antisymm hb (abs_le.mp (hv i)).1
        rw [← (hσ j).2]; unfold Lval; rw [← hi, hvi]
        rw [hvi] at hqi
        rcases (σ j).q_cases with a | a <;> simp only [a] at hqi ⊢ <;> (try norm_num at hqi) <;> (try norm_num)
      · have hvi : v i = 1 := le_antisymm (abs_le.mp (hv i)).2 hb
        rw [← (hσ j).2]; unfold Lval; rw [← hi, hvi]
        rw [hvi] at hqi
        rcases (σ j).q_cases with a | a <;> simp only [a] at hqi ⊢ <;> (try norm_num at hqi) <;> (try norm_num)
    -- step 4: x_l = 1
    refine ⟨hC0, hS0, fun j => ?_⟩
    rcases projLo_eq_zero (hL j) with h | ⟨h, _⟩
    · unfold rawL at h; rw [hC0 j] at h; have := P.hα; have := P.hδ; nlinarith
    · exact le_antisymm h (hxl j)
  · rintro ⟨hC0, hS0, hL1⟩
    refine ⟨fun i => ?_, fun j => ?_, fun j => ?_⟩
    · have : rawV P p F σ G v xs xl i = 0 := by
        unfold rawV
        apply Finset.sum_eq_zero; intro k _
        rw [hS0 k, hC0 k, zero_pow (by omega)]; simp
      simp [proj, this]
    · unfold proj rawS; rw [hS0 j, hC0 j]
      have : P.β * (0 + P.ε) * (0 - P.γ) < 0 := by
        have hγ : 0 < P.γ := by linarith [P.hδ, P.hδγ]
        have : 0 < P.β * P.ε := mul_pos P.hβ P.hε
        nlinarith
      rw [if_pos ⟨le_refl 0, this⟩]
    · unfold projLo rawL; rw [hL1 j, hC0 j]
      have : P.α * (0 - P.δ) < 0 := by have := P.hα; have := P.hδ; nlinarith
      rw [if_pos ⟨le_refl 1, this⟩]

end SpinSAT
