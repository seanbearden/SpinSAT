import SpinSATProofs.Basin

/-!
# Gauge invariance of the Euler step (SM Lemma III.3, Proposition VI.3)

For a Boolean assignment `a` with signs `s_i = sgnB (a i) = ±1`, the gauge map is

  `q_{i,m} ↦ s_i q_{i,m}`,   `v_i ↦ s_i v_i`   (`x_s`, `x_l` unchanged).

SM Lemma III.3 says each `C_m` is unchanged; SM Prop. VI.3 says the flow commutes with the map,
with only a proof sketch. Here it is proved for **one step of the code's scheme**: forward Euler
with clamping, any step size, either rigidity form (`C` or `C²`), the linear `x_s` update, and
the gradient-like term written out as in the SM: `G_{i,m} = ½ q_{i,m} min` over the clause's
other literals of `(1 - q v)`, which is `q · C` of the clause with that literal taken out.
The holding literal moves with the map, and so does every `|v̇_i|`, so the adaptive step size is
the same in both runs. Gauging by a solution `a` sends `a` to the all-true assignment: this is the
"WLOG `v⁰ = +1`" of SM Thm. VII.2.

We also check SM Lemma VII.1. Its first half holds (`orthant_C_le` below, used in `Basin.lean`).
Its second half is false: `lemma_VII_1_second_half_false` gives a formula, a voltage vector with
every `C_m ≤ γ` whose sign vector is a solution with a proper index set, that lies in no solution
plane.
-/

namespace SpinSAT
open Finset

variable {n m : ℕ}

lemma sgnB_sq (b : Bool) : sgnB b * sgnB b = 1 := by unfold sgnB; split_ifs <;> norm_num

lemma sgnB_cases (b : Bool) : sgnB b = 1 ∨ sgnB b = -1 := by unfold sgnB; split_ifs <;> simp

/-- The gauged literal: same variable, polarity flipped where `a` is false. -/
def Lit.gauge (a : Fin n → Bool) (l : Lit n) : Lit n :=
  ⟨l.var, if a l.var then l.pos else !l.pos⟩

/-- Gauged voltages `v_i ↦ s_i v_i`. -/
noncomputable def gv (a : Fin n → Bool) (v : Fin n → ℝ) : Fin n → ℝ := fun i => sgnB (a i) * v i

@[simp] lemma Lit.gauge_var (a : Fin n → Bool) (l : Lit n) : (l.gauge a).var = l.var := rfl

lemma Lit.gauge_q (a : Fin n → Bool) (l : Lit n) : (l.gauge a).q = sgnB (a l.var) * l.q := by
  unfold Lit.gauge Lit.q sgnB
  cases a l.var <;> cases l.pos <;> simp

lemma Lit.gauge_gauge (a : Fin n → Bool) (l : Lit n) : (l.gauge a).gauge a = l := by
  unfold Lit.gauge; cases l with
  | mk var pos => cases h : a var <;> simp

lemma Lit.gauge_injective (a : Fin n → Bool) : Function.Injective (Lit.gauge a) := by
  intro l l' h
  have := congrArg (Lit.gauge a) h
  rwa [Lit.gauge_gauge, Lit.gauge_gauge] at this

lemma Lval_gauge (a : Fin n → Bool) (v : Fin n → ℝ) (l : Lit n) :
    Lval (gv a v) (l.gauge a) = Lval v l := by
  unfold Lval gv
  rw [Lit.gauge_q, Lit.gauge_var]
  have := sgnB_sq (a l.var)
  linear_combination (-(l.q * v l.var) / 2) * this

/-- **SM Lemma III.3**: each clause function is gauge invariant. -/
theorem Cm_gauge (a : Fin n → Bool) (v : Fin n → ℝ) (c : List (Lit n)) :
    Cm (gv a v) (c.map (Lit.gauge a)) = Cm v c := by
  induction c with
  | nil => simp [Cm]
  | cons l t ih =>
    simp only [Cm, List.map_cons, List.foldr_cons] at *
    rw [ih, Lval_gauge]

/-- Gauging by a solution sends it to the all-true assignment. -/
theorem gauge_holds (a : Fin n → Bool) (l : Lit n) :
    (l.gauge a).holds (fun _ => true) ↔ l.holds a := by
  unfold Lit.holds Lit.gauge
  cases h : a l.var <;> cases l.pos <;> simp

/-- The restricted orthant of `a` is sent to the restricted orthant of the all-true vector. -/
theorem gauge_orthant (a : Fin n → Bool) (v : Fin n → ℝ) (i : Fin n) :
    sgnB true * gv a v i = sgnB (a i) * v i := by
  simp [gv, sgnB]

/-- The gradient-like term of clause `c` on variable `i` (SM Eq. 17):
`Σ_{l ∈ c, var l = i} q_l · C(c without l)`, i.e. `½ q min` over the other literals of `1 - q v`. -/
noncomputable def Ggrad (v : Fin n → ℝ) (c : List (Lit n)) (i : Fin n) : ℝ :=
  ((c.filter (fun l => decide (l.var = i))).map (fun l => l.q * Cm v (c.erase l))).sum

theorem Ggrad_gauge (a : Fin n → Bool) (v : Fin n → ℝ) (c : List (Lit n)) (i : Fin n) :
    Ggrad (gv a v) (c.map (Lit.gauge a)) i = sgnB (a i) * Ggrad v c i := by
  unfold Ggrad
  rw [List.filter_map]
  have hp : ((fun l : Lit n => decide (l.var = i)) ∘ Lit.gauge a) =
      (fun l : Lit n => decide (l.var = i)) := by funext l; rfl
  rw [hp, List.map_map, ← List.sum_map_mul_left]
  congr 1
  apply List.map_congr_left
  intro l hl
  have hli : l.var = i := by simpa using (List.mem_filter.mp hl).2
  simp only [Function.comp]
  rw [← List.map_erase (Lit.gauge_injective a), Cm_gauge, Lit.gauge_q, hli]
  ring

/-- One forward-Euler step of the code (clamps, linear `x_s` update), at a given step size, with
the gradient-like term `Ggrad`. Returns the new `v`, `x_s`, `x_l`. -/
noncomputable def eulerStep (P : Params) (p : ℕ) (X : ℝ) (F : Fin m → List (Lit n))
    (σ : Fin m → Lit n) (dt : ℝ) (v : Fin n → ℝ) (xs xl : Fin m → ℝ) :
    (Fin n → ℝ) × (Fin m → ℝ) × (Fin m → ℝ) :=
  let f := rawV P p F σ (fun i j => Ggrad v (F j) i) v xs xl
  (fun i => clampR' (-1) 1 (v i + dt * f i),
   fun j => clampR' 0 1 (xs j + dt * rawS P F v xs j),
   fun j => clampR' 1 X (xl j + dt * rawL P F v j))

lemma rawV_gauge (P : Params) (p : ℕ) (a : Fin n → Bool) (F : Fin m → List (Lit n))
    (σ : Fin m → Lit n) (v : Fin n → ℝ) (xs xl : Fin m → ℝ) (i : Fin n) :
    rawV P p (fun j => (F j).map (Lit.gauge a)) (fun j => (σ j).gauge a)
        (fun i j => Ggrad (gv a v) ((F j).map (Lit.gauge a)) i) (gv a v) xs xl i =
      sgnB (a i) * rawV P p F σ (fun i j => Ggrad v (F j) i) v xs xl i := by
  unfold rawV
  rw [mul_sum]
  apply sum_congr rfl
  intro j _
  dsimp only
  rw [Ggrad_gauge, Cm_gauge, Lit.gauge_var]
  split_ifs with h
  · rw [Lit.gauge_q, h]; ring
  · ring

lemma clamp_neg (x : ℝ) : clampR' (-1) 1 (-x) = -clampR' (-1) 1 x := by
  unfold clampR'
  rcases le_total x (-1) with h | h
  · rw [min_eq_right (by linarith : x ≤ 1), max_eq_left h,
        min_eq_left (by linarith : (1:ℝ) ≤ -x), max_eq_right (by norm_num : (-1:ℝ) ≤ 1)]
    norm_num
  rcases le_total x 1 with h' | h'
  · rw [min_eq_right h', max_eq_right h, min_eq_right (by linarith : -x ≤ 1),
        max_eq_right (by linarith : (-1:ℝ) ≤ -x)]
  · rw [min_eq_left h', max_eq_right (by norm_num : (-1:ℝ) ≤ 1),
        min_eq_right (by linarith : -x ≤ 1), max_eq_left (by linarith : -x ≤ -1)]

lemma clamp_sgn (b : Bool) (x : ℝ) : clampR' (-1) 1 (sgnB b * x) = sgnB b * clampR' (-1) 1 x := by
  rcases sgnB_cases b with h | h <;> rw [h]
  · simp
  · simp only [neg_one_mul]; exact clamp_neg x

/-- **SM Proposition VI.3 for the code's Euler step.** Gauging the formula, the voltages and the
holding literals, one step at any `dt` gives the gauged result of the ungauged step: `v` is
mapped by `s`, `x_s` and `x_l` are equal. Every `|v̇_i|` is equal too, so the adaptive step
`dt = clamp(1/max|v̇|)` is the same in both runs, and the holding literal (the `argmin`) of the
gauged run is the gauged holding literal. Hence the two runs agree for every step. -/
theorem euler_gauge (P : Params) (p : ℕ) (X : ℝ) (a : Fin n → Bool) (F : Fin m → List (Lit n))
    (σ : Fin m → Lit n) (dt : ℝ) (v : Fin n → ℝ) (xs xl : Fin m → ℝ) :
    let F' := fun j => (F j).map (Lit.gauge a)
    let σ' := fun j => (σ j).gauge a
    let s := eulerStep P p X F σ dt v xs xl
    let s' := eulerStep P p X F' σ' dt (gv a v) xs xl
    s'.1 = gv a s.1 ∧ s'.2.1 = s.2.1 ∧ s'.2.2 = s.2.2 ∧
    (∀ i, |rawV P p F' σ' (fun i j => Ggrad (gv a v) (F' j) i) (gv a v) xs xl i| =
          |rawV P p F σ (fun i j => Ggrad v (F j) i) v xs xl i|) ∧
    (∀ j, (σ j ∈ F j ∧ Lval v (σ j) = Cm v (F j)) ↔
          (σ' j ∈ F' j ∧ Lval (gv a v) (σ' j) = Cm (gv a v) (F' j))) := by
  intro F' σ' s s'
  have hS : ∀ j, rawS P F' (gv a v) xs j = rawS P F v xs j := by
    intro j; simp only [rawS, F', Cm_gauge]
  have hL : ∀ j, rawL P F' (gv a v) j = rawL P F v j := by
    intro j; simp only [rawL, F', Cm_gauge]
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · funext i
    simp only [s, s', eulerStep, F', σ']
    rw [rawV_gauge]
    simp only [gv]
    rw [← clamp_sgn]; congr 1; ring
  · funext j; simp only [s, s', eulerStep]; rw [hS]
  · funext j; simp only [s, s', eulerStep]; rw [hL]
  · intro i
    rw [rawV_gauge, abs_mul]
    rcases sgnB_cases (a i) with h | h <;> rw [h] <;> simp
  · intro j
    simp only [F', σ', Lval_gauge, Cm_gauge]
    constructor
    · rintro ⟨h1, h2⟩; exact ⟨List.mem_map_of_mem h1, h2⟩
    · rintro ⟨h1, h2⟩
      refine ⟨?_, h2⟩
      obtain ⟨l, hl, he⟩ := List.mem_map.mp h1
      rwa [Lit.gauge_injective a he] at hl

/-! ## SM Lemma VII.1 -/

/-- The first half of SM Lemma VII.1: in the restricted orthant `J'(a, I)` of a covering set `I`
(every clause has a literal on `I` that is true under `a`), every `C_m ≤ γ`. -/
theorem orthant_C_le (γ : ℝ) (F : Fin m → List (Lit n)) (v : Fin n → ℝ) (a : Fin n → Bool)
    (I : Finset (Fin n)) (hcov : ∀ j, ∃ l ∈ F j, l.var ∈ I ∧ l.holds a)
    (hJ : ∀ i ∈ I, 1 - 2 * γ ≤ sgnB (a i) * v i) : ∀ j, Cm v (F j) ≤ γ := by
  intro j
  obtain ⟨l, hl, hlI, hla⟩ := hcov j
  refine (Cm_le v (F j) hl).trans ?_
  have := hJ _ hlI
  unfold Lval; unfold Lit.holds at hla; unfold sgnB at this; unfold Lit.q
  rw [hla] at this
  split_ifs at this ⊢ <;> linarith

/-- A Boolean assignment satisfies the formula. -/
def Sat (F : Fin m → List (Lit n)) (a : Fin n → Bool) : Prop := ∀ j, ∃ l ∈ F j, l.holds a

/-- SM Definition VI.2: `I` is an isolated index set of the solution `a` when the free set
`Iᶜ` is non-empty and all `2^|Iᶜ|` assignments that agree with `a` on `I` are solutions. -/
def Isolated (F : Fin m → List (Lit n)) (a : Fin n → Bool) (I : Finset (Fin n)) : Prop :=
  Iᶜ.Nonempty ∧ ∀ b : Fin n → Bool, (∀ i ∈ I, b i = a i) → Sat F b

/-- SM Definition VI.2: proper = isolated, with no isolated proper subset. -/
def ProperIdx (F : Fin m → List (Lit n)) (a : Fin n → Bool) (I : Finset (Fin n)) : Prop :=
  Isolated F a I ∧ ∀ J, J ⊂ I → ¬ Isolated F a J

/-- SM Definition VI.2: the solution plane `H(a, I)`: `v_i = s_i` exactly on `I`. -/
def InPlane (a : Fin n → Bool) (I : Finset (Fin n)) (v : Fin n → ℝ) : Prop :=
  ∀ i ∈ I, v i = sgnB (a i)

/-- The one-clause formula `y₁` on two variables. -/
def F1 : Fin 1 → List (Lit 2) := fun _ => [⟨0, true⟩]

/-- **SM Lemma VII.1, second half, is false.** The lemma says: if `v ∈ [-1,1]^n`, every
`C_m(v) ≤ γ`, `a = sgn(v)` is a solution and has a proper index set, then `v` lies in some solution
plane `H(a, I)`. On the formula `y₁` over `(y₁, y₂)`, take `v = (0.9, 0.3)`: `C = 0.05 ≤ γ`
(any `γ ≥ 0.05`, so for the paper's `γ = 1/4`), `a = (true, true)` is a solution, `{y₁}` is a proper
index set, and yet `v` is in no solution plane of any isolated index set of `a`, because every
isolated set contains `y₁` and `v₁ ≠ 1`. A solution plane is reached only in the limit; the
lemma's conclusion has to be weakened to the orthant, which is what the first half gives. -/
theorem lemma_VII_1_second_half_false (γ : ℝ) (hγ : 1/20 ≤ γ) :
    let v : Fin 2 → ℝ := ![9/10, 3/10]
    let a : Fin 2 → Bool := fun i => decide (0 < v i)
    (∀ i, |v i| ≤ 1) ∧ (∀ j, Cm v (F1 j) ≤ γ) ∧ Sat F1 a ∧ ProperIdx F1 a {0} ∧
    ∀ I, Isolated F1 a I → ¬ InPlane a I v := by
  intro v a
  have ha : a = fun _ => true := by
    funext i; fin_cases i <;> simp [a, v]
  have hsat : ∀ b : Fin 2 → Bool, Sat F1 b ↔ b 0 = true := by
    intro b; simp [Sat, F1, Lit.holds]
  have hiso : ∀ I : Finset (Fin 2), Isolated F1 a I → (0 : Fin 2) ∈ I := by
    intro I hI
    by_contra h0
    have := (hsat (fun i => if i = 0 then false else true)).mp
      (hI.2 _ (fun i hi => by
        have : i ≠ 0 := fun e => h0 (e ▸ hi)
        simp [this, ha]))
    simp at this
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · intro i; fin_cases i <;> simp [v, abs_le] <;> norm_num
  · intro j; simp only [F1, Cm, List.foldr_cons, List.foldr_nil, Lval, Lit.q]
    simp [v]; exact Or.inl (by linarith)
  · rw [hsat, ha]
  · refine ⟨⟨⟨1, by simp⟩, fun b hb => (hsat b).mpr (by rw [hb 0 (by simp), ha])⟩, ?_⟩
    intro J hJ hJiso
    have h0 := hiso J hJiso
    have : ({0} : Finset (Fin 2)) ⊆ J := by simpa using h0
    exact (Finset.ssubset_iff_subset_ne.mp hJ).2 (Finset.Subset.antisymm hJ.1 this)
  · intro I hI hH
    have := hH 0 (hiso I hI)
    rw [ha] at this
    simp [v, sgnB] at this
    norm_num at this

end SpinSAT
