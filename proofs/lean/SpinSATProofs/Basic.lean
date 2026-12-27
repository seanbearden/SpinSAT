import Mathlib

/-!
# SpinSAT / DMM for k-SAT: the model

Notation follows Bearden, Pei, Di Ventra, Sci. Rep. 10, 19741 (2020) (main text Eqs. 1–6,
Supplementary Eq. 17) and the SpinSAT code (`src/dmm.rs`).
-/

namespace SpinSAT

/-- A literal: a variable and its polarity (`pos = true` means `q = +1`). -/
structure Lit (n : ℕ) where
  var : Fin n
  pos : Bool
deriving DecidableEq

/-- The polarity `q ∈ {+1, -1}`. -/
def Lit.q {n : ℕ} (l : Lit n) : ℝ := if l.pos then 1 else -1

lemma Lit.q_cases {n : ℕ} (l : Lit n) : l.q = 1 ∨ l.q = -1 := by
  unfold Lit.q; split_ifs <;> simp

lemma Lit.q_sq {n : ℕ} (l : Lit n) : l.q * l.q = 1 := by
  rcases l.q_cases with h | h <;> rw [h] <;> norm_num

/-- `L = (1 - q v) / 2`, the literal's distance from being true. -/
noncomputable def Lval {n : ℕ} (v : Fin n → ℝ) (l : Lit n) : ℝ := (1 - l.q * v l.var) / 2

/-- Clause function `C_m = min_l (1 - q_l v_l)/2` (Eq. 1). An empty list gives 1, as in the
code (`clause_constraint` starts the minimum of `1 - q v` at 2). -/
noncomputable def Cm {n : ℕ} (v : Fin n → ℝ) (c : List (Lit n)) : ℝ :=
  c.foldr (fun l acc => min (Lval v l) acc) 1

lemma Cm_le {n : ℕ} (v : Fin n → ℝ) (c : List (Lit n)) {l : Lit n} (hl : l ∈ c) :
    Cm v c ≤ Lval v l := by
  induction c with
  | nil => simp at hl
  | cons a t ih =>
    simp only [Cm, List.foldr_cons] at *
    rcases List.mem_cons.mp hl with h | h
    · subst h; exact min_le_left _ _
    · exact (min_le_right _ _).trans (ih h)

lemma Cm_le_one {n : ℕ} (v : Fin n → ℝ) (c : List (Lit n)) : Cm v c ≤ 1 := by
  induction c with
  | nil => simp [Cm]
  | cons a t ih => simp only [Cm, List.foldr_cons] at *; exact (min_le_right _ _).trans ih

lemma Cm_attained {n : ℕ} (v : Fin n → ℝ) (c : List (Lit n)) :
    Cm v c = 1 ∨ ∃ l ∈ c, Cm v c = Lval v l := by
  induction c with
  | nil => simp [Cm]
  | cons a t ih =>
    simp only [Cm, List.foldr_cons] at *
    rcases le_total (Lval v a) (List.foldr (fun l acc => min (Lval v l) acc) 1 t) with h | h
    · right; exact ⟨a, by simp, min_eq_left h⟩
    · rw [min_eq_right h]
      rcases ih with h1 | ⟨l, hl, h2⟩
      · left; exact h1
      · right; exact ⟨l, List.mem_cons_of_mem _ hl, h2⟩

lemma Lval_nonneg {n : ℕ} {v : Fin n → ℝ} (hv : ∀ i, |v i| ≤ 1) (l : Lit n) : 0 ≤ Lval v l := by
  unfold Lval; have := abs_le.mp (hv l.var)
  rcases l.q_cases with h | h <;> rw [h] <;> linarith [this.1, this.2]

lemma Cm_nonneg {n : ℕ} {v : Fin n → ℝ} (hv : ∀ i, |v i| ≤ 1) (c : List (Lit n)) :
    0 ≤ Cm v c := by
  rcases Cm_attained v c with h | ⟨l, _, h⟩ <;> rw [h]
  · norm_num
  · exact Lval_nonneg hv l

/-- Main text: "The function is bounded, C_m ∈ [0,1]". -/
theorem Cm_mem_Icc {n : ℕ} {v : Fin n → ℝ} (hv : ∀ i, |v i| ≤ 1) (c : List (Lit n)) :
    Cm v c ∈ Set.Icc (0:ℝ) 1 := ⟨Cm_nonneg hv c, Cm_le_one v c⟩

/-- The Boolean assignment read off by thresholding, `y_n = (v_n > 0)` (code: `v > 0.0`). -/
noncomputable def assign {n : ℕ} (v : Fin n → ℝ) (i : Fin n) : Bool := decide (0 < v i)

/-- A literal is true under an assignment. -/
def Lit.holds {n : ℕ} (a : Fin n → Bool) (l : Lit n) : Prop := a l.var = l.pos

/-- **Stopping rule is sound** (main text after Eq. 1; SM Proposition III.1).
If every clause has `C_m < 1/2`, thresholding the voltages satisfies every clause.
No box assumption on `v` is needed. -/
theorem stop_sound {n m : ℕ} (F : Fin m → List (Lit n)) (v : Fin n → ℝ)
    (h : ∀ j, Cm v (F j) < 1/2) : ∀ j, ∃ l ∈ F j, l.holds (assign v) := by
  intro j
  rcases Cm_attained v (F j) with h1 | ⟨l, hl, h2⟩
  · have := h j; rw [h1] at this; norm_num at this
  · refine ⟨l, hl, ?_⟩
    have hL : Lval v l < 1/2 := h2 ▸ h j
    unfold Lval at hL
    unfold Lit.holds assign
    unfold Lit.q at hL
    cases hp : l.pos <;> simp [hp] at hL ⊢ <;> linarith

end SpinSAT
