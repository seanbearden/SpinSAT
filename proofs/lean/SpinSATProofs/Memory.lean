import Mathlib

/-!
# How long can clauses stay violated? An exact budget from the long-term memory

Forward Euler on Eq. (4) with the floor `x_l ≥ 1` enforced by clamping (as in `src/integrator.rs`),
a fixed rate `α` (the per-clause `α_m` clock switched off), and no cap reached.
Then the time-weighted number of violated clauses is bounded by the memory actually stored:

  `∑_k Δt_k · U_k ≤ 2 δ M T + (2/α) ∑_m (x_{l,m}(K) - 1)`,

`U_k` = number of clauses with `C ≥ 1/2` at step `k`, `T = ∑ Δt_k`. Dividing by `M T`:
the time-averaged violated fraction is at most `2δ + 2(⟨x_l⟩ - 1)/(α T)`.
-/

namespace SpinSAT
open Finset

/-- One clause: the clamped Euler update never stores less than the integral of `α (C - δ)`. -/
lemma xl_ge_integral (α δ : ℝ) (dt : ℕ → ℝ) (C : ℕ → ℝ) (xl : ℕ → ℝ) (h0 : xl 0 = 1)
    (hstep : ∀ k, xl (k+1) = max 1 (xl k + dt k * α * (C k - δ))) (K : ℕ) :
    α * ∑ k ∈ range K, dt k * (C k - δ) ≤ xl K - 1 := by
  induction K with
  | zero => simp [h0]
  | succ K ih =>
    rw [sum_range_succ, hstep K, mul_add]
    have := le_max_right 1 (xl K + dt K * α * (C K - δ))
    nlinarith

theorem violated_budget {m : ℕ} (α δ : ℝ) (hα : 0 < α) (dt : ℕ → ℝ) (hdt : ∀ k, 0 ≤ dt k)
    (C : ℕ → Fin m → ℝ) (hC : ∀ k j, 0 ≤ C k j)
    (xl : ℕ → Fin m → ℝ) (h0 : ∀ j, xl 0 j = 1)
    (hstep : ∀ k j, xl (k+1) j = max 1 (xl k j + dt k * α * (C k j - δ))) (K : ℕ) :
    ∑ k ∈ range K, dt k * ∑ j, (if 1/2 ≤ C k j then (1:ℝ) else 0)
      ≤ 2 * δ * m * ∑ k ∈ range K, dt k + (2/α) * ∑ j, (xl K j - 1) := by
  -- indicator ≤ 2 C
  have hind : ∀ k j, (if 1/2 ≤ C k j then (1:ℝ) else 0) ≤ 2 * C k j := by
    intro k j; split_ifs with h
    · linarith
    · linarith [hC k j]
  have h1 : ∑ k ∈ range K, dt k * ∑ j, (if 1/2 ≤ C k j then (1:ℝ) else 0)
      ≤ ∑ k ∈ range K, dt k * ∑ j, 2 * C k j := by
    apply sum_le_sum; intro k _
    exact mul_le_mul_of_nonneg_left (sum_le_sum fun j _ => hind k j) (hdt k)
  -- per clause bound
  have hj : ∀ j, ∑ k ∈ range K, dt k * C k j ≤ δ * ∑ k ∈ range K, dt k + (xl K j - 1) / α := by
    intro j
    have := xl_ge_integral α δ dt (fun k => C k j) (fun k => xl k j) (h0 j) (fun k => hstep k j) K
    have e : ∑ k ∈ range K, dt k * (C k j - δ) =
        ∑ k ∈ range K, dt k * C k j - δ * ∑ k ∈ range K, dt k := by
      rw [mul_sum, ← sum_sub_distrib]; apply sum_congr rfl; intro k _; ring
    rw [e] at this
    have h' : ∑ k ∈ range K, dt k * C k j - δ * ∑ k ∈ range K, dt k ≤ (xl K j - 1) / α := by
      rw [le_div_iff₀ hα]; linarith
    linarith
  have h2 : ∑ k ∈ range K, dt k * ∑ j, 2 * C k j = 2 * ∑ j, ∑ k ∈ range K, dt k * C k j := by
    have : ∀ k ∈ range K, dt k * ∑ j, 2 * C k j = ∑ j, 2 * (dt k * C k j) := by
      intro k _; rw [mul_sum]; apply sum_congr rfl; intro j _; ring
    rw [sum_congr rfl this, sum_comm, mul_sum]
    apply sum_congr rfl; intro j _; rw [mul_sum]
  have h3 : 2 * ∑ j, ∑ k ∈ range K, dt k * C k j
      ≤ 2 * ∑ j : Fin m, (δ * ∑ k ∈ range K, dt k + (xl K j - 1) / α) := by
    have := sum_le_sum (s := (univ : Finset (Fin m))) fun j _ => hj j
    linarith
  have h4 : 2 * ∑ j : Fin m, (δ * ∑ k ∈ range K, dt k + (xl K j - 1) / α)
      = 2 * δ * m * ∑ k ∈ range K, dt k + (2/α) * ∑ j, (xl K j - 1) := by
    rw [sum_add_distrib, sum_const, card_univ, Fintype.card_fin, nsmul_eq_mul, ← sum_div]
    field_simp
  linarith

end SpinSAT
