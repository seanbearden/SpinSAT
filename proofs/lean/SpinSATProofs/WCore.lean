import SpinSATProofs.Core

/-!
# Weighted cores: past the 20-clause limit

The core bound of `Core.lean` needs `|s| δ < K`. With nonnegative clause weights `w_m` the same
argument gives: if `Σ_m w_m C_m ≥ K` at every vertex, then everywhere on the box, and the weighted
memory `Σ_m w_m x_l,m` grows at least as `α (K - δ Σ_m w_m) t`. Normalising `Σ w = 1`, the best
`K` is the value of the game "the formula picks weights, the assignment picks a vertex":
`val(F) = max_w min_a Σ_m w_m [a violates m]`, by LP duality equal to
`min_p max_m P_{a∼p}(a violates m)` over distributions `p` on assignments. So memory is unbounded
on every run whenever `val(F) > δ`. (Uniform `p` shows `val(F) ≤ 1/8` for 3-SAT; the condition
is about how robustly unsatisfiable the formula is, not how many clauses it has.)
-/

namespace SpinSAT

/-- Weighted sums of `C_m` are concave along each coordinate. -/
lemma wsum_Cm_ge_min_update {n : ℕ} {ι : Type*} (s : Finset ι) (c : ι → List (Lit n))
    (w : ι → ℝ) (hw : ∀ m, 0 ≤ w m) (v : Fin n → ℝ) (i : Fin n) (hvi : |v i| ≤ 1) :
    min (∑ m ∈ s, w m * Cm (Function.update v i (-1)) (c m))
        (∑ m ∈ s, w m * Cm (Function.update v i 1) (c m))
      ≤ ∑ m ∈ s, w m * Cm v (c m) := by
  set lam := (1 - v i) / 2
  have h0 : 0 ≤ lam := by have := (abs_le.mp hvi).2; simp only [lam]; linarith
  have h1 : lam ≤ 1 := by have := (abs_le.mp hvi).1; simp only [lam]; linarith
  have hv : v i = lam * (-1) + (1 - lam) * 1 := by simp only [lam]; ring
  set P := ∑ m ∈ s, w m * Cm (Function.update v i (-1)) (c m)
  set Q := ∑ m ∈ s, w m * Cm (Function.update v i 1) (c m)
  have key : lam * P + (1 - lam) * Q ≤ ∑ m ∈ s, w m * Cm v (c m) := by
    simp only [P, Q]
    rw [Finset.mul_sum, Finset.mul_sum, ← Finset.sum_add_distrib]
    refine Finset.sum_le_sum fun m _ => ?_
    have := mul_le_mul_of_nonneg_left (Cm_concave_coord v i h0 h1 hv (c m)) (hw m)
    nlinarith
  have hl1 : 0 ≤ 1 - lam := by linarith
  nlinarith [mul_le_mul_of_nonneg_left (min_le_left P Q) h0,
    mul_le_mul_of_nonneg_left (min_le_right P Q) hl1]

/-- **Weighted minimum at a vertex.** -/
theorem wsum_Cm_ge_of_vertices {n : ℕ} {ι : Type*} (s : Finset ι) (c : ι → List (Lit n))
    (w : ι → ℝ) (hw : ∀ m, 0 ≤ w m) (K : ℝ)
    (hK : ∀ u, IsVertex u → K ≤ ∑ m ∈ s, w m * Cm u (c m)) (v : Fin n → ℝ)
    (hv : ∀ i, |v i| ≤ 1) : K ≤ ∑ m ∈ s, w m * Cm v (c m) := by
  suffices H : ∀ S : Finset (Fin n), ∀ x : Fin n → ℝ, (∀ i, |x i| ≤ 1) →
      (∀ i, i ∉ S → x i = 1 ∨ x i = -1) → K ≤ ∑ m ∈ s, w m * Cm x (c m) from
    H Finset.univ v hv (fun i hi => absurd (Finset.mem_univ i) hi)
  intro S
  induction S using Finset.induction_on with
  | empty => intro x _ hx; exact hK x fun i => hx i (Finset.notMem_empty i)
  | insert i S hiS ih =>
    intro x hxb hx
    have hb : ∀ y : ℝ, |y| ≤ 1 → ∀ j, |Function.update x i y j| ≤ 1 := by
      intro y hy j
      by_cases h : j = i
      · subst h; simpa using hy
      · rw [Function.update_of_ne h]; exact hxb j
    have hv' : ∀ y : ℝ, (y = 1 ∨ y = -1) → ∀ j, j ∉ S → Function.update x i y j = 1 ∨
        Function.update x i y j = -1 := by
      intro y hy j hj
      by_cases h : j = i
      · subst h; simpa using hy
      · rw [Function.update_of_ne h]; exact hx j (by simp [h, hj])
    have hm := ih (Function.update x i (-1)) (hb _ (by norm_num)) (hv' _ (Or.inr rfl))
    have hp := ih (Function.update x i 1) (hb _ (by norm_num)) (hv' _ (Or.inl rfl))
    exact (le_min hm hp).trans (wsum_Cm_ge_min_update s c w hw x i (hxb i))

/-- **Weighted core growth (Euler).** If `Σ w_m C_m ≥ K` at every vertex, the weighted memory
gains at least `α (K - δ Σ w) Σ dt`, on any trajectory in the box. -/
theorem euler_wcore_growth {n : ℕ} {ι : Type*} (s : Finset ι) (c : ι → List (Lit n))
    (w : ι → ℝ) (hw : ∀ m, 0 ≤ w m) {α δ K : ℝ} (hα : 0 < α)
    (hK : ∀ u, IsVertex u → K ≤ ∑ m ∈ s, w m * Cm u (c m))
    (dt : ℕ → ℝ) (hdt : ∀ k, 0 ≤ dt k) (v : ℕ → Fin n → ℝ) (hv : ∀ k i, |v k i| ≤ 1)
    (xl : ι → ℕ → ℝ)
    (hstep : ∀ m k, xl m (k + 1) = max 1 (xl m k + α * dt k * (Cm (v k) (c m) - δ))) (N : ℕ) :
    α * (K - δ * ∑ m ∈ s, w m) * ∑ k ∈ Finset.range N, dt k
      ≤ ∑ m ∈ s, w m * (xl m N - xl m 0) := by
  have hstepC : ∀ k ∈ Finset.range N, dt k * K ≤ ∑ m ∈ s, w m * (dt k * Cm (v k) (c m)) := by
    intro k _
    have := mul_le_mul_of_nonneg_left (wsum_Cm_ge_of_vertices s c w hw K hK (v k) (hv k)) (hdt k)
    rw [Finset.mul_sum] at this
    refine this.trans (le_of_eq (Finset.sum_congr rfl fun m _ => by ring))
  have h1 := Finset.sum_le_sum hstepC
  rw [Finset.sum_comm] at h1
  have h2 : ∀ m ∈ s, ∑ k ∈ Finset.range N, w m * (dt k * Cm (v k) (c m))
      ≤ w m * (δ * ∑ k ∈ Finset.range N, dt k + (xl m N - xl m 0) / α) := by
    intro m _
    rw [← Finset.mul_sum]
    exact mul_le_mul_of_nonneg_left
      (euler_sum_C_le hα dt (fun k => Cm (v k) (c m)) (xl m) (hstep m) N) (hw m)
  have h3 := h1.trans (Finset.sum_le_sum h2)
  have e : ∑ m ∈ s, w m * (δ * ∑ k ∈ Finset.range N, dt k + (xl m N - xl m 0) / α)
      = δ * (∑ m ∈ s, w m) * ∑ k ∈ Finset.range N, dt k
        + (∑ m ∈ s, w m * (xl m N - xl m 0)) / α := by
    rw [Finset.mul_sum s w δ, Finset.sum_mul, Finset.sum_div, ← Finset.sum_add_distrib]
    refine Finset.sum_congr rfl fun m _ => ?_
    field_simp
  rw [e, ← Finset.sum_mul] at h3
  have h4 : (∑ k ∈ Finset.range N, dt k) * K - δ * (∑ m ∈ s, w m) * ∑ k ∈ Finset.range N, dt k
      ≤ (∑ m ∈ s, w m * (xl m N - xl m 0)) / α := by linarith
  rw [le_div_iff₀ hα] at h4
  nlinarith

end SpinSAT
