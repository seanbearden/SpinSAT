import SpinSATProofs.Converge

/-!
# SM Section IV (Lipschitz continuity): what holds and what does not

SM Sec. IV recalls Picard–Lindelöf (Thm. IV.1) and proves product and projection lemmas, with the
aim of existence and uniqueness of trajectories. Checked here:

* `Lval_lipschitz`, `Cm_lipschitz`: every literal value and every clause function is
  `1/2`-Lipschitz in the sup norm on `ℝⁿ`, so the memory fields `ẋ_s`, `ẋ_l` depend on `v`
  through Lipschitz functions.
* `rigidity_discontinuous`, `field_discontinuous`: the voltage field itself is **not even
  continuous**, whatever rule picks the holding literal at a tie. On `y₁ ∨ y₂` with `x_s = 0`,
  at every point `v₁ = v₂ = t < 1` the push on `v₁` jumps from `K C^p` (just past the tie on one
  side) to `0` (on the other), for both rigidity forms. So Thm. IV.1 does not apply to the
  field as written; this is why SM Sec. V turns to Carathéodory solutions. The jump sits on the
  tie hyperplanes, a set of measure zero, as SM Sec. VI A says.
* `p_product_not_metric`: SM Lemma IV.2 allows a "p-product metric" for every `p ∈ (0, ∞)`.
  For `p < 1` it is not a metric: with `p = 1/2` on `ℝ²` the triangle inequality fails. The
  lemma holds for `p ≥ 1` (and its use in the SM needs only that), and Mathlib's sup-norm
  version is `LipschitzWith.pi`/`LipschitzWith.eval`.
-/

namespace SpinSAT
open Filter Topology

variable {n m : ℕ}

theorem Lval_lipschitz (l : Lit n) :
    LipschitzWith (1/2) (fun v : Fin n → ℝ => Lval v l) := by
  refine LipschitzWith.of_dist_le_mul fun v w => ?_
  have h := dist_le_pi_dist v w l.var
  rw [Real.dist_eq] at h ⊢
  unfold Lval
  have e : (1 - l.q * v l.var) / 2 - (1 - l.q * w l.var) / 2 = -(l.q * (v l.var - w l.var)) / 2 := by
    ring
  rw [e, abs_div, abs_neg, abs_mul]
  have hq : |l.q| = 1 := by rcases l.q_cases with h | h <;> rw [h] <;> norm_num
  rw [hq]
  push_cast
  linarith

/-- Every clause function is `1/2`-Lipschitz (sup norm). -/
theorem Cm_lipschitz (c : List (Lit n)) :
    LipschitzWith (1/2) (fun v : Fin n → ℝ => Cm v c) := by
  induction c with
  | nil =>
    simp only [Cm, List.foldr_nil]
    exact (LipschitzWith.const 1).weaken (by positivity)
  | cons l t ih =>
    simp only [Cm, List.foldr_cons] at *
    simpa using (Lval_lipschitz l).min ih

/-- A field on `ℝ²` that equals `K C^p` (with `C = (1 - v₁)/2`) where `v₁ > v₂` and `0` where
`v₁ < v₂`, whatever it is on the tie line, is not continuous at any tie point with `t < 1`. -/
theorem rigidity_discontinuous (K : ℝ) (hK : 0 < K) (p : ℕ) (t : ℝ) (ht : t < 1)
    (f : (Fin 2 → ℝ) → ℝ) (h1 : ∀ v, v 1 < v 0 → f v = K * ((1 - v 0) / 2) ^ p)
    (h2 : ∀ v, v 0 < v 1 → f v = 0) : ¬ ContinuousAt f (fun _ => t) := by
  intro hc
  set g1 : ℝ → Fin 2 → ℝ := fun s i => t + s * (if i = 0 then 1 else 0)
  set g2 : ℝ → Fin 2 → ℝ := fun s i => t + s * (if i = 0 then 0 else 1)
  have cg1 : Continuous g1 := continuous_pi fun i => by simp only [g1]; fun_prop
  have cg2 : Continuous g2 := continuous_pi fun i => by simp only [g2]; fun_prop
  have g10 : g1 0 = fun _ => t := by funext i; simp [g1]
  have g20 : g2 0 = fun _ => t := by funext i; simp [g2]
  have T1 : Tendsto (f ∘ g1) (𝓝[>] 0) (𝓝 (f fun _ => t)) := by
    have h := (cg1.tendsto 0).mono_left (nhdsWithin_le_nhds (s := Set.Ioi 0))
    rw [g10] at h
    exact hc.tendsto.comp h
  have T2 : Tendsto (f ∘ g2) (𝓝[>] 0) (𝓝 (f fun _ => t)) := by
    have h := (cg2.tendsto 0).mono_left (nhdsWithin_le_nhds (s := Set.Ioi 0))
    rw [g20] at h
    exact hc.tendsto.comp h
  have E1 : (fun s => K * ((1 - (t + s)) / 2) ^ p) =ᶠ[𝓝[>] 0] (f ∘ g1) := by
    filter_upwards [self_mem_nhdsWithin] with s hs
    simp only [Function.comp, g1]
    rw [h1 _ (by simp; exact hs)]; simp
  have E2 : (fun _ => (0:ℝ)) =ᶠ[𝓝[>] 0] (f ∘ g2) := by
    filter_upwards [self_mem_nhdsWithin] with s hs
    simp only [Function.comp, g2]
    rw [h2 _ (by simp; exact hs)]
  have L1 : Tendsto (fun s => K * ((1 - (t + s)) / 2) ^ p) (𝓝[>] 0)
      (𝓝 (K * ((1 - (t + 0)) / 2) ^ p)) :=
    ((Continuous.tendsto (by fun_prop) 0).mono_left nhdsWithin_le_nhds)
  have a1 := tendsto_nhds_unique (L1.congr' E1) T1
  have a2 := tendsto_nhds_unique (tendsto_const_nhds.congr' E2) T2
  have : 0 < K * ((1 - (t + 0)) / 2) ^ p := mul_pos hK (pow_pos (by linarith) p)
  linarith

/-- **The DMM voltage field is discontinuous on the tie lines.** On `y₁ ∨ y₂` (`F2`) with
`x_s = 0`, any `x_l`, either rigidity form, and **any** rule `σ` that picks a holding literal
(an `argmin`) at each point, the push on `v₁` is not continuous at any point `v₁ = v₂ = t < 1`. -/
theorem field_discontinuous (P : Params) (p : ℕ) (σ : (Fin 2 → ℝ) → Fin 1 → Lit 2)
    (G : Fin 2 → Fin 1 → ℝ) (xs xl : Fin 1 → ℝ) (hxs : xs 0 = 0) (hxl : 0 ≤ xl 0)
    (hσ : ∀ v, σ v 0 ∈ F2 0 ∧ Lval v (σ v 0) = Cm v (F2 0)) (t : ℝ) (ht : t < 1) :
    ¬ ContinuousAt (fun v => rawV P p F2 (σ v) G v xs xl 0) (fun _ => t) := by
  have hK : 0 < P.b + P.ζ * xl 0 := by have := P.hb; have := P.hζ; positivity
  have hmem : ∀ v, σ v 0 = ⟨0, true⟩ ∨ σ v 0 = ⟨1, true⟩ := fun v => by
    have := (hσ v).1; simpa [F2] using this
  have hcm0 : ∀ v, Cm v (F2 0) ≤ Lval v ⟨0, true⟩ := fun v => Cm_le v _ (by simp [F2])
  have hcm1 : ∀ v, Cm v (F2 0) ≤ Lval v ⟨1, true⟩ := fun v => Cm_le v _ (by simp [F2])
  have hL : ∀ v (b : Fin 2), Lval v ⟨b, true⟩ = (1 - v b) / 2 := fun v b => by
    simp [Lval, Lit.q]
  apply rigidity_discontinuous (P.b + P.ζ * xl 0) hK p t ht
  · intro v hv
    have hs : σ v 0 = ⟨0, true⟩ := by
      rcases hmem v with h | h
      · exact h
      · have e := (hσ v).2; rw [h] at e
        have a := hcm0 v; rw [← e, hL, hL] at a; linarith
    simp only [rawV, Fin.sum_univ_one, hxs, hs, mul_zero, zero_mul, zero_add, sub_zero, mul_one,
      if_true]
    rw [← hs, (hσ v).2.symm, hs, hL]; simp [Lit.q]
  · intro v hv
    have hs : σ v 0 = ⟨1, true⟩ := by
      rcases hmem v with h | h
      · have e := (hσ v).2; rw [h] at e
        have a := hcm1 v; rw [← e, hL, hL] at a; linarith
      · exact h
    simp [rawV, hxs, hs]

/-- **SM Lemma IV.2's "p-product metric" is not a metric for `p < 1`.** With `p = 1/2` on `ℝ²`,
`d((0,0),(1,1)) = 4 > 2 = d((0,0),(1,0)) + d((1,0),(1,1))`. -/
theorem p_product_not_metric :
    let d : ℝ × ℝ → ℝ × ℝ → ℝ := fun x y =>
      (|x.1 - y.1| ^ (1/2 : ℝ) + |x.2 - y.2| ^ (1/2 : ℝ)) ^ (2 : ℝ)
    d (1, 0) (1, 1) + d (0, 0) (1, 0) < d (0, 0) (1, 1) := by
  intro d
  simp only [d]
  norm_num [Real.rpow_two]

end SpinSAT
