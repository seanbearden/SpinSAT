import SpinSATProofs.Basic

/-!
# Divergence pieces (SM Sect. X)

Inside a region where the holding literal `σ_j` does not change, the voltage divergence is a sum
over clauses of the derivative of clause `j`'s rigidity push on its own holding variable
(the gradient-like term of clause `j` on variable `i` does not depend on `v_i`).
Write `K = (b + ζ x_l)(1 - x_s) ≥ 0`.
* Paper form (Eq. 6/17): push `K (q - v)/2`, derivative `-K/2` (SM's `-½ Σ (1+ζx_l)(1-x_s)`).
* Code form (`rigidity_linear = false`): push `K C (q - v)/2` with `C = (1 - q v)/2`,
  derivative `-K C`, which **vanishes as the clause becomes satisfied**.
* The short-term memory adds `∂ẋ_s/∂x_s = β (C - γ)`, positive on every clause with `C > γ`:
  the full phase-space flow expands volume wherever `Σ_j β (C_j - γ) > Σ_j K_j/2`
  (for example at `x_s = 1`, where every `K_j = 0`). The SM claims contraction only in the
  voltage space, which these lines confirm for the paper's form.
-/

namespace SpinSAT

theorem div_paper (K q v : ℝ) : HasDerivAt (fun x => K * ((q - x) / 2)) (-K / 2) v := by
  have := (((hasDerivAt_id' v).const_sub q).div_const 2).const_mul K
  convert this using 1; ring

theorem div_code (K q v : ℝ) (hq : q * q = 1) :
    HasDerivAt (fun x => K * ((1 - q * x) / 2) * ((q - x) / 2)) (-K * ((1 - q * v) / 2)) v := by
  have h1 : HasDerivAt (fun x => (1 - q * x) / 2) (-q / 2) v := by
    have := (((hasDerivAt_id' v).const_mul q).const_sub 1).div_const 2
    convert this using 1; ring
  have h2 : HasDerivAt (fun x => (q - x) / 2) (-1 / 2) v := by
    exact ((hasDerivAt_id' v).const_sub q).div_const 2
  have := (h1.const_mul K).mul h2
  convert this using 1
  linear_combination (K / 4) * hq

theorem div_xs (β ε C γ x : ℝ) :
    HasDerivAt (fun y => β * (y + ε) * (C - γ)) (β * (C - γ)) x := by
  have := (((hasDerivAt_id' x).add_const ε).const_mul β).mul_const (C - γ)
  convert this using 1; ring

end SpinSAT
