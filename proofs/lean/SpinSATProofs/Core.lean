import SpinSATProofs.Unsolved
import SpinSATProofs.Basic

/-!
# Unsatisfiable cores force memory to grow without bound

`Σ_m C_m(v)` is a sum of minima of affine functions of `v`, hence concave, so on the box
`[-1,1]^n` its minimum is attained at a vertex. At a vertex `C_m` is 1 for a clause whose literals
are all false and 0 otherwise. So:

* `sum_Cm_ge_of_vertices`: if every Boolean assignment (vertex) leaves at least `K` clauses of a set
  `s` with all literals false, then `Σ_{m∈s} C_m(v) ≥ K` at every point of the box, not only at
  vertices. For an unsatisfiable set, `K ≥ 1` (twice the `1/2` that the stop rule gives).
* `euler_core_growth`: any trajectory in the box (whatever moves the voltages) with SpinSAT's
  `x_l` step gains total memory on `s` at rate at least `α (K - |s| δ)`.
* `core_memory_unbounded`: so if a formula contains a clause set `s` that no assignment satisfies
  with fewer than `K` violations and `|s| δ < K`, the memory of `s` grows at least linearly in
  time, on every run: no bounded orbit, no periodic orbit below the cap, and the cap `X` is reached
  within time `|s| (X - 1) / (α (K - |s| δ))`. With `δ = 1/20` and `K = 1`: any formula containing
  an unsatisfiable set of fewer than 20 clauses.
-/

namespace SpinSAT

/-- A point of the box is a vertex if every coordinate is `±1`. -/
def IsVertex {n : ℕ} (u : Fin n → ℝ) : Prop := ∀ i, u i = 1 ∨ u i = -1

lemma Lval_update {n : ℕ} (v : Fin n → ℝ) (i : Fin n) (lam : ℝ) (l : Lit n)
    (hvi : v i = lam * (-1) + (1 - lam) * 1) :
    Lval v l = lam * Lval (Function.update v i (-1)) l
      + (1 - lam) * Lval (Function.update v i 1) l := by
  unfold Lval
  by_cases h : l.var = i
  · subst h; simp only [Function.update_self]; rw [hvi]; ring
  · simp only [Function.update_of_ne h]; ring

/-- `C_m` is concave along each coordinate. -/
lemma Cm_concave_coord {n : ℕ} (v : Fin n → ℝ) (i : Fin n) {lam : ℝ} (h0 : 0 ≤ lam)
    (h1 : lam ≤ 1) (hvi : v i = lam * (-1) + (1 - lam) * 1) (c : List (Lit n)) :
    lam * Cm (Function.update v i (-1)) c + (1 - lam) * Cm (Function.update v i 1) c
      ≤ Cm v c := by
  induction c with
  | nil => simp [Cm]
  | cons a t ih =>
    simp only [Cm, List.foldr_cons] at *
    rw [Lval_update v i lam a hvi]
    set A := Lval (Function.update v i (-1)) a
    set B := Lval (Function.update v i 1) a
    set P := List.foldr (fun l acc => min (Lval (Function.update v i (-1)) l) acc) 1 t
    set Q := List.foldr (fun l acc => min (Lval (Function.update v i 1) l) acc) 1 t
    set R := List.foldr (fun l acc => min (Lval v l) acc) 1 t
    have hl1 : 0 ≤ 1 - lam := by linarith
    refine le_min ?_ ?_
    · nlinarith [min_le_left A P, min_le_left B Q, mul_le_mul_of_nonneg_left (min_le_left A P) h0,
        mul_le_mul_of_nonneg_left (min_le_left B Q) hl1]
    · nlinarith [mul_le_mul_of_nonneg_left (min_le_right A P) h0,
        mul_le_mul_of_nonneg_left (min_le_right B Q) hl1]

/-- The sum over a clause set is concave along each coordinate: it is at least the smaller of its
values with that coordinate set to `-1` or `+1`. -/
lemma sum_Cm_ge_min_update {n : ℕ} {ι : Type*} (s : Finset ι) (c : ι → List (Lit n))
    (v : Fin n → ℝ) (i : Fin n) (hvi : |v i| ≤ 1) :
    min (∑ m ∈ s, Cm (Function.update v i (-1)) (c m)) (∑ m ∈ s, Cm (Function.update v i 1) (c m))
      ≤ ∑ m ∈ s, Cm v (c m) := by
  set lam := (1 - v i) / 2
  have h0 : 0 ≤ lam := by have := (abs_le.mp hvi).2; simp only [lam]; linarith
  have h1 : lam ≤ 1 := by have := (abs_le.mp hvi).1; simp only [lam]; linarith
  have hv : v i = lam * (-1) + (1 - lam) * 1 := by simp only [lam]; ring
  have key : lam * ∑ m ∈ s, Cm (Function.update v i (-1)) (c m)
      + (1 - lam) * ∑ m ∈ s, Cm (Function.update v i 1) (c m) ≤ ∑ m ∈ s, Cm v (c m) := by
    rw [Finset.mul_sum, Finset.mul_sum, ← Finset.sum_add_distrib]
    exact Finset.sum_le_sum fun m _ => Cm_concave_coord v i h0 h1 hv (c m)
  have hl1 : 0 ≤ 1 - lam := by linarith
  nlinarith [mul_le_mul_of_nonneg_left (min_le_left (∑ m ∈ s, Cm (Function.update v i (-1)) (c m))
      (∑ m ∈ s, Cm (Function.update v i 1) (c m))) h0,
    mul_le_mul_of_nonneg_left (min_le_right (∑ m ∈ s, Cm (Function.update v i (-1)) (c m))
      (∑ m ∈ s, Cm (Function.update v i 1) (c m))) hl1]

/-- **Minimum at a vertex.** If `Σ_{m∈s} C_m ≥ K` at every vertex, then at every point of the box. -/
theorem sum_Cm_ge_of_vertices {n : ℕ} {ι : Type*} (s : Finset ι) (c : ι → List (Lit n)) (K : ℝ)
    (hK : ∀ u, IsVertex u → K ≤ ∑ m ∈ s, Cm u (c m)) (v : Fin n → ℝ) (hv : ∀ i, |v i| ≤ 1) :
    K ≤ ∑ m ∈ s, Cm v (c m) := by
  -- induction on the set of coordinates that are not yet ±1
  suffices H : ∀ S : Finset (Fin n), ∀ w : Fin n → ℝ, (∀ i, |w i| ≤ 1) →
      (∀ i, i ∉ S → w i = 1 ∨ w i = -1) → K ≤ ∑ m ∈ s, Cm w (c m) from
    H Finset.univ v hv (fun i hi => absurd (Finset.mem_univ i) hi)
  intro S
  induction S using Finset.induction_on with
  | empty => intro w _ hw; exact hK w fun i => hw i (Finset.notMem_empty i)
  | insert i S hiS ih =>
    intro w hwb hw
    have hb : ∀ x : ℝ, |x| ≤ 1 → ∀ j, |Function.update w i x j| ≤ 1 := by
      intro x hx j
      by_cases h : j = i
      · subst h; simpa using hx
      · rw [Function.update_of_ne h]; exact hwb j
    have hv' : ∀ x : ℝ, (x = 1 ∨ x = -1) → ∀ j, j ∉ S → Function.update w i x j = 1 ∨
        Function.update w i x j = -1 := by
      intro x hx j hj
      by_cases h : j = i
      · subst h; simpa using hx
      · rw [Function.update_of_ne h]; exact hw j (by simp [h, hj])
    have hm := ih (Function.update w i (-1)) (hb _ (by norm_num)) (hv' _ (Or.inr rfl))
    have hp := ih (Function.update w i 1) (hb _ (by norm_num)) (hv' _ (Or.inl rfl))
    exact (le_min hm hp).trans (sum_Cm_ge_min_update s c w i (hwb i))

/-- At a vertex, `C_m = 1` for a clause whose literals all have `Lval = 1` (all false). -/
lemma Cm_eq_one_of_all_false {n : ℕ} (u : Fin n → ℝ) (c : List (Lit n))
    (h : ∀ l ∈ c, Lval u l = 1) : Cm u c = 1 := by
  induction c with
  | nil => simp [Cm]
  | cons a t ih =>
    simp only [Cm, List.foldr_cons] at *
    rw [h a (by simp), ih fun l hl => h l (by simp [hl])]; simp

/-- **Unsatisfiable sets.** If every vertex leaves at least `K` clauses of `s` with all literals
false, then `Σ_{m∈s} C_m(v) ≥ K` on the whole box. -/
theorem sum_Cm_ge_of_violations {n : ℕ} {ι : Type*} (s : Finset ι) (c : ι → List (Lit n)) (K : ℕ)
    (hK : ∀ u, IsVertex u → K ≤ (s.filter fun m => ∀ l ∈ c m, Lval u l = 1).card)
    (v : Fin n → ℝ) (hv : ∀ i, |v i| ≤ 1) :
    (K : ℝ) ≤ ∑ m ∈ s, Cm v (c m) := by
  refine sum_Cm_ge_of_vertices s c K (fun u hu => ?_) v hv
  have hub : ∀ i, |u i| ≤ 1 := fun i => by rcases hu i with h | h <;> rw [h] <;> norm_num
  calc (K : ℝ) ≤ (s.filter fun m => ∀ l ∈ c m, Lval u l = 1).card := by exact_mod_cast hK u hu
    _ = ∑ m ∈ s.filter (fun m => ∀ l ∈ c m, Lval u l = 1), Cm u (c m) := by
        rw [Finset.sum_congr rfl fun m hm => Cm_eq_one_of_all_false u (c m)
          (Finset.mem_filter.mp hm).2]; simp
    _ ≤ ∑ m ∈ s, Cm u (c m) :=
        Finset.sum_le_sum_of_subset_of_nonneg (Finset.filter_subset _ _)
          fun m _ _ => Cm_nonneg hub (c m)

/-- **Core growth (Euler).** Any trajectory `v_k` in the box, with SpinSAT's `x_l` step driven by
`C_m(v_k)`: if `Σ_{m∈s} C_m ≥ K` on the box, the memory of `s` gains at least
`α (K - |s| δ) Σ dt`. -/
theorem euler_core_growth {n : ℕ} {ι : Type*} (s : Finset ι) (c : ι → List (Lit n)) {α δ K : ℝ}
    (hα : 0 < α) (hK : ∀ v : Fin n → ℝ, (∀ i, |v i| ≤ 1) → K ≤ ∑ m ∈ s, Cm v (c m))
    (dt : ℕ → ℝ) (hdt : ∀ k, 0 ≤ dt k) (v : ℕ → Fin n → ℝ) (hv : ∀ k i, |v k i| ≤ 1)
    (xl : ι → ℕ → ℝ)
    (hstep : ∀ m k, xl m (k + 1) = max 1 (xl m k + α * dt k * (Cm (v k) (c m) - δ))) (N : ℕ) :
    α * (K - s.card * δ) * ∑ k ∈ Finset.range N, dt k ≤ ∑ m ∈ s, (xl m N - xl m 0) := by
  have hstepC : ∀ k ∈ Finset.range N, dt k * K ≤ ∑ m ∈ s, dt k * Cm (v k) (c m) := by
    intro k _
    rw [← Finset.mul_sum]
    exact mul_le_mul_of_nonneg_left (hK (v k) (hv k)) (hdt k)
  have h1 := Finset.sum_le_sum hstepC
  rw [Finset.sum_comm] at h1
  have h2 : ∀ m ∈ s, ∑ k ∈ Finset.range N, dt k * Cm (v k) (c m)
      ≤ δ * ∑ k ∈ Finset.range N, dt k + (xl m N - xl m 0) / α :=
    fun m _ => euler_sum_C_le hα dt (fun k => Cm (v k) (c m)) (xl m) (hstep m) N
  have h3 := h1.trans (Finset.sum_le_sum h2)
  simp only [Finset.sum_add_distrib, Finset.sum_const, nsmul_eq_mul, ← Finset.sum_mul,
    ← Finset.sum_div] at h3
  have h4 : (∑ k ∈ Finset.range N, dt k) * K - s.card * (δ * ∑ k ∈ Finset.range N, dt k)
      ≤ (∑ m ∈ s, (xl m N - xl m 0)) / α := by linarith
  rw [le_div_iff₀ hα] at h4
  linarith

/-- **No bounded memory on a small core.** If every assignment violates at least `K` clauses of
`s` and `|s| δ < K`, then the total memory of `s` exceeds any bound `B` once
`Σ dt > (B - Σ x_l(0)) / (α (K - |s| δ))`. In particular memory is unbounded along every run
whose time `Σ dt` diverges, and no periodic orbit keeps it below the cap. -/
theorem core_memory_unbounded {n : ℕ} {ι : Type*} (s : Finset ι) (c : ι → List (Lit n))
    {α δ : ℝ} (K : ℕ) (hα : 0 < α) (hKδ : s.card * δ < K)
    (hK : ∀ u, IsVertex u → K ≤ (s.filter fun m => ∀ l ∈ c m, Lval u l = 1).card)
    (dt : ℕ → ℝ) (hdt : ∀ k, 0 ≤ dt k) (v : ℕ → Fin n → ℝ) (hv : ∀ k i, |v k i| ≤ 1)
    (xl : ι → ℕ → ℝ)
    (hstep : ∀ m k, xl m (k + 1) = max 1 (xl m k + α * dt k * (Cm (v k) (c m) - δ)))
    (B : ℝ) (N : ℕ)
    (hT : (B - ∑ m ∈ s, xl m 0) / (α * (K - s.card * δ)) < ∑ k ∈ Finset.range N, dt k) :
    B < ∑ m ∈ s, xl m N := by
  have h := euler_core_growth s c hα (sum_Cm_ge_of_violations s c K hK) dt hdt v hv xl hstep N
  have hpos : 0 < α * (K - s.card * δ) := mul_pos hα (by linarith)
  rw [div_lt_iff₀ hpos] at hT
  rw [Finset.sum_sub_distrib] at h
  nlinarith

end SpinSAT
