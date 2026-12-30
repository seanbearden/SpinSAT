import SpinSATProofs.Gauge

/-!
# SM Section VIII.C: the gradient-like Jacobian has zero trace

SM Sec. VIII.C, for the simplified dynamics `v̇ = G(v) x`: each diagonal Jacobian element
`∂v̇_i/∂v_i = Σ_k x_k ∂G_{ik}/∂v_i` is `0`, because `G_{ik}` takes its minimum over the clause's
*other* literals; so the trace is zero, "meaning that any fixed point cannot be stable".

* `Ggrad_diag_const`, `gradient_diag_zero`: proved, for the full gradient-like term of SM Eq. 17
  (`x_l x_s G`, any memory), on clauses whose literals are on distinct variables (as in every
  3-SAT clause after the usual clean-up). Away from ties nothing more is needed; at a tie the
  field has no derivative (`Lipschitz.lean`), as the SM says it neglects.
* `zero_diag_not_hurwitz`: a real matrix with zero diagonal has an eigenvalue (over `ℂ`) with
  real part `≥ 0`, since the eigenvalues sum to the trace. So a fixed point of this part of the
  flow is **never asymptotically stable by linearisation**.
* `rotation_conserves`: "cannot be stable" is too strong. The zero-diagonal matrix
  `[[0, 1], [-1, 0]]` conserves `|v|²`, so its fixed point is stable (Lyapunov), only not
  asymptotically. Zero trace rules out attraction, not stability.
-/

namespace SpinSAT
open Finset

variable {n m : ℕ}

lemma Cm_update_of_not_mem (v : Fin n → ℝ) (i : Fin n) (t : ℝ) (c : List (Lit n))
    (h : ∀ l ∈ c, l.var ≠ i) : Cm (Function.update v i t) c = Cm v c := by
  induction c with
  | nil => rfl
  | cons l rest ih =>
    simp only [Cm, List.foldr_cons] at *
    have hl : Lval (Function.update v i t) l = Lval v l := by
      unfold Lval; rw [Function.update_of_ne (h l (by simp))]
    rw [hl, ih (fun l' hl' => h l' (List.mem_cons_of_mem _ hl'))]

/-- On a clause with distinct variables, the gradient-like term on `v_i` does not depend on `v_i`. -/
theorem Ggrad_diag_const (v : Fin n → ℝ) (c : List (Lit n)) (hc : (c.map Lit.var).Nodup)
    (i : Fin n) (t : ℝ) : Ggrad (Function.update v i t) c i = Ggrad v c i := by
  unfold Ggrad
  congr 1
  apply List.map_congr_left
  intro l hl
  obtain ⟨hlc, hli⟩ := List.mem_filter.mp hl
  have hli' : l.var = i := by simpa using hli
  rw [Cm_update_of_not_mem]
  intro l' hl' he
  have hnd : c.Nodup := List.Nodup.of_map _ hc
  rw [List.Nodup.mem_erase_iff hnd] at hl'
  exact hl'.1 (List.inj_on_of_nodup_map hc hl'.2 hlc (he.trans hli'.symm))

/-- **SM Sec. VIII.C: the diagonal of the gradient-like Jacobian is zero.** For any memory
`x_s, x_l` and clauses on distinct variables, `t ↦ Σ_k x_l,k x_s,k G_{ik}(v with v_i = t)` is
constant, so its derivative at `v_i` is `0`. -/
theorem gradient_diag_zero (F : Fin m → List (Lit n)) (hF : ∀ j, ((F j).map Lit.var).Nodup)
    (xs xl : Fin m → ℝ) (v : Fin n → ℝ) (i : Fin n) :
    HasDerivAt (fun t => ∑ j, xl j * xs j * Ggrad (Function.update v i t) (F j) i) 0 (v i) := by
  have : (fun t => ∑ j, xl j * xs j * Ggrad (Function.update v i t) (F j) i) =
      fun _ => ∑ j, xl j * xs j * Ggrad v (F j) i := by
    funext t; simp only [Ggrad_diag_const v _ (hF _) i t]
  rw [this]; exact hasDerivAt_const _ _

lemma multiset_sum_neg (s : Multiset ℝ) (hs : s ≠ 0) (h : ∀ x ∈ s, x < 0) : s.sum < 0 := by
  induction s using Multiset.induction_on with
  | empty => exact absurd rfl hs
  | cons a s ih =>
    rw [Multiset.sum_cons]
    have ha := h a (Multiset.mem_cons_self a s)
    by_cases h0 : s = 0
    · rw [h0]; simpa using ha
    · have := ih h0 (fun x hx => h x (Multiset.mem_cons_of_mem hx)); linarith

/-- A real matrix with zero diagonal (`n ≥ 1`) has a complex eigenvalue with real part `≥ 0`:
its eigenvalues sum to the trace, `0`. So no linearisation with zero diagonal is Hurwitz. -/
theorem zero_diag_not_hurwitz (A : Matrix (Fin n) (Fin n) ℝ) (hn : 0 < n) (hA : ∀ i, A i i = 0) :
    ∃ μ ∈ (A.map (algebraMap ℝ ℂ)).charpoly.roots, 0 ≤ μ.re := by
  set B := A.map (algebraMap ℝ ℂ)
  have htr : B.trace = 0 := by
    simp [B, Matrix.trace, Matrix.map_apply, hA]
  have hsum := Matrix.trace_eq_sum_roots_charpoly B
  rw [htr] at hsum
  have hcard : B.charpoly.roots.card = n := by
    rw [IsAlgClosed.card_roots_eq_natDegree, Matrix.charpoly_natDegree_eq_dim, Fintype.card_fin]
  by_contra hneg
  push_neg at hneg
  have hre : (B.charpoly.roots.map Complex.re).sum < 0 := by
    have hne : B.charpoly.roots.map Complex.re ≠ 0 := by
      intro h0
      have := congrArg Multiset.card h0
      rw [Multiset.card_map, hcard, Multiset.card_zero] at this
      omega
    exact multiset_sum_neg _ hne (fun x hx => by
      obtain ⟨μ, hμ, rfl⟩ := Multiset.mem_map.mp hx
      exact hneg μ hμ)
  have : (B.charpoly.roots.map Complex.re).sum = (B.charpoly.roots.sum).re := by
    have := map_multiset_sum Complex.reAddGroupHom B.charpoly.roots
    simpa using this.symm
  rw [this, ← hsum] at hre
  simp at hre

/-- The zero-diagonal matrix `[[0,1],[-1,0]]` has zero trace, yet `v · (A v) = 0` for every `v`,
so `|v|²` is conserved along `v̇ = A v`: its fixed point is stable, though not attracting. -/
theorem rotation_conserves :
    let A : Matrix (Fin 2) (Fin 2) ℝ := !![0, 1; -1, 0]
    (∀ i, A i i = 0) ∧ ∀ v : Fin 2 → ℝ, v ⬝ᵥ (A.mulVec v) = 0 := by
  intro A
  refine ⟨fun i => by fin_cases i <;> simp [A], fun v => ?_⟩
  simp [A, Matrix.mulVec, dotProduct, Fin.sum_univ_two]
  ring

end SpinSAT
