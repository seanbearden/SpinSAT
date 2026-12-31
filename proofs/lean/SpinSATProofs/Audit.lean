import SpinSATProofs.Basic
import SpinSATProofs.FixedPoints
import SpinSATProofs.Capped
import SpinSATProofs.Memory
import SpinSATProofs.Symmetry
import SpinSATProofs.Basin
import SpinSATProofs.Divergence
import SpinSATProofs.Periodic
import SpinSATProofs.Balance
import SpinSATProofs.Unsolved
import SpinSATProofs.Core
import SpinSATProofs.WCore
import SpinSATProofs.Pure
import SpinSATProofs.Floor
import SpinSATProofs.Reduction
import SpinSATProofs.Gauge
import SpinSATProofs.Converge
import SpinSATProofs.Volume
import SpinSATProofs.Lipschitz
import SpinSATProofs.Trace

#print axioms SpinSAT.Cm_mem_Icc
#print axioms SpinSAT.stop_sound
#print axioms SpinSAT.fixed_uncapped_iff
#print axioms SpinSAT.capped_spurious_fixed_point
#print axioms SpinSAT.Fx_satisfiable
#print axioms SpinSAT.uncapped_voltages_frozen
#print axioms SpinSAT.violated_budget
#print axioms SpinSAT.step_scale
#print axioms SpinSAT.iterate_scale
#print axioms SpinSAT.voltages_identical
#print axioms SpinSAT.flow_scale
#print axioms SpinSAT.orthant_step
#print axioms SpinSAT.div_paper
#print axioms SpinSAT.div_code
#print axioms SpinSAT.div_xs
#print axioms SpinSAT.mean_C_xl
#print axioms SpinSAT.mean_C_xs
#print axioms SpinSAT.no_periodic_unclamped
#print axioms SpinSAT.balance
#print axioms SpinSAT.avg_C_free
#print axioms SpinSAT.tendsto_avg_C_free
#print axioms SpinSAT.euler_sum_C_le
#print axioms SpinSAT.euler_sum_free
#print axioms SpinSAT.euler_violated_le
#print axioms SpinSAT.int_C_le
#print axioms SpinSAT.violated_time_le
#print axioms SpinSAT.violated_fraction_le
#print axioms SpinSAT.euler_unsolved_growth
#print axioms SpinSAT.flow_unsolved_growth
#print axioms SpinSAT.no_unsolved_periodic
#print axioms SpinSAT.solve_or_cap_time
#print axioms SpinSAT.euler_periodic_xs_touches_zero
#print axioms SpinSAT.sum_Cm_ge_of_vertices
#print axioms SpinSAT.sum_Cm_ge_of_violations
#print axioms SpinSAT.euler_core_growth
#print axioms SpinSAT.core_memory_unbounded
#print axioms SpinSAT.wsum_Cm_ge_of_vertices
#print axioms SpinSAT.euler_wcore_growth
#print axioms SpinSAT.push_sign
#print axioms SpinSAT.push_violated
#print axioms SpinSAT.pure_no_trap
#print axioms SpinSAT.pure_unsolved_steps
#print axioms SpinSAT.Fp_satisfiable
#print axioms SpinSAT.floor_trap
#print axioms SpinSAT.PA_nonempty
#print axioms SpinSAT.reduce_step
#print axioms SpinSAT.reduce_iterate
#print axioms SpinSAT.same_inv_same_run
#print axioms SpinSAT.inv_qmap
#print axioms SpinSAT.inv_lmap
#print axioms SpinSAT.inv_eq_orbit
#print axioms SpinSAT.qmap_same_run
#print axioms SpinSAT.inv_injective_defaults
#print axioms SpinSAT.field_gap
#print axioms SpinSAT.three_numbers_not_enough
#print axioms SpinSAT.Cm_gauge
#print axioms SpinSAT.gauge_holds
#print axioms SpinSAT.Ggrad_gauge
#print axioms SpinSAT.euler_gauge
#print axioms SpinSAT.orthant_C_le
#print axioms SpinSAT.lemma_VII_1_second_half_false
#print axioms SpinSAT.basin_step
#print axioms SpinSAT.basin_converges
#print axioms SpinSAT.orthant_converges
#print axioms SpinSAT.basin_plane_false
#print axioms SpinSAT.hasDerivAt_phi
#print axioms SpinSAT.Phi_det
#print axioms SpinSAT.abs_det_le_one
#print axioms SpinSAT.dphi_paper
#print axioms SpinSAT.dphi_at_solution
#print axioms SpinSAT.euler_v_eq_phi
#print axioms SpinSAT.Lval_lipschitz
#print axioms SpinSAT.Cm_lipschitz
#print axioms SpinSAT.rigidity_discontinuous
#print axioms SpinSAT.field_discontinuous
#print axioms SpinSAT.p_product_not_metric
#print axioms SpinSAT.Ggrad_diag_const
#print axioms SpinSAT.gradient_diag_zero
#print axioms SpinSAT.zero_diag_not_hurwitz
#print axioms SpinSAT.rotation_conserves
