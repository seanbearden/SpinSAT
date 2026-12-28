import SpinSATProofs.Basin

/-!
# No trap on pure formulas, for SpinSAT's Euler step

A formula is *pure* when every variable appears with one polarity only: there are signs
`s i = ±1` with `q_l = s (var l)` for every literal. On such a formula every term of the
voltage field pushes `v_i` towards `s_i`: the gradient-like term `x_l x_s q_l G` with `G ≥ 0`, and
the rigidity term `(1 + ζ x_l)(1 - x_s) q C²` of the clause's holding literal. So the potential
`Φ = Σ_i s_i v_i` never decreases under the code's step `v ← clamp(v + dt·v̇, -1, 1)`.

While some clause is violated (`C ≥ 1/2`), its holding literal's variable gets a push of at least
`x_s/4 + (1 - x_s)/4 = 1/4` and sits on the wrong side (`s_i v_i ≤ 0`), so `Φ` rises by at least
`min(dt/4, 1)` in that step. Since `Φ ∈ [-n, n]`, the unsolved steps have
`Σ min(dt/4, 1) ≤ 2n`: with the code's floor `dt ≥ 2^-7` a pure formula is solved within
`1024 n` unsolved steps, from **any** start and for **any** memory dynamics (`x_s ∈ [0,1]`,
`x_l ≥ 1`, any `ζ ≥ 0`), with the code's rigidity `C²` and bare hold `1`.

The gradient-like weight `g j l` is left free apart from `g j l ≥ C_j / 2`, which the real one
satisfies: `G = ½ min_{b ≠ l} L_b ≥ ½ min_b L_b = ½ C`.

Pure formulas are trivially satisfiable; the point is that the *dynamics* provably finds the
solution, with an explicit bound, for every orbit. For general satisfiable formulas the same
potential `Σ a_i v_i` (`a` a solution) is not monotone, because literals false under `a` push the
other way.
-/

namespace SpinSAT
open Finset

variable {n m : ℕ}

/-- The code's voltage field (`p = 2`, bare hold `1`), with gradient-like weights `g`. -/
noncomputable def vfield (ζ : ℝ) (F : Fin m → List (Lit n)) (σ : Fin m → Lit n)
    (g : Fin m → Lit n → ℝ) (v : Fin n → ℝ) (xs xl : Fin m → ℝ) (i : Fin n) : ℝ :=
  ∑ j, (((F j).map fun l => if l.var = i then xl j * xs j * l.q * g j l else 0).sum +
    (1 + ζ * xl j) * (1 - xs j) * (if (σ j).var = i then (σ j).q * Cm v (F j) ^ 2 else 0))

lemma list_mul_sum (L : List (Lit n)) (c : ℝ) (f : Lit n → ℝ) :
    c * (L.map f).sum = (L.map fun l => c * f l).sum := by
  induction L with
  | nil => simp
  | cons a t ih => simp [mul_add, ih]

/-- The pure-formula hypotheses at one state. -/
structure PureState (ζ : ℝ) (F : Fin m → List (Lit n)) (s : Fin n → ℝ) (σ : Fin m → Lit n)
    (g : Fin m → Lit n → ℝ) (v : Fin n → ℝ) (xs xl : Fin m → ℝ) : Prop where
  hs : ∀ i, s i * s i = 1
  pure : ∀ j, ∀ l ∈ F j, l.q = s l.var
  hσ : ∀ j, σ j ∈ F j ∧ Lval v (σ j) = Cm v (F j)
  hg : ∀ j, ∀ l ∈ F j, Cm v (F j) / 2 ≤ g j l
  hv : ∀ i, |v i| ≤ 1
  hxs : ∀ j, 0 ≤ xs j ∧ xs j ≤ 1
  hxl : ∀ j, 1 ≤ xl j
  hζ : 0 ≤ ζ

section
variable {ζ : ℝ} {F : Fin m → List (Lit n)} {s : Fin n → ℝ} {σ : Fin m → Lit n}
  {g : Fin m → Lit n → ℝ} {v : Fin n → ℝ} {xs xl : Fin m → ℝ}

/-- Each clause's contribution to `v̇_i`, times `s_i`, is nonnegative. -/
lemma term_nonneg (P : PureState ζ F s σ g v xs xl) (i : Fin n) (j : Fin m) :
    0 ≤ s i * (((F j).map fun l => if l.var = i then xl j * xs j * l.q * g j l else 0).sum +
      (1 + ζ * xl j) * (1 - xs j) * (if (σ j).var = i then (σ j).q * Cm v (F j) ^ 2 else 0)) := by
  have hC := Cm_nonneg P.hv (F j)
  rw [mul_add]
  apply add_nonneg
  · rw [list_mul_sum]
    apply List.sum_nonneg
    intro x hx
    obtain ⟨l, hl, rfl⟩ := List.mem_map.mp hx
    split_ifs with h
    · have hq : s i * l.q = 1 := by rw [P.pure j l hl, h, P.hs]
      have h1 := P.hg j l hl
      have := P.hxl j; have := (P.hxs j).1
      have : s i * (xl j * xs j * l.q * g j l) = xl j * xs j * g j l := by
        rw [show s i * (xl j * xs j * l.q * g j l) = (s i * l.q) * (xl j * xs j * g j l) by ring,
          hq, one_mul]
      rw [this]; apply mul_nonneg (mul_nonneg (by linarith) (by linarith)); linarith
    · simp
  · split_ifs with h
    · have hq : s i * (σ j).q = 1 := by rw [P.pure j _ (P.hσ j).1, h, P.hs]
      have := P.hxl j; have := (P.hxs j).2
      have e : s i * ((1 + ζ * xl j) * (1 - xs j) * ((σ j).q * Cm v (F j) ^ 2)) =
          (s i * (σ j).q) * ((1 + ζ * xl j) * (1 - xs j) * Cm v (F j) ^ 2) := by ring
      rw [e, hq, one_mul]
      apply mul_nonneg (mul_nonneg (by nlinarith [P.hζ]) (by linarith)) (sq_nonneg _)
    · simp

/-- Every push on `v_i` points towards `s_i`. -/
theorem push_sign (P : PureState ζ F s σ g v xs xl) (i : Fin n) :
    0 ≤ s i * vfield ζ F σ g v xs xl i := by
  unfold vfield; rw [mul_sum]; exact sum_nonneg fun j _ => term_nonneg P i j

/-- A violated clause pushes its holding literal's variable by at least `1/4`. -/
theorem push_violated (P : PureState ζ F s σ g v xs xl) (j0 : Fin m)
    (hviol : 1/2 ≤ Cm v (F j0)) :
    1/4 ≤ s (σ j0).var * vfield ζ F σ g v xs xl (σ j0).var := by
  set i := (σ j0).var with hi
  unfold vfield; rw [mul_sum]
  refine le_trans ?_ (single_le_sum (fun j _ => term_nonneg P i j) (mem_univ j0))
  have hσm := (P.hσ j0).1
  have hq : s i * (σ j0).q = 1 := by rw [P.pure j0 _ hσm, ← hi, P.hs]
  have hxl := P.hxl j0; have hxs := P.hxs j0
  have hg := P.hg j0 _ hσm
  -- gradient part: at least the holding literal's own term
  have hgrad : xs j0 / 4 ≤ s i * (((F j0).map fun l => if l.var = i then
      xl j0 * xs j0 * l.q * g j0 l else 0).sum) := by
    rw [list_mul_sum]
    have hall : ∀ x ∈ ((F j0).map fun l => s i * (if l.var = i then
        xl j0 * xs j0 * l.q * g j0 l else 0)), 0 ≤ x := by
      intro x hx
      obtain ⟨l, hl, rfl⟩ := List.mem_map.mp hx
      split_ifs with h
      · have hq' : s i * l.q = 1 := by rw [P.pure j0 l hl, h, P.hs]
        have h1 := P.hg j0 l hl
        have hC := Cm_nonneg P.hv (F j0)
        rw [show s i * (xl j0 * xs j0 * l.q * g j0 l) = (s i * l.q) * (xl j0 * xs j0 * g j0 l)
          by ring, hq', one_mul]
        apply mul_nonneg (mul_nonneg (by linarith) hxs.1); linarith
      · simp
    have hmem : s i * (if (σ j0).var = i then xl j0 * xs j0 * (σ j0).q * g j0 (σ j0) else 0) ∈
        ((F j0).map fun l => s i * (if l.var = i then xl j0 * xs j0 * l.q * g j0 l else 0)) :=
      List.mem_map.mpr ⟨σ j0, hσm, rfl⟩
    refine le_trans ?_ (List.single_le_sum hall _ hmem)
    rw [if_pos hi.symm, show s i * (xl j0 * xs j0 * (σ j0).q * g j0 (σ j0)) =
      (s i * (σ j0).q) * (xl j0 * xs j0 * g j0 (σ j0)) by ring, hq, one_mul]
    have h4 : 1/4 ≤ g j0 (σ j0) := by linarith
    have h5 : xs j0 / 4 ≤ xs j0 * g j0 (σ j0) := by nlinarith [hxs.1]
    have h6 : 0 ≤ (xl j0 - 1) * xs j0 * g j0 (σ j0) :=
      mul_nonneg (mul_nonneg (by linarith) hxs.1) (by linarith)
    nlinarith
  have hrig : (1 - xs j0) / 4 ≤ s i * ((1 + ζ * xl j0) * (1 - xs j0) *
      (if (σ j0).var = i then (σ j0).q * Cm v (F j0) ^ 2 else 0)) := by
    rw [if_pos hi.symm, show s i * ((1 + ζ * xl j0) * (1 - xs j0) * ((σ j0).q * Cm v (F j0) ^ 2))
      = (s i * (σ j0).q) * ((1 + ζ * xl j0) * (1 - xs j0) * Cm v (F j0) ^ 2) by ring, hq, one_mul]
    have h1 : 1 ≤ 1 + ζ * xl j0 := by nlinarith [P.hζ]
    have h2 : 1/4 ≤ Cm v (F j0) ^ 2 := by nlinarith
    have h3 : 0 ≤ 1 - xs j0 := by linarith [hxs.2]
    have : 1/4 ≤ (1 + ζ * xl j0) * Cm v (F j0) ^ 2 := by nlinarith
    nlinarith
  rw [mul_add]; linarith

end

/-- One clamped Euler step never moves `v_i` away from `s_i`. -/
lemma step_mono {s vi f dt : ℝ} (hs : s * s = 1) (hv : |vi| ≤ 1) (hf : 0 ≤ s * f)
    (hdt : 0 ≤ dt) : s * vi ≤ s * clampR' (-1) 1 (vi + dt * f) := by
  have hs' : s = 1 ∨ s = -1 := by
    have : (s - 1) * (s + 1) = 0 := by ring_nf; linarith
    rcases mul_eq_zero.mp this with h | h
    · left; linarith
    · right; linarith
  have hv' := abs_le.mp hv
  unfold clampR'
  rcases hs' with rfl | rfl
  · have : 0 ≤ dt * f := mul_nonneg hdt (by linarith)
    simp only [one_mul]
    rcases le_total 1 (vi + dt * f) with h | h
    · rw [min_eq_left h, max_eq_right (by norm_num)]; linarith [hv'.2]
    · rw [min_eq_right h, max_eq_right (show (-1:ℝ) ≤ vi + dt * f by linarith [hv'.1])]; linarith
  · have : dt * f ≤ 0 := by nlinarith
    rcases le_total (-1) (vi + dt * f) with h | h
    · rw [min_eq_right (show vi + dt * f ≤ 1 by linarith [hv'.2]), max_eq_right h]; linarith
    · rw [min_eq_right (show vi + dt * f ≤ 1 by linarith [hv'.2]), max_eq_left h]; linarith [hv'.1]

/-- On the wrong side (`s v ≤ 0`) with a push of at least `1/4`, one step gains `min(dt/4, 1)`. -/
lemma step_gain {s vi f dt : ℝ} (hs : s * s = 1) (hv : |vi| ≤ 1) (hf : 1/4 ≤ s * f)
    (hdt : 0 ≤ dt) (hwrong : s * vi ≤ 0) :
    s * vi + min (dt / 4) 1 ≤ s * clampR' (-1) 1 (vi + dt * f) := by
  have hs' : s = 1 ∨ s = -1 := by
    have : (s - 1) * (s + 1) = 0 := by ring_nf; linarith
    rcases mul_eq_zero.mp this with h | h
    · left; linarith
    · right; linarith
  have hv' := abs_le.mp hv
  unfold clampR'
  rcases hs' with rfl | rfl
  · simp only [one_mul] at *
    have : dt / 4 ≤ dt * f := by nlinarith
    rcases le_total 1 (vi + dt * f) with h | h
    · rw [min_eq_left h, max_eq_right (by norm_num)]
      have := min_le_right (dt / 4) 1; linarith
    · rw [min_eq_right h, max_eq_right (show (-1:ℝ) ≤ vi + dt * f by linarith [hv'.1])]
      have := min_le_left (dt / 4) (1:ℝ); linarith
  · have hf' : f ≤ -1/4 := by linarith
    have : dt * f ≤ -(dt / 4) := by nlinarith
    rcases le_total (-1) (vi + dt * f) with h | h
    · rw [min_eq_right (show vi + dt * f ≤ 1 by linarith [hv'.2]), max_eq_right h]
      have := min_le_left (dt / 4) (1:ℝ); linarith
    · rw [min_eq_right (show vi + dt * f ≤ 1 by linarith [hv'.2]), max_eq_left h]
      have := min_le_right (dt / 4) (1:ℝ); linarith

/-- **No trap on a pure formula.** Along SpinSAT's Euler iteration (any step sizes, any memory
values in the box, any gradient-like weights with `g ≥ C/2`), the unsolved steps satisfy
`Σ min(dt_k/4, 1) ≤ 2n`. -/
theorem pure_no_trap (ζ : ℝ) (F : Fin m → List (Lit n)) (s : Fin n → ℝ)
    (σ : ℕ → Fin m → Lit n) (g : ℕ → Fin m → Lit n → ℝ)
    (v : ℕ → Fin n → ℝ) (xs xl : ℕ → Fin m → ℝ) (dt : ℕ → ℝ)
    (hP : ∀ k, PureState ζ F s (σ k) (g k) (v k) (xs k) (xl k))
    (hdt : ∀ k, 0 ≤ dt k)
    (hstep : ∀ k i, v (k+1) i =
      clampR' (-1) 1 (v k i + dt k * vfield ζ F (σ k) (g k) (v k) (xs k) (xl k) i))
    (N : ℕ) :
    ∑ k ∈ range N, (if ∃ j, 1/2 ≤ Cm (v k) (F j) then min (dt k / 4) 1 else 0) ≤ 2 * n := by
  set Φ : ℕ → ℝ := fun k => ∑ i, s i * v k i with hΦ
  have hstepΦ : ∀ k, Φ k + (if ∃ j, 1/2 ≤ Cm (v k) (F j) then min (dt k / 4) 1 else 0)
      ≤ Φ (k+1) := by
    intro k
    have P := hP k
    have mono : ∀ i, s i * v k i ≤ s i * v (k+1) i := fun i => by
      rw [hstep]; exact step_mono (P.hs i) (P.hv i) (push_sign P i) (hdt k)
    split_ifs with h
    · obtain ⟨j0, hj0⟩ := h
      set i0 := (σ k j0).var
      have hwrong : s i0 * v k i0 ≤ 0 := by
        have hL : 1/2 ≤ Lval (v k) (σ k j0) := by rw [(P.hσ j0).2]; exact hj0
        have hq : (σ k j0).q = s i0 := P.pure j0 _ (P.hσ j0).1
        unfold Lval at hL; rw [hq] at hL; linarith
      have gain : s i0 * v k i0 + min (dt k / 4) 1 ≤ s i0 * v (k+1) i0 := by
        rw [hstep]; exact step_gain (P.hs i0) (P.hv i0) (push_violated P j0 hj0) (hdt k) hwrong
      simp only [hΦ]
      rw [← add_sum_erase _ _ (mem_univ i0), ← add_sum_erase _ _ (mem_univ i0)]
      have := sum_le_sum fun i (_ : i ∈ univ.erase i0) => mono i
      linarith
    · simp only [hΦ, add_zero]; exact sum_le_sum fun i _ => mono i
  have hbound : ∀ k, |Φ k| ≤ n := by
    intro k
    simp only [hΦ]
    refine (abs_sum_le_sum_abs _ _).trans ?_
    have : ∀ i, |s i * v k i| ≤ 1 := fun i => by
      rw [abs_mul]
      have h1 : |s i| = 1 := by
        have := (hP k).hs i
        have h2 : |s i| * |s i| = 1 := by rw [← abs_mul, this, abs_one]
        nlinarith [abs_nonneg (s i)]
      rw [h1, one_mul]; exact (hP k).hv i
    calc ∑ i, |s i * v k i| ≤ ∑ _i : Fin n, (1:ℝ) := sum_le_sum fun i _ => this i
      _ = n := by simp
  have tele : ∀ N, Φ 0 + ∑ k ∈ range N,
      (if ∃ j, 1/2 ≤ Cm (v k) (F j) then min (dt k / 4) 1 else 0) ≤ Φ N := by
    intro N
    induction N with
    | zero => simp
    | succ N ih => rw [sum_range_succ]; linarith [hstepΦ N]
  have h0 := abs_le.mp (hbound 0); have hN := abs_le.mp (hbound N)
  linarith [tele N]

/-- With the code's step floor `dt ≥ dt_min ∈ (0, 4]` (SpinSAT: `2^-7`), a pure formula has at
most `8n / dt_min` unsolved steps (`1024 n` at `2^-7`), on every run. -/
theorem pure_unsolved_steps (ζ : ℝ) (F : Fin m → List (Lit n)) (s : Fin n → ℝ)
    (σ : ℕ → Fin m → Lit n) (g : ℕ → Fin m → Lit n → ℝ)
    (v : ℕ → Fin n → ℝ) (xs xl : ℕ → Fin m → ℝ) (dt : ℕ → ℝ) (dtmin : ℝ)
    (hP : ∀ k, PureState ζ F s (σ k) (g k) (v k) (xs k) (xl k))
    (hmin : 0 < dtmin) (hmin4 : dtmin ≤ 4) (hdt : ∀ k, dtmin ≤ dt k)
    (hstep : ∀ k i, v (k+1) i =
      clampR' (-1) 1 (v k i + dt k * vfield ζ F (σ k) (g k) (v k) (xs k) (xl k) i))
    (N : ℕ) :
    ((range N).filter fun k => ∃ j, 1/2 ≤ Cm (v k) (F j)).card * (dtmin / 4) ≤ 2 * n := by
  have h := pure_no_trap ζ F s σ g v xs xl dt hP (fun k => hmin.le.trans (hdt k)) hstep N
  rw [← sum_filter] at h
  refine le_trans ?_ h
  rw [card_eq_sum_ones, Nat.cast_sum, sum_mul]
  refine sum_le_sum fun k _ => ?_
  simp only [Nat.cast_one, one_mul]
  exact le_min (by linarith [hdt k]) (by linarith)

end SpinSAT
