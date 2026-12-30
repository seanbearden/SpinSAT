import SpinSATProofs.Gauge

/-!
# The basin of attraction, second half (SM Theorem VII.2): convergence, for the code's step

`Basin.lean` proved the invariance half: in a restricted solution orthant with `x_s = 0`, one
Euler step keeps `x_s = 0` and moves no isolated voltage away from its solution value.
SM's proof of the convergence half ends with "the restricted solution orthant of a solution vector
is unique given a proper index set", which does not give the conclusion. Here:

* `basin_converges`: from **any** state of the box with `x_s = 0`, `x_l ≥ 1` and every
  `C_m ≤ γ` (every restricted orthant is such a set, by `orthant_C_le`), SpinSAT's Euler step
  (clamps, linear `x_s` update, either rigidity form `C^p`, any cap) with step sizes bounded
  below by some `d > 0` keeps `x_s = 0`, every `C_m` goes to `0`, every voltage converges
  (each one monotonically, keeping its sign), and the limit has every `C_m = 0`: it lies on a
  solution face. The holding literals may change from step to step.
* `basin_plane_false`: SM's proof shows `v_i → v⁰_i` for every `i` of the **given** proper index
  set `I`. That is false: on `y₁ ∨ y₂` from `v = (0.6, 0.7)`, `I = {y₁}` is proper and the start is
  in its restricted orthant, but `v₁` stays at `0.6` for ever (the clause is held by `y₂`).
  The run converges to the plane of `I = {y₂}` instead. So the theorem holds with "some solution
  face" in place of "the plane of `I`".
-/

namespace SpinSAT
open Finset Filter Topology

variable {n m : ℕ}

/-- The sign `±1` of a real (`0` counts as `+`). -/
noncomputable def sg (x : ℝ) : ℝ := if 0 ≤ x then 1 else -1

lemma sg_cases (x : ℝ) : sg x = 1 ∨ sg x = -1 := by unfold sg; split_ifs <;> simp

lemma sg_sq (x : ℝ) : sg x * sg x = 1 := by rcases sg_cases x with h | h <;> rw [h] <;> norm_num

lemma sg_mul_self_nonneg (x : ℝ) : 0 ≤ sg x * x := by
  unfold sg; split_ifs with h
  · linarith
  · push_neg at h; linarith

/-- If `sg x · x ≤ sg x · y` then `y` has the sign of `x`. -/
lemma sg_stable {x y : ℝ} (h : sg x * x ≤ sg x * y) : sg y = sg x := by
  unfold sg at *
  by_cases hx : 0 ≤ x
  · simp only [hx, if_true, one_mul] at h ⊢
    rw [if_pos (by linarith)]
  · simp only [hx, if_false, neg_one_mul, neg_le_neg_iff] at h ⊢
    push_neg at hx
    rw [if_neg (by linarith)]

lemma clamp_pm {s : ℝ} (hs : s = 1 ∨ s = -1) (x : ℝ) :
    clampR' (-1) 1 (s * x) = s * clampR' (-1) 1 x := by
  rcases hs with h | h <;> rw [h]
  · simp
  · simp only [neg_one_mul]; exact clamp_neg x

lemma clamp_mem (x : ℝ) : |clampR' (-1) 1 x| ≤ 1 := by
  unfold clampR'; rw [abs_le]
  constructor
  · exact le_max_left _ _
  · exact max_le (by norm_num) (min_le_left _ _)

lemma q_eq_sg {v : Fin n → ℝ} {l : Lit n} {c : ℝ} (hc : c < 1/2) (h : Lval v l = c) :
    l.q = sg (v l.var) := by
  have hpos := q_mul_pos hc h
  unfold sg
  rcases l.q_cases with hq | hq <;> rw [hq] at hpos ⊢ <;> split_ifs with hv
  · rfl
  · push_neg at hv; linarith
  · linarith
  · rfl

/-- **One step.** In the box with `x_s = 0`, `x_l ≥ 1` and every `C_m ≤ γ`, one Euler step at
any `dt ≥ 0` stays in the box, keeps `x_s = 0` and `x_l ≥ 1`, moves every voltage only away from
`0` (towards the sign it has), and lowers every clause function to at most
`max(0, C - dt·b·C^p/2)`. -/
theorem basin_step (P : Params) (p : ℕ) (X : ℝ) (F : Fin m → List (Lit n)) (σ : Fin m → Lit n)
    (dt : ℝ) (hdt : 0 ≤ dt) (v : Fin n → ℝ) (xs xl : Fin m → ℝ) (hv : ∀ i, |v i| ≤ 1)
    (hxs : ∀ j, xs j = 0) (hxl : ∀ j, 1 ≤ xl j) (hC : ∀ j, Cm v (F j) ≤ P.γ)
    (hσ : ∀ j, σ j ∈ F j ∧ Lval v (σ j) = Cm v (F j)) :
    let s := eulerStep P p X F σ dt v xs xl
    (∀ i, |s.1 i| ≤ 1) ∧ (∀ i, sg (v i) * v i ≤ sg (v i) * s.1 i) ∧ (∀ j, s.2.1 j = 0) ∧
    (∀ j, 1 ≤ s.2.2 j) ∧
    (∀ j, Cm s.1 (F j) ≤ max 0 (Cm v (F j) - dt * P.b * Cm v (F j) ^ p / 2)) := by
  intro s
  have hγ := P.hγ
  have hb := P.hb
  have hζ := P.hζ
  set f := rawV P p F σ (fun i j => Ggrad v (F j) i) v xs xl with hf
  -- the holding literal of every clause is true, with the sign of its voltage
  have hq : ∀ k, (σ k).q = sg (v (σ k).var) := fun k =>
    q_eq_sg (lt_of_le_of_lt (hC k) hγ) (hσ k).2
  have hK : ∀ k, P.b ≤ P.b + P.ζ * xl k := fun k => by
    have := hxl k; nlinarith
  -- each term of `sg(v_i) · f_i`
  have hterm : ∀ i k, sg (v i) * (xl k * xs k * Ggrad v (F k) i + (P.b + P.ζ * xl k) * (1 - xs k) *
      (if (σ k).var = i then (σ k).q * Cm v (F k) ^ p else 0)) =
      if (σ k).var = i then (P.b + P.ζ * xl k) * Cm v (F k) ^ p else 0 := by
    intro i k
    rw [hxs k]
    split_ifs with h
    · rw [hq k, h]
      linear_combination ((P.b + P.ζ * xl k) * Cm v (F k) ^ p) * sg_sq (v i)
    · ring
  have hsf : ∀ i, sg (v i) * f i =
      ∑ k, if (σ k).var = i then (P.b + P.ζ * xl k) * Cm v (F k) ^ p else 0 := by
    intro i
    simp only [hf, rawV, mul_sum]
    exact sum_congr rfl (fun k _ => hterm i k)
  have hCn : ∀ k, 0 ≤ Cm v (F k) := fun k => Cm_nonneg hv _
  have hnn : ∀ i k, 0 ≤ (if (σ k).var = i then (P.b + P.ζ * xl k) * Cm v (F k) ^ p else 0) := by
    intro i k; split_ifs
    · exact mul_nonneg (by linarith [hK k]) (pow_nonneg (hCn k) p)
    · exact le_refl _
  have hsf0 : ∀ i, 0 ≤ sg (v i) * f i := fun i => by
    rw [hsf]; exact sum_nonneg (fun k _ => hnn i k)
  have hsfk : ∀ k, P.b * Cm v (F k) ^ p ≤ sg (v (σ k).var) * f (σ k).var := by
    intro k
    rw [hsf]
    refine le_trans ?_ (single_le_sum (fun k' _ => hnn (σ k).var k') (mem_univ k))
    rw [if_pos rfl]
    exact mul_le_mul_of_nonneg_right (hK k) (pow_nonneg (hCn k) p)
  -- the new voltages, multiplied by the sign of the old ones
  have hs1 : ∀ i, s.1 i = clampR' (-1) 1 (v i + dt * f i) := fun i => rfl
  have hsv : ∀ i, sg (v i) * s.1 i = clampR' (-1) 1 (sg (v i) * v i + dt * (sg (v i) * f i)) := by
    intro i
    rw [hs1, ← clamp_pm (sg_cases (v i))]; congr 1; ring
  refine ⟨fun i => by rw [hs1]; exact clamp_mem _, fun i => ?_, fun j => ?_, fun j => ?_,
    fun j => ?_⟩
  · rw [hsv]
    have h1 := abs_le.mp (hv i)
    have h2 : sg (v i) * v i ≤ 1 := by
      rcases sg_cases (v i) with h | h <;> rw [h] <;> linarith
    have h3 : 0 ≤ dt * (sg (v i) * f i) := mul_nonneg hdt (hsf0 i)
    unfold clampR'
    exact le_max_of_le_right (le_min h2 (by linarith))
  · show clampR' 0 1 (xs j + dt * rawS P F v xs j) = 0
    have : xs j + dt * rawS P F v xs j ≤ 0 := by
      unfold rawS; rw [hxs j, zero_add, zero_add]
      have h1 : 0 ≤ P.β * P.ε := (mul_pos P.hβ P.hε).le
      have h2 : Cm v (F j) - P.γ ≤ 0 := by linarith [hC j]
      exact mul_nonpos_of_nonneg_of_nonpos hdt (mul_nonpos_of_nonneg_of_nonpos h1 h2)
    unfold clampR'; rw [min_eq_right (by linarith), max_eq_left this]
  · show 1 ≤ clampR' 1 X (xl j + dt * rawL P F v j)
    exact le_max_left _ _
  · -- the holding literal of clause `j` moves towards true by at least `dt · b · C^p`
    set w := (σ j).var
    have hmem := (hσ j).1
    refine le_trans (Cm_le s.1 (F j) hmem) ?_
    have hLv : Lval v (σ j) = Cm v (F j) := (hσ j).2
    unfold Lval at hLv ⊢
    rw [hq j] at hLv ⊢
    rw [hsv w]
    have h3 := hsfk j
    set y := sg (v w) * v w + dt * (sg (v w) * f w)
    have hy : sg (v w) * v w + dt * (P.b * Cm v (F j) ^ p) ≤ y :=
      by simp only [y]; nlinarith [mul_le_mul_of_nonneg_left h3 hdt]
    have hcl : min 1 y ≤ clampR' (-1) 1 y := le_max_right _ _
    rcases le_total 1 y with h | h
    · rw [min_eq_left h] at hcl
      exact le_max_of_le_left (by linarith)
    · rw [min_eq_right h] at hcl
      exact le_max_of_le_right (by linarith)

/-- A sequence with `c_{k+1} ≤ max(0, c_k - e·c_k^p)`, `e > 0`, `c ≥ 0`, tends to `0`. -/
lemma tendsto_zero_of_step (c : ℕ → ℝ) (p : ℕ) (e : ℝ) (he : 0 < e) (h0 : ∀ k, 0 ≤ c k)
    (hs : ∀ k, c (k + 1) ≤ max 0 (c k - e * c k ^ p)) : Tendsto c atTop (𝓝 0) := by
  have hanti : Antitone c := antitone_nat_of_succ_le (fun k => by
    refine (hs k).trans (max_le (h0 k) ?_)
    have := mul_nonneg he.le (pow_nonneg (h0 k) p); linarith)
  have hbdd : BddBelow (Set.range c) := ⟨0, by rintro _ ⟨k, rfl⟩; exact h0 k⟩
  have hlim := tendsto_atTop_ciInf hanti hbdd
  suffices hL : (⨅ k, c k) = 0 by rwa [hL] at hlim
  set L := ⨅ k, c k
  have hL0 : 0 ≤ L := le_ciInf h0
  by_contra hne
  have hLpos : 0 < L := lt_of_le_of_ne hL0 (Ne.symm hne)
  have hLle : ∀ k, L ≤ c k := fun k => ciInf_le hbdd k
  set e' := e * L ^ p
  have he' : 0 < e' := mul_pos he (pow_pos hLpos p)
  have hdec : ∀ k, c (k + 1) ≤ c k - e' := by
    intro k
    have hp : e' ≤ e * c k ^ p := mul_le_mul_of_nonneg_left (pow_le_pow_left₀ hL0 (hLle k) p) he.le
    rcases le_total 0 (c k - e * c k ^ p) with h | h
    · have := hs k; rw [max_eq_right h] at this; linarith
    · have := hs k; rw [max_eq_left h] at this; linarith [hLle (k + 1)]
  have hk : ∀ k : ℕ, c k ≤ c 0 - k * e' := by
    intro k; induction k with
    | zero => simp
    | succ k ih => have := hdec k; push_cast; linarith
  obtain ⟨k, hk'⟩ := exists_nat_gt (c 0 / e')
  have : c 0 < k * e' := by rwa [div_lt_iff₀ he'] at hk'
  linarith [hk k, h0 k]

lemma Lval_continuous (l : Lit n) : Continuous (fun v : Fin n → ℝ => Lval v l) := by
  unfold Lval; fun_prop

lemma Cm_continuous (c : List (Lit n)) : Continuous (fun v : Fin n → ℝ => Cm v c) := by
  induction c with
  | nil => simp only [Cm, List.foldr_nil]; exact continuous_const
  | cons l t ih =>
    simp only [Cm, List.foldr_cons] at *
    exact (Lval_continuous l).min ih

/-- **SM Theorem VII.2, convergence, for SpinSAT's Euler step.** A run of the code's scheme
(clamps, linear `x_s` update, rigidity `C^p`, any `x_l` cap `X`, holding literals `σ k` chosen
at each step, step sizes `dt k ≥ d > 0`) that starts in the box with `x_s = 0`, `x_l ≥ 1` and
every `C_m ≤ γ` keeps `x_s = 0`, has every `C_m → 0`, and its voltages converge to a point where
every `C_m = 0`. -/
theorem basin_converges (P : Params) (p : ℕ) (X : ℝ) (F : Fin m → List (Lit n))
    (σ : ℕ → Fin m → Lit n) (dt : ℕ → ℝ) (d : ℝ) (hd : 0 < d) (hdt : ∀ k, d ≤ dt k)
    (V : ℕ → Fin n → ℝ) (XS XL : ℕ → Fin m → ℝ)
    (hstep : ∀ k, (V (k + 1), XS (k + 1), XL (k + 1)) =
      eulerStep P p X F (σ k) (dt k) (V k) (XS k) (XL k))
    (hσ : ∀ k j, σ k j ∈ F j ∧ Lval (V k) (σ k j) = Cm (V k) (F j))
    (hv0 : ∀ i, |V 0 i| ≤ 1) (hxs0 : ∀ j, XS 0 j = 0) (hxl0 : ∀ j, 1 ≤ XL 0 j)
    (hC0 : ∀ j, Cm (V 0) (F j) ≤ P.γ) :
    (∀ k j, XS k j = 0) ∧
    (∀ j, Tendsto (fun k => Cm (V k) (F j)) atTop (𝓝 0)) ∧
    ∃ vstar : Fin n → ℝ, Tendsto V atTop (𝓝 vstar) ∧ ∀ j, Cm vstar (F j) = 0 := by
  have hb := P.hb
  -- the invariant
  have inv : ∀ k, (∀ i, |V k i| ≤ 1) ∧ (∀ j, XS k j = 0) ∧ (∀ j, 1 ≤ XL k j) ∧
      (∀ j, Cm (V k) (F j) ≤ P.γ) := by
    intro k; induction k with
    | zero => exact ⟨hv0, hxs0, hxl0, hC0⟩
    | succ k ih =>
      obtain ⟨h1, h2, h3, h4⟩ := ih
      have hst := basin_step P p X F (σ k) (dt k) (hd.le.trans (hdt k)) (V k) (XS k) (XL k)
        h1 h2 h3 h4 (hσ k)
      rw [← hstep k] at hst
      obtain ⟨g1, -, g3, g4, g5⟩ := hst
      refine ⟨g1, g3, g4, fun j => (g5 j).trans (max_le (P.hδ.le.trans P.hδγ.le) ?_)⟩
      have := mul_nonneg (mul_nonneg (hd.le.trans (hdt k)) hb.le)
        (pow_nonneg (Cm_nonneg h1 (F j)) p)
      linarith [h4 j]
  have stp : ∀ k, (∀ i, sg (V k i) * V k i ≤ sg (V k i) * V (k + 1) i) ∧
      (∀ j, Cm (V (k + 1)) (F j) ≤
        max 0 (Cm (V k) (F j) - dt k * P.b * Cm (V k) (F j) ^ p / 2)) := by
    intro k
    obtain ⟨h1, h2, h3, h4⟩ := inv k
    have hst := basin_step P p X F (σ k) (dt k) (hd.le.trans (hdt k)) (V k) (XS k) (XL k)
      h1 h2 h3 h4 (hσ k)
    rw [← hstep k] at hst
    exact ⟨hst.2.1, hst.2.2.2.2⟩
  refine ⟨fun k => (inv k).2.1, ?_, ?_⟩
  · intro j
    refine tendsto_zero_of_step _ p (d * P.b / 2) (by positivity)
      (fun k => Cm_nonneg (inv k).1 _) (fun k => (stp k).2 j |>.trans ?_)
    apply max_le_max (le_refl _)
    have := mul_le_mul_of_nonneg_right (mul_le_mul_of_nonneg_right (hdt k) hb.le)
      (pow_nonneg (Cm_nonneg (inv k).1 (F j)) p)
    linarith
  · -- every voltage keeps its sign and moves monotonically away from 0
    have hsign : ∀ i k, sg (V k i) = sg (V 0 i) := by
      intro i k; induction k with
      | zero => rfl
      | succ k ih => rw [sg_stable ((stp k).1 i), ih]
    have hmono : ∀ i, Monotone (fun k => sg (V 0 i) * V k i) := fun i =>
      monotone_nat_of_le_succ (fun k => by
        have := (stp k).1 i; rw [hsign i k] at this; exact this)
    have hbdd : ∀ i, BddAbove (Set.range (fun k => sg (V 0 i) * V k i)) := fun i =>
      ⟨1, by
        rintro _ ⟨k, rfl⟩
        have := abs_le.mp ((inv k).1 i)
        rcases sg_cases (V 0 i) with h | h <;> simp only [h] <;> linarith⟩
    set vstar : Fin n → ℝ := fun i => sg (V 0 i) * ⨆ k, sg (V 0 i) * V k i
    have hV : Tendsto V atTop (𝓝 vstar) := by
      rw [tendsto_pi_nhds]
      intro i
      have h := (tendsto_atTop_ciSup (hmono i) (hbdd i)).const_mul (sg (V 0 i))
      refine h.congr (fun k => ?_)
      rw [← mul_assoc, sg_sq, one_mul]
    refine ⟨vstar, hV, fun j => ?_⟩
    have h1 := ((Cm_continuous (F j)).tendsto vstar).comp hV
    exact tendsto_nhds_unique h1 (by
      exact (show Tendsto (fun k => Cm (V k) (F j)) atTop (𝓝 0) from
        tendsto_zero_of_step _ p (d * P.b / 2) (by positivity)
          (fun k => Cm_nonneg (inv k).1 _) (fun k => (stp k).2 j |>.trans (by
            apply max_le_max (le_refl _)
            have := mul_le_mul_of_nonneg_right (mul_le_mul_of_nonneg_right (hdt k) hb.le)
              (pow_nonneg (Cm_nonneg (inv k).1 (F j)) p)
            linarith))))

/-- The restricted orthant `J'(a, I)` of a covering set lies in the region of `basin_converges`. -/
theorem orthant_converges (P : Params) (p : ℕ) (X : ℝ) (F : Fin m → List (Lit n))
    (σ : ℕ → Fin m → Lit n) (dt : ℕ → ℝ) (d : ℝ) (hd : 0 < d) (hdt : ∀ k, d ≤ dt k)
    (V : ℕ → Fin n → ℝ) (XS XL : ℕ → Fin m → ℝ)
    (hstep : ∀ k, (V (k + 1), XS (k + 1), XL (k + 1)) =
      eulerStep P p X F (σ k) (dt k) (V k) (XS k) (XL k))
    (hσ : ∀ k j, σ k j ∈ F j ∧ Lval (V k) (σ k j) = Cm (V k) (F j))
    (hv0 : ∀ i, |V 0 i| ≤ 1) (hxs0 : ∀ j, XS 0 j = 0) (hxl0 : ∀ j, 1 ≤ XL 0 j)
    (a : Fin n → Bool) (I : Finset (Fin n)) (hcov : ∀ j, ∃ l ∈ F j, l.var ∈ I ∧ l.holds a)
    (hJ : ∀ i ∈ I, 1 - 2 * P.γ ≤ sgnB (a i) * V 0 i) :
    ∃ vstar : Fin n → ℝ, Tendsto V atTop (𝓝 vstar) ∧ ∀ j, Cm vstar (F j) = 0 :=
  (basin_converges P p X F σ dt d hd hdt V XS XL hstep hσ hv0 hxs0 hxl0
    (orthant_C_le P.γ F (V 0) a I hcov hJ)).2.2

/-- The formula `y₁ ∨ y₂`. -/
def F2 : Fin 1 → List (Lit 2) := fun _ => [⟨0, true⟩, ⟨1, true⟩]

/-- **SM's proof of Thm. VII.2 claims too much.** On `y₁ ∨ y₂`, start at `v = (0.6, 0.7)` with
`x_s = 0`, any `x_l ≥ 1` (paper's `γ = 1/4`, any `γ ≥ 1/5`). `I = {y₁}` is a proper index set of
the solution `(true, true)` and the start is in its restricted orthant (`0.6 ≥ 1 - 2γ`). Yet on
every run of the code's step, with any step sizes and any choice of holding literal at ties,
`v₁ = 0.6` for ever: `v` never approaches the solution plane `H(a, {y₁})`, which needs `v₁ = 1`. -/
theorem basin_plane_false (P : Params) (p : ℕ) (X : ℝ) (hγ : 1/5 ≤ P.γ)
    (σ : ℕ → Fin 1 → Lit 2) (dt : ℕ → ℝ) (hdt : ∀ k, 0 ≤ dt k)
    (V : ℕ → Fin 2 → ℝ) (XS XL : ℕ → Fin 1 → ℝ)
    (hstep : ∀ k, (V (k + 1), XS (k + 1), XL (k + 1)) =
      eulerStep P p X F2 (σ k) (dt k) (V k) (XS k) (XL k))
    (hσ : ∀ k j, σ k j ∈ F2 j ∧ Lval (V k) (σ k j) = Cm (V k) (F2 j))
    (hv0 : V 0 = ![3/5, 7/10]) (hxs0 : ∀ j, XS 0 j = 0) (hxl0 : ∀ j, 1 ≤ XL 0 j) :
    ProperIdx F2 (fun _ => true) {0} ∧
    (∀ i ∈ ({0} : Finset (Fin 2)), 1 - 2 * P.γ ≤ sgnB true * V 0 i) ∧
    ∀ k, V k 0 = 3/5 := by
  have hsat : ∀ b : Fin 2 → Bool, Sat F2 b ↔ (b 0 = true ∨ b 1 = true) := by
    intro b; simp [Sat, F2, Lit.holds]
  -- the invariant: v₁ = 0.6, v₂ ≥ 0.7, box, x_s = 0, x_l ≥ 1, C ≤ γ
  have inv : ∀ k, V k 0 = 3/5 ∧ 7/10 ≤ V k 1 ∧ (∀ i, |V k i| ≤ 1) ∧ (∀ j, XS k j = 0) ∧
      (∀ j, 1 ≤ XL k j) := by
    intro k; induction k with
    | zero =>
      refine ⟨by simp [hv0], by simp [hv0], ?_, hxs0, hxl0⟩
      intro i; fin_cases i <;> simp [hv0, abs_le] <;> norm_num
    | succ k ih =>
      obtain ⟨e0, e1, h1, h2, h3⟩ := ih
      have hL0 : Lval (V k) ⟨0, true⟩ = 1/5 := by simp [Lval, Lit.q, e0]; norm_num
      have hL1 : Lval (V k) ⟨1, true⟩ ≤ 3/20 := by simp [Lval, Lit.q]; linarith
      have hCk : Cm (V k) (F2 0) = min (1/5) (min (Lval (V k) ⟨1, true⟩) 1) := by
        simp [Cm, F2, hL0]
      have hCle : Cm (V k) (F2 0) ≤ 3/20 := by
        rw [hCk]; exact (min_le_right _ _).trans ((min_le_left _ _).trans hL1)
      have h4 : ∀ j, Cm (V k) (F2 j) ≤ P.γ := fun j => by
        fin_cases j; exact hCle.trans (by linarith)
      -- the holding literal is y₂
      have hvar : (σ k 0).var = 1 := by
        obtain ⟨hm, hl⟩ := hσ k 0
        simp only [F2, List.mem_cons, List.not_mem_nil, or_false] at hm
        rcases hm with h | h
        · rw [h, hL0] at hl; linarith
        · rw [h]
      have hst := basin_step P p X F2 (σ k) (dt k) (hdt k) (V k) (XS k) (XL k) h1 h2 h3 h4 (hσ k)
      rw [← hstep k] at hst
      obtain ⟨g1, g2, g3, g4, -⟩ := hst
      have hV0 : V (k + 1) 0 = 3/5 := by
        have := congrArg (fun s => s.1 0) (hstep k)
        simp only [eulerStep, rawV, Fin.sum_univ_one, hvar, h2] at this
        rw [this, e0]
        simp [clampR']; norm_num
      have hV1 : 7/10 ≤ V (k + 1) 1 := by
        have := g2 1
        have hs : sg (V k 1) = 1 := by unfold sg; rw [if_pos (by linarith)]
        rw [hs] at this; linarith
      exact ⟨hV0, hV1, g1, g3, g4⟩
  refine ⟨⟨⟨⟨1, by simp⟩, fun b hb => (hsat b).mpr (Or.inl (hb 0 (by simp)))⟩, ?_⟩, ?_,
    fun k => (inv k).1⟩
  · intro J hJ hJiso
    have hJe : J = ∅ := by
      have := Finset.ssubset_singleton_iff.mp hJ; exact this
    rw [hJe] at hJiso
    have := (hsat (fun _ => false)).mp (hJiso.2 _ (by simp))
    simp at this
  · intro i hi
    rw [Finset.mem_singleton] at hi
    subst hi
    simp [hv0, sgnB]; linarith

end SpinSAT
