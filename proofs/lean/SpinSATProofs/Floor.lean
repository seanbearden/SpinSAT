import SpinSATProofs.Pure

/-!
# The step floor traps SpinSAT's Euler step on a satisfiable formula

SpinSAT's adaptive step is `dt = max(dt_min, min(dt_max, 1 / max_i |v̇_i|))` with
`dt_min = 2^-7`, `dt_max = 2^10` (`src/integrator.rs`, `adaptive_dt`), followed by the clamped
Euler update of `euler_step`. When `max |v̇| > 128` the floor makes `dt · max|v̇| > 1`, and the
clamp can throw the voltages across the box.

On the satisfiable formula `(¬y₁ ∨ ¬y₂ ∨ y₃) ∧ (y₁ ∨ y₂ ∨ ¬y₃)` (all-true satisfies it) we prove
that from a whole region of states (voltages at the corner `(1, 1, -1)`, the violated clause's
`x_s ≥ 0.95`, the other's `x_s = 1`, both `x_l ≥ 600`) the iteration alternates forever between
the corners `(1, 1, -1)` and `(-1, -1, 1)`, each of which violates one clause: the run never
solves, while the violated clause's memory keeps growing. This holds with the code's parameters
`α = 5, β = 20, γ = 1/4, δ = 1/20, ε = 10⁻³`, any `ζ ≥ 0`, any cap `X ≥ 601`, any gradient scale
`κ ≥ 1/2` (`G = κ q min_{b≠a} L_b`; the Rust code has `κ = 1`, the paper `κ = 1/2`), the code's
rigidity `(1 + ζ x_l)(1 - x_s) q C²`, and any choice of holding literal at the ties.
The numerics (`proofs/numerics/sat_trap_classify.py`, and the Rust probe) show every such run
solves once the step is not floored (`dt = 2^-10`), so this is an artifact of the floor, not of
the equations. The per-clause `α_m` clock and restarts of the full solver are not modelled.
-/

namespace SpinSAT

/-- `(¬y₁ ∨ ¬y₂ ∨ y₃) ∧ (y₁ ∨ y₂ ∨ ¬y₃)`. -/
def Fp : Fin 2 → List (Lit 3) :=
  ![[⟨0, false⟩, ⟨1, false⟩, ⟨2, true⟩], [⟨0, true⟩, ⟨1, true⟩, ⟨2, false⟩]]

noncomputable def cA : Fin 3 → ℝ := ![1, 1, -1]
noncomputable def cB : Fin 3 → ℝ := ![-1, -1, 1]

theorem Fp_satisfiable : ∀ j, ∃ l ∈ Fp j, l.holds (fun _ => true) := by
  intro j; fin_cases j
  · exact ⟨⟨2, true⟩, by simp [Fp], rfl⟩
  · exact ⟨⟨0, true⟩, by simp [Fp], rfl⟩

lemma Cm_A0 : Cm cA (Fp 0) = 1 := by simp [Cm, Fp, cA, Lval, Lit.q]
lemma Cm_A1 : Cm cA (Fp 1) = 0 := by simp [Cm, Fp, cA, Lval, Lit.q]
lemma Cm_B0 : Cm cB (Fp 0) = 0 := by simp [Cm, Fp, cB, Lval, Lit.q]
lemma Cm_B1 : Cm cB (Fp 1) = 1 := by simp [Cm, Fp, cB, Lval, Lit.q]

/-- The gradient-like weights `κ · min_{b ≠ a} L_b`. -/
noncomputable def gk (κ : ℝ) (v : Fin 3 → ℝ) : Fin 2 → Lit 3 → ℝ :=
  fun j l => κ * Cm v ((Fp j).erase l)

lemma fieldA (κ ζ : ℝ) (σ : Fin 2 → Lit 3) (hσ : σ 0 ∈ Fp 0) (xs xl : Fin 2 → ℝ)
    (hζ : 0 ≤ ζ) (hxs : 0 ≤ xs 0 ∧ xs 0 ≤ 1) (hxl : 1 ≤ xl 0) (i : Fin 3) :
    κ * xl 0 * xs 0 ≤ cB i * vfield ζ Fp σ (gk κ cA) cA xs xl i := by
  have h0 : 0 ≤ (1 + ζ * xl 0) * (1 - xs 0) := mul_nonneg (by nlinarith) (by linarith)
  simp [Fp] at hσ
  unfold vfield gk
  rw [Fin.sum_univ_two]
  rcases hσ with h | h | h <;> rw [h] <;> fin_cases i <;>
    simp [Fp, cA, cB, Cm, Lval, Lit.q] <;> nlinarith

lemma fieldB (κ ζ : ℝ) (σ : Fin 2 → Lit 3) (hσ : σ 1 ∈ Fp 1) (xs xl : Fin 2 → ℝ)
    (hζ : 0 ≤ ζ) (hxs : 0 ≤ xs 1 ∧ xs 1 ≤ 1) (hxl : 1 ≤ xl 1) (i : Fin 3) :
    κ * xl 1 * xs 1 ≤ cA i * vfield ζ Fp σ (gk κ cB) cB xs xl i := by
  have h0 : 0 ≤ (1 + ζ * xl 1) * (1 - xs 1) := mul_nonneg (by nlinarith) (by linarith)
  simp [Fp] at hσ
  unfold vfield gk
  rw [Fin.sum_univ_two]
  rcases hσ with h | h | h <;> rw [h] <;> fin_cases i <;>
    simp [Fp, cA, cB, Cm, Lval, Lit.q] <;> nlinarith

/-- SpinSAT's adaptive step, `dt_min = 2^-7`, `dt_max = 2^10`. -/
noncomputable def dtc (f : Fin 3 → ℝ) : ℝ :=
  max (1/128) (min 1024 (1 / max |f 0| (max |f 1| |f 2|)))

lemma dtc_floor (f d : Fin 3 → ℝ) (hd : |d 0| = 1) (K : ℝ) (hK : 128 < K) (h : K ≤ d 0 * f 0) :
    dtc f = 1/128 := by
  have h1 : K ≤ |f 0| := by
    have := le_abs_self (d 0 * f 0); rw [abs_mul, hd, one_mul] at this; linarith
  have hM : K ≤ max |f 0| (max |f 1| |f 2|) := h1.trans (le_max_left _ _)
  have hpos : 0 < max |f 0| (max |f 1| |f 2|) := by linarith
  have : 1 / max |f 0| (max |f 1| |f 2|) ≤ 1 / K := one_div_le_one_div_of_le (by linarith) hM
  have : 1 / K < 1/128 := by rw [div_lt_div_iff₀ (by linarith) (by norm_num)]; linarith
  unfold dtc
  rw [max_eq_left]
  exact (min_le_right _ _).trans (by linarith)

structure FState where
  v : Fin 3 → ℝ
  xs : Fin 2 → ℝ
  xl : Fin 2 → ℝ

/-- One step of `euler_step` (code parameters) on `Fp`, holding literals `σ`, cap `X`. -/
noncomputable def fstep (κ ζ X : ℝ) (σ : Fin 2 → Lit 3) (s : FState) : FState :=
  let f := vfield ζ Fp σ (gk κ s.v) s.v s.xs s.xl
  let dt := dtc f
  ⟨fun i => clampR' (-1) 1 (s.v i + dt * f i),
   fun j => clampR' 0 1 (s.xs j + dt * (20 * (s.xs j + 1/1000) * (Cm s.v (Fp j) - 1/4))),
   fun j => clampR' 1 X (s.xl j + dt * (5 * (Cm s.v (Fp j) - 1/20)))⟩

/-- At corner A: clause 0 violated. -/
def PA (X : ℝ) (s : FState) : Prop :=
  s.v = cA ∧ 19/20 ≤ s.xs 0 ∧ s.xs 0 ≤ 1 ∧ s.xs 1 = 1 ∧ 600 ≤ s.xl 0 ∧ s.xl 0 ≤ X ∧
    600 + 1/512 ≤ s.xl 1 ∧ s.xl 1 ≤ X

/-- At corner B: clause 1 violated. -/
def PB (X : ℝ) (s : FState) : Prop :=
  s.v = cB ∧ 19/20 ≤ s.xs 1 ∧ s.xs 1 ≤ 1 ∧ s.xs 0 = 1 ∧ 600 ≤ s.xl 1 ∧ s.xl 1 ≤ X ∧
    600 + 1/512 ≤ s.xl 0 ∧ s.xl 0 ≤ X

lemma clamp_lo {lo hi x : ℝ} (h : x ≤ lo) (hlh : lo ≤ hi) : clampR' lo hi x = lo := by
  unfold clampR'; rw [min_eq_right (h.trans hlh), max_eq_left h]
lemma clamp_hi {lo hi x : ℝ} (h : hi ≤ x) (hlh : lo ≤ hi) : clampR' lo hi x = hi := by
  unfold clampR'; rw [min_eq_left h, max_eq_right hlh]
lemma clamp_mid {lo hi x : ℝ} (h1 : lo ≤ x) (h2 : x ≤ hi) : clampR' lo hi x = x := by
  unfold clampR'; rw [min_eq_right h2, max_eq_right h1]
lemma clamp_ge {lo hi x c : ℝ} (hc : c ≤ hi) (hx : c ≤ x) (_hlc : lo ≤ c) : c ≤ clampR' lo hi x := by
  unfold clampR'; exact le_max_of_le_right (le_min hc hx)
lemma clamp_le {lo hi x : ℝ} (hlh : lo ≤ hi) : clampR' lo hi x ≤ hi := by
  unfold clampR'; exact max_le hlh (min_le_left _ _)

theorem step_AB (κ ζ X : ℝ) (hκ : 1/2 ≤ κ) (hζ : 0 ≤ ζ) (hX : 601 ≤ X)
    (σ : Fin 2 → Lit 3) (hσ : ∀ j, σ j ∈ Fp j) (s : FState) (h : PA X s) :
    PB X (fstep κ ζ X σ s) := by
  obtain ⟨hv, hs0, hs0', hs1, hl0, hl0', hl1, hl1'⟩ := h
  set f := vfield ζ Fp σ (gk κ s.v) s.v s.xs s.xl with hf
  have hF : ∀ i, κ * s.xl 0 * s.xs 0 ≤ cB i * f i := by
    intro i; rw [hf, hv]; exact fieldA κ ζ σ (hσ 0) s.xs s.xl hζ ⟨by linarith, hs0'⟩ (by linarith) i
  have hbig : 285 ≤ κ * s.xl 0 * s.xs 0 := by
    have : 300 ≤ κ * s.xl 0 := by nlinarith
    nlinarith
  have hdt : dtc f = 1/128 :=
    dtc_floor f cB (by simp [cB]) (κ * s.xl 0 * s.xs 0) (by linarith) (hF 0)
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · funext i
    show clampR' (-1) 1 (s.v i + dtc f * f i) = cB i
    rw [hdt, hv]
    have := hF i
    fin_cases i <;> simp [cA, cB] at this ⊢
    · exact clamp_lo (by linarith) (by norm_num)
    · exact clamp_lo (by linarith) (by norm_num)
    · exact clamp_hi (by linarith) (by norm_num)
  · show 19/20 ≤ clampR' 0 1 (s.xs 1 + dtc f * (20 * (s.xs 1 + 1/1000) * (Cm s.v (Fp 1) - 1/4)))
    rw [hdt, hv, Cm_A1, hs1]; rw [clamp_mid (by norm_num) (by norm_num)]; norm_num
  · exact clamp_le (by norm_num)
  · show clampR' 0 1 (s.xs 0 + dtc f * (20 * (s.xs 0 + 1/1000) * (Cm s.v (Fp 0) - 1/4))) = 1
    rw [hdt, hv, Cm_A0]; exact clamp_hi (by nlinarith) (by norm_num)
  · show 600 ≤ clampR' 1 X (s.xl 1 + dtc f * (5 * (Cm s.v (Fp 1) - 1/20)))
    rw [hdt, hv, Cm_A1]; exact clamp_ge (by linarith) (by linarith) (by norm_num)
  · exact clamp_le (by linarith)
  · show 600 + 1/512 ≤ clampR' 1 X (s.xl 0 + dtc f * (5 * (Cm s.v (Fp 0) - 1/20)))
    rw [hdt, hv, Cm_A0]; exact clamp_ge (by linarith) (by linarith) (by norm_num)
  · exact clamp_le (by linarith)

theorem step_BA (κ ζ X : ℝ) (hκ : 1/2 ≤ κ) (hζ : 0 ≤ ζ) (hX : 601 ≤ X)
    (σ : Fin 2 → Lit 3) (hσ : ∀ j, σ j ∈ Fp j) (s : FState) (h : PB X s) :
    PA X (fstep κ ζ X σ s) := by
  obtain ⟨hv, hs1, hs1', hs0, hl1, hl1', hl0, hl0'⟩ := h
  set f := vfield ζ Fp σ (gk κ s.v) s.v s.xs s.xl with hf
  have hF : ∀ i, κ * s.xl 1 * s.xs 1 ≤ cA i * f i := by
    intro i; rw [hf, hv]; exact fieldB κ ζ σ (hσ 1) s.xs s.xl hζ ⟨by linarith, hs1'⟩ (by linarith) i
  have hbig : 285 ≤ κ * s.xl 1 * s.xs 1 := by
    have : 300 ≤ κ * s.xl 1 := by nlinarith
    nlinarith
  have hdt : dtc f = 1/128 :=
    dtc_floor f cA (by simp [cA]) (κ * s.xl 1 * s.xs 1) (by linarith) (hF 0)
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · funext i
    show clampR' (-1) 1 (s.v i + dtc f * f i) = cA i
    rw [hdt, hv]
    have := hF i
    fin_cases i <;> simp [cA, cB] at this ⊢
    · exact clamp_hi (by linarith) (by norm_num)
    · exact clamp_hi (by linarith) (by norm_num)
    · exact clamp_lo (by linarith) (by norm_num)
  · show 19/20 ≤ clampR' 0 1 (s.xs 0 + dtc f * (20 * (s.xs 0 + 1/1000) * (Cm s.v (Fp 0) - 1/4)))
    rw [hdt, hv, Cm_B0, hs0]; rw [clamp_mid (by norm_num) (by norm_num)]; norm_num
  · exact clamp_le (by norm_num)
  · show clampR' 0 1 (s.xs 1 + dtc f * (20 * (s.xs 1 + 1/1000) * (Cm s.v (Fp 1) - 1/4))) = 1
    rw [hdt, hv, Cm_B1]; exact clamp_hi (by nlinarith) (by norm_num)
  · show 600 ≤ clampR' 1 X (s.xl 0 + dtc f * (5 * (Cm s.v (Fp 0) - 1/20)))
    rw [hdt, hv, Cm_B0]; exact clamp_ge (by linarith) (by linarith) (by norm_num)
  · exact clamp_le (by linarith)
  · show 600 + 1/512 ≤ clampR' 1 X (s.xl 1 + dtc f * (5 * (Cm s.v (Fp 1) - 1/20)))
    rw [hdt, hv, Cm_B1]; exact clamp_ge (by linarith) (by linarith) (by norm_num)
  · exact clamp_le (by linarith)

/-- **The floor trap.** From any state in region `PA`, SpinSAT's Euler iteration on the
satisfiable formula `Fp` alternates between the corners `(1,1,-1)` and `(-1,-1,1)` forever and
never meets the stopping rule (some clause always has `C = 1`). -/
theorem floor_trap (κ ζ X : ℝ) (hκ : 1/2 ≤ κ) (hζ : 0 ≤ ζ) (hX : 601 ≤ X)
    (σ : ℕ → Fin 2 → Lit 3) (hσ : ∀ k j, σ k j ∈ Fp j) (s : ℕ → FState)
    (hs : ∀ k, s (k+1) = fstep κ ζ X (σ k) (s k)) (h0 : PA X (s 0)) :
    ∀ k, (PA X (s (2*k)) ∧ PB X (s (2*k+1))) ∧ ∃ j, 1/2 ≤ Cm (s k).v (Fp j) := by
  have alt : ∀ k, PA X (s (2*k)) ∧ PB X (s (2*k+1)) := by
    intro k
    induction k with
    | zero => exact ⟨h0, by rw [hs]; exact step_AB κ ζ X hκ hζ hX _ (hσ 0) _ h0⟩
    | succ k ih =>
      have hA : PA X (s (2*(k+1))) := by
        rw [show 2*(k+1) = (2*k+1)+1 by ring, hs]
        exact step_BA κ ζ X hκ hζ hX _ (hσ _) _ ih.2
      exact ⟨hA, by rw [hs]; exact step_AB κ ζ X hκ hζ hX _ (hσ _) _ hA⟩
  intro k
  refine ⟨alt k, ?_⟩
  obtain ⟨m, rfl | rfl⟩ := Nat.even_or_odd' k
  · exact ⟨0, by rw [(alt m).1.1, Cm_A0]; norm_num⟩
  · exact ⟨1, by rw [(alt m).2.1, Cm_B1]; norm_num⟩

/-- The trapping region is not empty. -/
theorem PA_nonempty (X : ℝ) (hX : 601 ≤ X) : PA X ⟨cA, ![1, 1], ![600, 601]⟩ := by
  refine ⟨rfl, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> simp <;> linarith

end SpinSAT
