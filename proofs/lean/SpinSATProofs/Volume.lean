import SpinSATProofs.Gauge

/-!
# Volume change of one Euler step in the voltages (SM Sec. X, discrete form)

SM Sec. X computes the divergence of the voltage flow at fixed memory, `-½ Σ (1 + ζ x_l)(1 - x_s)`,
and `Divergence.lean` checks each term. The code does not run the flow; it runs the Euler map
`v ↦ v + dt · v̇`. Its volume factor is `|det(I + dt J)|`, which for a general state couples every
variable through the gradient-like term. In the region of SM Thm. VII.2 (`x_s = 0`; see
`Converge.lean`), at fixed memory and fixed holding literals, the map **splits by variable**: the
voltage `v_i` moves only through the clauses it holds, and each of their `C` depends on `v_i`
alone. Then the Jacobian is diagonal and

  `det(I + dt J) = ∏_i (1 - dt/2 · Σ_{k held by i} p K_k C_k^{p-1})`,   `K_k = b + ζ x_l,k`.

* Paper rigidity (`p = 1`): each factor is `1 - dt/2 · Σ K`, the discrete form of SM's divergence.
  With `0 ≤ dt Σ K ≤ 4` on every variable, `|det| ≤ 1`.
* Code rigidity (`p = 2`): each factor is `1 - dt · Σ K C`, which tends to `1` as the clauses
  become satisfied: at a solution face the step **does not contract volume at all**
  (`dphi_at_solution`), in line with `div_code`.

This is the voltage block at fixed memory, as in SM Sec. X. In the full space with the clamps,
`x_s` is held at `0` in this region, so the full step maps volume to zero there.
-/

namespace SpinSAT
open Finset

variable {n m : ℕ}

/-- The one-variable map of an Euler step in this region: `x ↦ x + dt Σ_{k ∈ S} K_k q_k C_k^p`
with `C_k = (1 - q_k x)/2`. -/
noncomputable def phi (p : ℕ) (dt : ℝ) (S : Finset (Fin m)) (K q : Fin m → ℝ) (x : ℝ) : ℝ :=
  x + dt * ∑ k ∈ S, K k * q k * ((1 - q k * x) / 2) ^ p

/-- Its derivative: `1 - dt/2 · Σ_{k ∈ S} p K_k C_k^{p-1}`. -/
noncomputable def dphi (p : ℕ) (dt : ℝ) (S : Finset (Fin m)) (K q : Fin m → ℝ) (x : ℝ) : ℝ :=
  1 - dt / 2 * ∑ k ∈ S, K k * p * ((1 - q k * x) / 2) ^ (p - 1)

theorem hasDerivAt_phi (p : ℕ) (dt : ℝ) (S : Finset (Fin m)) (K q : Fin m → ℝ)
    (hq : ∀ k, q k * q k = 1) (x : ℝ) :
    HasDerivAt (phi p dt S K q) (dphi p dt S K q x) x := by
  have hterm : ∀ k, HasDerivAt (fun y => K k * q k * ((1 - q k * y) / 2) ^ p)
      (-(K k * p * ((1 - q k * x) / 2) ^ (p - 1)) / 2) x := by
    intro k
    have h1 : HasDerivAt (fun y => (1 - q k * y) / 2) (-q k / 2) x := by
      have := (((hasDerivAt_id' x).const_mul (q k)).const_sub 1).div_const 2
      convert this using 1; ring
    have := (h1.pow p).const_mul (K k * q k)
    convert this using 1
    linear_combination (K k * p * ((1 - q k * x) / 2) ^ (p - 1) / 2) * hq k
  have hs := HasDerivAt.sum (u := S) (fun k _ => hterm k)
  have := (hasDerivAt_id' x).add (hs.const_mul dt)
  unfold phi dphi
  convert this using 1
  · funext y; simp [Finset.sum_apply]
  · rw [← Finset.sum_div, Finset.sum_neg_distrib]; ring

/-- The voltage map of the region: every variable moves by its own `phi`. -/
noncomputable def Phi (p : ℕ) (dt : ℝ) (S : Fin n → Finset (Fin m)) (K q : Fin m → ℝ)
    (v : Fin n → ℝ) : Fin n → ℝ := fun i => phi p dt (S i) K q (v i)

/-- **The Jacobian of the step is diagonal and its determinant is the product of the factors.** -/
theorem Phi_det (p : ℕ) (dt : ℝ) (S : Fin n → Finset (Fin m)) (K q : Fin m → ℝ)
    (hq : ∀ k, q k * q k = 1) (v : Fin n → ℝ) :
    let D : Matrix (Fin n) (Fin n) ℝ := Matrix.diagonal (fun i => dphi p dt (S i) K q (v i))
    HasFDerivAt (Phi p dt S K q) (LinearMap.toContinuousLinearMap (Matrix.toLin' D)) v ∧
    LinearMap.det (Matrix.toLin' D) = ∏ i, dphi p dt (S i) K q (v i) := by
  intro D
  refine ⟨?_, by rw [Matrix.toLin'_apply', Matrix.det_mulVecLin, Matrix.det_diagonal]⟩
  apply hasFDerivAt_pi''
  intro i
  have h := HasDerivAt.comp_hasFDerivAt (f := fun w : Fin n → ℝ => w i) v
    (hasDerivAt_phi p dt (S i) K q hq (v i)) (hasFDerivAt_apply (𝕜 := ℝ) (F' := fun _ : Fin n => ℝ) i v)
  have hf : (fun x => Phi p dt S K q x i) = phi p dt (S i) K q ∘ fun w => w i := rfl
  rw [hf]
  refine h.congr_fderiv ?_
  ext w
  simp [D, Matrix.toLin'_apply, Matrix.mulVec_diagonal, mul_comm]

/-- With every factor in `[-1, 1]` (for `p = 1`: `0 ≤ dt Σ K ≤ 4` on each variable), the step
does not expand volume. -/
theorem abs_det_le_one (p : ℕ) (dt : ℝ) (S : Fin n → Finset (Fin m)) (K q : Fin m → ℝ)
    (v : Fin n → ℝ) (h : ∀ i, |dphi p dt (S i) K q (v i)| ≤ 1) :
    |∏ i, dphi p dt (S i) K q (v i)| ≤ 1 := by
  rw [Finset.abs_prod]
  exact Finset.prod_le_one₀ (fun i _ => abs_nonneg _) (fun i _ => h i)

/-- For the paper's rigidity (`p = 1`) the factor is `1 - dt/2 · Σ K`, the discrete SM divergence. -/
theorem dphi_paper (dt : ℝ) (S : Finset (Fin m)) (K q : Fin m → ℝ) (x : ℝ) :
    dphi 1 dt S K q x = 1 - dt / 2 * ∑ k ∈ S, K k := by
  simp [dphi]

/-- For the code's rigidity (`p = 2`), at a point where every clause the variable holds is
satisfied exactly (`C = 0`), the factor is `1`: no contraction at a solution face. -/
theorem dphi_at_solution (dt : ℝ) (S : Finset (Fin m)) (K q : Fin m → ℝ) (x : ℝ)
    (h : ∀ k ∈ S, 1 - q k * x = 0) : dphi 2 dt S K q x = 1 := by
  unfold dphi
  rw [Finset.sum_eq_zero (fun k hk => by rw [h k hk]; simp)]
  ring

/-- **The link to the code.** With `x_s = 0`, the voltage update of the Euler step before the
clamp is exactly `phi` with `S_i` = the clauses held by `v_i`, `K_k = b + ζ x_l,k`, `q_k` the
polarity of the holding literal. So wherever no clamp binds and no holding literal changes, the
code's step is `Phi`, and `Phi_det` gives its volume factor. -/
theorem euler_v_eq_phi (P : Params) (p : ℕ) (F : Fin m → List (Lit n)) (σ : Fin m → Lit n)
    (G : Fin n → Fin m → ℝ) (dt : ℝ) (v : Fin n → ℝ) (xs xl : Fin m → ℝ) (hxs : ∀ j, xs j = 0)
    (hσ : ∀ j, Lval v (σ j) = Cm v (F j)) (i : Fin n) :
    v i + dt * rawV P p F σ G v xs xl i =
      phi p dt (univ.filter (fun k => (σ k).var = i)) (fun k => P.b + P.ζ * xl k)
        (fun k => (σ k).q) (v i) := by
  unfold phi rawV
  congr 2
  rw [Finset.sum_filter]
  apply sum_congr rfl
  intro k _
  rw [hxs k]
  split_ifs with h
  · rw [← hσ k]; unfold Lval; rw [h]; ring
  · ring

end SpinSAT
