import SpinSATProofs.FixedPoints

/-!
# With the cap `x_l ≤ X`, a non-solution is a fixed point

The main text bounds `x_l ∈ [1, 10^4 M]` and says "The only equilibrium point(s) of the DMM is
the solution(s)". With the projection that enforces the cap this fails. Take the satisfiable
formula `(y₁ ∨ y₂ ∨ y₃) ∧ (¬y₁ ∨ ¬y₂ ∨ ¬y₃)`. At `v = 0`, `x_s = 1`, `x_l = X` every clause has
`C = 1/2` (nothing is satisfied in the thresholded sense: the code's `is_solved` needs
`C < 1/2`), the two clauses' gradient pushes cancel on every variable, `x_s` is pushed out
of its top face, `x_l` out of its cap, and the rigidity is switched off by `1 - x_s = 0`.
-/

namespace SpinSAT
open Finset

/-- The gradient-like term of Eq. (5), summed over a clause's occurrences of variable `i`:
`½ q · min over the other literals of (1 - q v)/2`. (`Cm` of the rest of the clause; for a
unit clause the code's value 1 is used.) -/
noncomputable def Gc {n : ℕ} (v : Fin n → ℝ) (c : List (Lit n)) (i : Fin n) : ℝ :=
  (c.map fun l => if l.var = i then (1/2) * l.q * Cm v (c.erase l) else 0).sum

def c1 : List (Lit 3) := [⟨0, true⟩, ⟨1, true⟩, ⟨2, true⟩]
def c2 : List (Lit 3) := [⟨0, false⟩, ⟨1, false⟩, ⟨2, false⟩]
def Fx : Fin 2 → List (Lit 3) := ![c1, c2]

lemma Fx_satisfiable : ∃ a : Fin 3 → Bool, ∀ j, ∃ l ∈ Fx j, l.holds a :=
  ⟨![true, false, false], by
    intro j; fin_cases j
    · exact ⟨⟨0, true⟩, by simp [Fx, c1], rfl⟩
    · exact ⟨⟨1, false⟩, by simp [Fx, c2], rfl⟩⟩

lemma Cm_zero_c1 : Cm (fun _ : Fin 3 => (0:ℝ)) c1 = 1/2 := by
  simp [Cm, c1, Lval, Lit.q]; norm_num
lemma Cm_zero_c2 : Cm (fun _ : Fin 3 => (0:ℝ)) c2 = 1/2 := by
  simp [Cm, c2, Lval, Lit.q]; norm_num

lemma G_cancel (i : Fin 3) :
    Gc (fun _ => (0:ℝ)) c1 i + Gc (fun _ => (0:ℝ)) c2 i = 0 := by
  fin_cases i <;>
  simp [Gc, c1, c2, Cm, Lval, Lit.q] <;> norm_num

/-- **Counterexample to "the only equilibria are the solutions" when `x_l` is capped.**
For every admissible parameter set, both rigidity forms, any cap `X ≥ 1`, and any choice of
the holding literals `σ`, the state `v = 0, x_s = 1, x_l = X` is a fixed point of the projected
flow, although no clause has `C < 1/2`. -/
theorem capped_spurious_fixed_point (P : Params) (p : ℕ) (X : ℝ) (hX : 1 ≤ X)
    (σ : Fin 2 → Lit 3) :
    IsFixedCapped P p X Fx σ (fun i j => Gc (fun _ => (0:ℝ)) (Fx j) i) (fun _ => 0)
      (fun _ => 1) (fun _ => X) ∧ ∀ j, Cm (fun _ => (0:ℝ)) (Fx j) = 1/2 := by
  have hC : ∀ j, Cm (fun _ : Fin 3 => (0:ℝ)) (Fx j) = 1/2 := by
    intro j; fin_cases j
    · exact Cm_zero_c1
    · exact Cm_zero_c2
  refine ⟨⟨fun i => ?_, fun j => ?_, fun j => ?_⟩, hC⟩
  · have : rawV P p Fx σ (fun i j => Gc (fun _ => (0:ℝ)) (Fx j) i) (fun _ => 0) (fun _ => 1)
        (fun _ => X) i = 0 := by
      unfold rawV
      simp only [sub_self, mul_zero, add_zero, mul_one, Fin.sum_univ_two, zero_mul]
      have h := G_cancel i
      simp only [Fx, Matrix.cons_val_zero, Matrix.cons_val_one, Matrix.head_cons]
      linear_combination X * h
    simp [proj, this]
  · unfold proj rawS; rw [hC j]
    have : 0 < P.β * (1 + P.ε) * (1/2 - P.γ) := by
      have := P.hβ; have := P.hε; have : 0 < 1/2 - P.γ := by linarith [P.hγ]
      positivity
    rw [if_neg (by intro h; linarith [h.2]), if_pos ⟨le_refl 1, this⟩]
  · unfold proj rawL; rw [hC j]
    have : 0 < P.α * (1/2 - P.δ) := by
      have := P.hα; have : 0 < 1/2 - P.δ := by linarith [P.hγ, P.hδγ]
      positivity
    rw [if_neg (by intro h; linarith [h.2]), if_pos ⟨le_refl X, this⟩]

/-- **Without the cap the same point never reaches a solution.** With `x_l ∈ [1, ∞)`, for any
common value `c ≥ 1` of the two long-term memories, at `v = 0, x_s = 1` the projected voltage
field and the projected `x_s` field vanish, while both `x_l` grow at the same rate
`α (1/2 - δ)`. So `v(t) ≡ 0, x_s(t) ≡ 1, x_l(t) = c + α(1/2 - δ) t` solves the bounded
equations for all `t ≥ 0`: the voltages never move, and the instance (which is satisfiable)
is never solved. The SM's Prop. XI.1 claims every solvable instance is solved in time `O(n^a)`;
this initial condition is a (measure-zero) exception, of the kind the SM's Sect. VIII.C
calls "very rare". -/
theorem uncapped_voltages_frozen (P : Params) (p : ℕ) (σ : Fin 2 → Lit 3) (c : ℝ) :
    (∀ i, proj (-1) 1 0 (rawV P p Fx σ (fun i j => Gc (fun _ => (0:ℝ)) (Fx j) i) (fun _ => 0)
        (fun _ => 1) (fun _ => c) i) = 0) ∧
    (∀ j, proj 0 1 1 (rawS P Fx (fun _ => 0) (fun _ => 1) j) = 0) ∧
    (∀ j, rawL P Fx (fun _ => 0) j = P.α * (1/2 - P.δ)) := by
  have hC : ∀ j, Cm (fun _ : Fin 3 => (0:ℝ)) (Fx j) = 1/2 := by
    intro j; fin_cases j
    · exact Cm_zero_c1
    · exact Cm_zero_c2
  refine ⟨fun i => ?_, fun j => ?_, fun j => ?_⟩
  · have : rawV P p Fx σ (fun i j => Gc (fun _ => (0:ℝ)) (Fx j) i) (fun _ => 0) (fun _ => 1)
        (fun _ => c) i = 0 := by
      unfold rawV
      simp only [sub_self, mul_zero, add_zero, mul_one, Fin.sum_univ_two, zero_mul]
      have h := G_cancel i
      simp only [Fx, Matrix.cons_val_zero, Matrix.cons_val_one, Matrix.head_cons]
      linear_combination c * h
    simp [proj, this]
  · unfold proj rawS; rw [hC j]
    have : 0 < P.β * (1 + P.ε) * (1/2 - P.γ) := by
      have := P.hβ; have := P.hε; have : 0 < 1/2 - P.γ := by linarith [P.hγ]
      positivity
    rw [if_neg (by intro h; linarith [h.2]), if_pos ⟨le_refl 1, this⟩]
  · unfold rawL; rw [hC j]

end SpinSAT
