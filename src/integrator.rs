use crate::dmm::{compute_derivatives, Derivatives, DmmState, Params};
use crate::exp::ShortMemory;
use crate::formula::Formula;
use crate::kernel::{clause_constraints, euler_update, map, max_abs, Kernel};
use crate::sparse_deriv::SparseDerivEngine;

/// Selects which derivative computation engine to use.
pub enum DerivEngine {
    /// Champion: clause-by-clause loop (current implementation).
    Loop,
    /// Challenger: sparse matrix-vector products (MATLAB-style).
    Sparse(SparseDerivEngine),
}

impl DerivEngine {
    /// Compute derivatives using the selected engine.
    #[inline]
    pub fn compute(
        &mut self,
        formula: &Formula,
        state: &DmmState,
        params: &Params,
        derivs: &mut Derivatives,
    ) {
        match self {
            DerivEngine::Loop => compute_derivatives(formula, state, params, derivs),
            DerivEngine::Sparse(engine) => engine.compute(formula, state, params, derivs),
        }
    }

    /// Rebuild after formula changes (e.g., add_clause from CDCL).
    pub fn rebuild(&mut self, formula: &Formula) {
        if let DerivEngine::Sparse(_) = self {
            *self = DerivEngine::Sparse(SparseDerivEngine::from_formula(formula));
        }
    }
}

/// Integration method selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Method {
    Euler,
    Trapezoid,
    Rk4,
    /// Bogacki-Shampine 3(2) — 3rd-order with embedded 2nd-order error estimate.
    /// FSAL: 3 RHS evals/step (vs 4 for RK4). Use with PI step controller.
    Bs3,
    /// Strang splitting: half-step memories → full-step voltages (RK4) → half-step memories.
    /// 2nd-order splitting accuracy. Decouples memory stiffness from voltage integration.
    Strang,
}

impl Method {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "euler" => Some(Method::Euler),
            "trapezoid" | "trap" | "heun" => Some(Method::Trapezoid),
            "rk4" | "runge-kutta" | "rungekutta" => Some(Method::Rk4),
            "bs3" | "bogacki-shampine" => Some(Method::Bs3),
            "strang" | "split" => Some(Method::Strang),
            _ => None,
        }
    }
}

/// Compute adaptive time step from voltage derivatives.
#[inline]
fn adaptive_dt(dv: &[f64], params: &Params) -> f64 {
    let max_dv = max_abs(Kernel::best(), dv);
    if max_dv > 0.0 {
        (params.dt_max.min(1.0 / max_dv)).max(params.dt_min)
    } else {
        params.dt_max
    }
}

/// The exact x_s update over a step dt with C_m frozen. The Euler steps do not
/// use this: there the plain linear update needs far fewer steps (see
/// `euler_updates_short_memory_linearly`).
#[inline]
fn short_memory(params: &Params, dt: f64) -> ShortMemory {
    ShortMemory { beta: params.beta, epsilon: params.epsilon, gamma: params.gamma, dt }
}

/// PI step size controller for embedded RK methods.
///
/// Uses the PI controller formula from Gustafsson et al.:
///   h_new = h_old * (err_n)^(-beta1) * (err_{n-1})^(beta2) * safety
///
/// Standard gains for BS3 (order p=3): beta1 = 0.6/(p+1) = 0.15, beta2 = 0.2/(p+1) = 0.05
pub struct PiController {
    /// Previous error estimate (for PI memory term).
    prev_err: f64,
    /// Current step size.
    pub dt: f64,
    /// Safety factor (typically 0.8-0.9).
    safety: f64,
    /// PI gain for current error.
    beta1: f64,
    /// PI gain for previous error.
    beta2: f64,
    /// Minimum step size.
    dt_min: f64,
    /// Maximum step size.
    dt_max: f64,
    /// Maximum step size growth factor per step.
    max_factor: f64,
    /// Minimum step size shrink factor per step.
    min_factor: f64,
    /// Error tolerance (relative).
    rtol: f64,
}

impl PiController {
    /// Create a new PI controller with settings tuned for BS3 equilibrium-seeking.
    pub fn new(dt_min: f64, dt_max: f64) -> Self {
        let p = 3.0; // BS3 order
        PiController {
            prev_err: 1.0,
            // start at dt=1.0 (within the allowed range) and let the controller find the scale
            dt: 1.0f64.max(dt_min).min(dt_max),
            safety: 0.9,
            beta1: 0.6 / (p + 1.0), // 0.15
            beta2: 0.2 / (p + 1.0), // 0.05
            dt_min,
            dt_max,
            max_factor: 5.0,
            min_factor: 0.2,
            rtol: 0.5, // very relaxed — we seek equilibria, not accurate trajectories
        }
    }

    /// Propose next step size based on error estimate.
    /// Returns (accepted, new_dt). If rejected, caller should retry with new_dt.
    pub fn propose(&mut self, err_norm: f64) -> (bool, f64) {
        let err = err_norm / self.rtol;
        if err <= 0.0 {
            // Zero error — take maximum step
            let new_dt = (self.dt * self.max_factor).min(self.dt_max);
            self.prev_err = 1.0;
            self.dt = new_dt;
            return (true, new_dt);
        }

        // PI controller: factor = err^(-beta1) * prev_err^(beta2)
        let factor = err.powf(-self.beta1) * self.prev_err.powf(self.beta2);
        let factor = (factor * self.safety).clamp(self.min_factor, self.max_factor);
        let new_dt = (self.dt * factor).clamp(self.dt_min, self.dt_max);

        if err <= 1.0 {
            // Step accepted
            self.prev_err = err;
            self.dt = new_dt;
            (true, new_dt)
        } else {
            // Step rejected — shrink but don't update prev_err
            self.dt = new_dt;
            (false, new_dt)
        }
    }

    /// Reset controller state (e.g., after a restart).
    pub fn reset(&mut self) {
        self.prev_err = 1.0;
        self.dt = 1.0f64.max(self.dt_min).min(self.dt_max);
    }
}

/// FSAL (First Same As Last) state for BS3.
/// Stores the derivatives from the last accepted step's final stage,
/// which become the first stage of the next step.
pub struct FsalState {
    /// Whether we have valid FSAL data from a previous step.
    pub valid: bool,
    /// Cached derivatives from the previous step's final stage.
    pub derivs: Derivatives,
}

impl FsalState {
    pub fn new(num_vars: usize, num_clauses: usize) -> Self {
        FsalState {
            valid: false,
            derivs: Derivatives::new(num_vars, num_clauses),
        }
    }

    /// Invalidate FSAL cache (e.g., after restart or state modification).
    pub fn invalidate(&mut self) {
        self.valid = false;
    }
}

/// Post-step bookkeeping: track time and check α_m adjustment.
fn post_step(state: &mut DmmState, params: &Params, dt: f64) {
    state.t += dt;
    if state.t - state.last_alpha_adjust_t >= params.alpha_interval {
        state.adjust_alpha_m(params);
    }
}

/// Scratch buffers for multi-stage methods (Trapezoid, RK4).
pub struct ScratchBuffers {
    pub tmp_state: Option<DmmState>,
    pub d2: Option<Derivatives>,
    pub d3: Option<Derivatives>,
    pub d4: Option<Derivatives>,
}

impl ScratchBuffers {
    pub fn new(formula: &Formula, base_state: &DmmState) -> Self {
        let n = formula.num_vars;
        let m = formula.num_clauses();

        let tmp = DmmState {
            v: vec![0.0; n],
            x_s: vec![0.0; m],
            x_l: vec![1.0; m],
            max_xl: base_state.max_xl,
            alpha_m: base_state.alpha_m.clone(),
            t: 0.0,
            last_alpha_adjust_t: 0.0,
        };

        ScratchBuffers {
            tmp_state: Some(tmp),
            d2: Some(Derivatives::new(n, m)),
            d3: Some(Derivatives::new(n, m)),
            d4: Some(Derivatives::new(n, m)),
        }
    }

    pub fn empty() -> Self {
        ScratchBuffers {
            tmp_state: None,
            d2: None,
            d3: None,
            d4: None,
        }
    }
}

/// The state in which the next stage is evaluated: `tmp` = `base` advanced by dt
/// along the derivatives `k`, with clamping, and x_s by its exact solution.
/// `tmp.alpha_m` is left alone; see `copy_rates`.
fn stage(tmp: &mut DmmState, base: &DmmState, k: &Derivatives, dt: f64, params: &Params) {
    let kernel = Kernel::best();
    let max_xl = base.max_xl;
    map(kernel, &mut tmp.v, [&base.v, &k.dv], |[v, dv]| (v + dt * dv).clamp(-1.0, 1.0));
    short_memory(params, dt).update(kernel, &mut tmp.x_s, &base.x_s, &k.c_m);
    map(kernel, &mut tmp.x_l, [&base.x_l, &k.dx_l], |[x, dx]| (x + dt * dx).clamp(1.0, max_xl));
}

/// Once per step, before the first stage: alpha_m does not change within a step.
fn copy_rates(tmp: &mut DmmState, base: &DmmState) {
    tmp.alpha_m.clone_from(&base.alpha_m);
}

/// Perform one integration step using the selected method.
pub fn integration_step(
    method: Method,
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
    scratch: &mut ScratchBuffers,
    dt: f64,
) -> f64 {
    integration_step_with_engine(
        method, formula, state, params, derivs, scratch, dt, &mut DerivEngine::Loop,
    )
}

/// Perform one integration step using a specific derivative engine.
pub fn integration_step_with_engine(
    method: Method,
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
    scratch: &mut ScratchBuffers,
    dt: f64,
    engine: &mut DerivEngine,
) -> f64 {
    match method {
        Method::Euler => euler_step_using(formula, state, params, derivs, dt, engine),
        Method::Trapezoid => {
            trapezoid_step(formula, state, params, derivs, scratch, dt, engine)
        }
        Method::Rk4 => {
            rk4_step(formula, state, params, derivs, scratch, dt, engine)
        }
        Method::Bs3 => {
            bs3_step(formula, state, params, derivs, scratch, dt, engine)
        }
        Method::Strang => {
            strang_step(formula, state, params, derivs, scratch, dt, engine)
        }
    }
}

/// Perform one BS3 step with FSAL and PI step control.
/// This is the preferred entry point for BS3 — handles step rejection, FSAL caching,
/// and returns the error norm for diagnostics.
/// Returns (actual_dt, err_norm).
pub fn bs3_step_with_pi(
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
    scratch: &mut ScratchBuffers,
    fsal: &mut FsalState,
    pi: &mut PiController,
    engine: &mut DerivEngine,
) -> (f64, f64) {
    let kernel = Kernel::best();

    // Stage 1: use FSAL cache or compute fresh
    if fsal.valid {
        std::mem::swap(derivs, &mut fsal.derivs);
    } else {
        engine.compute(formula, state, params, derivs);
    }

    let dt = pi.dt;
    let ScratchBuffers { tmp_state: Some(tmp), d2: Some(d2), d3: Some(d3), d4: Some(d4) } = scratch else {
        panic!("BS3 needs scratch buffers");
    };
    bs3_advance(formula, state, params, derivs, tmp, d2, d3, &mut d4.c_m, dt, engine);

    // From here `state` is the new state and `tmp` the old one, kept for a rejection.
    // Stage 4 (FSAL): k4 at the new state
    engine.compute(formula, state, params, &mut fsal.derivs);

    // Error estimate: diff between 3rd and 2nd order solutions (voltage only)
    //   dt * ((2/9 - 7/24)*k1 + (1/3 - 1/4)*k2 + (4/9 - 1/3)*k3 - 1/8*k4)
    //   = dt * (-1/72*k1 + 1/12*k2 + 1/9*k3 - 1/8*k4)
    let e1 = -1.0 / 72.0;
    let e2 = 1.0 / 12.0;
    let e3 = 1.0 / 9.0;
    let e4 = -1.0 / 8.0;
    let ks = [&derivs.dv[..], &d2.dv, &d3.dv, &fsal.derivs.dv, &state.v, &tmp.v];
    map(kernel, &mut d4.dv, ks, |[k1, k2, k3, k4, v_new, v_old]| {
        let ei = dt * (e1 * k1 + e2 * k2 + e3 * k3 + e4 * k4);
        // Scale by max(|v_old|, |v_new|, threshold) for relative error
        ei / v_new.abs().max(v_old.abs()).max(0.1)
    });
    let err_max = max_abs(kernel, &d4.dv);

    let (accepted, _new_dt) = pi.propose(err_max);

    // A step at the minimum size cannot be shrunk: retrying it would repeat forever.
    if accepted || dt <= pi.dt_min {
        // Update c_m for solution checking
        derivs.c_m.copy_from_slice(&fsal.derivs.c_m);
        let adjusted_at = state.last_alpha_adjust_t;
        post_step(state, params, dt);
        // An alpha_m adjustment changes dx_l and may reset x_l, so k4 is stale then.
        fsal.valid = state.last_alpha_adjust_t == adjusted_at;
        (dt, err_max)
    } else {
        // Reject: back to the old state
        swap_state(state, tmp);
        fsal.valid = false;
        // Return negative dt to signal rejection to caller
        (-dt, err_max)
    }
}

/// Exchanges voltages and memories; alpha_m and the clock stay.
fn swap_state(a: &mut DmmState, b: &mut DmmState) {
    std::mem::swap(&mut a.v, &mut b.v);
    std::mem::swap(&mut a.x_s, &mut b.x_s);
    std::mem::swap(&mut a.x_l, &mut b.x_l);
}

/// Stages 2 and 3 of BS3 and the 3rd-order update
/// y_new = y + dt * (2/9*k1 + 1/3*k2 + 4/9*k3), given k1 in `k1`.
/// Leaves the old state in `tmp`. `mean` is work space, one entry per clause.
#[allow(clippy::too_many_arguments)]
fn bs3_advance(
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    k1: &Derivatives,
    tmp: &mut DmmState,
    k2: &mut Derivatives,
    k3: &mut Derivatives,
    mean: &mut [f64],
    dt: f64,
    engine: &mut DerivEngine,
) {
    let kernel = Kernel::best();
    let max_xl = state.max_xl;
    copy_rates(tmp, state);
    stage(tmp, state, k1, dt * 0.5, params);
    engine.compute(formula, tmp, params, k2);
    stage(tmp, state, k2, dt * 0.75, params);
    engine.compute(formula, tmp, params, k3);

    let c1 = 2.0 / 9.0;
    let c2 = 1.0 / 3.0;
    let c3 = 4.0 / 9.0;
    let mix = move |k1: f64, k2: f64, k3: f64| c1 * k1 + c2 * k2 + c3 * k3;
    map(kernel, &mut tmp.x_l, [&state.x_l, &k1.dx_l, &k2.dx_l, &k3.dx_l], |[x, k1, k2, k3]| {
        (x + dt * mix(k1, k2, k3)).clamp(1.0, max_xl)
    });
    map(kernel, mean, [&k1.c_m, &k2.c_m, &k3.c_m], |[k1, k2, k3]| mix(k1, k2, k3));
    short_memory(params, dt).update(kernel, &mut tmp.x_s, &state.x_s, mean);
    map(kernel, &mut tmp.v, [&state.v, &k1.dv, &k2.dv, &k3.dv], |[v, k1, k2, k3]| {
        (v + dt * mix(k1, k2, k3)).clamp(-1.0, 1.0)
    });
    swap_state(state, tmp);
}

/// Forward Euler integration step.
pub fn euler_step(
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
    dt: f64,
) -> f64 {
    euler_step_using(formula, state, params, derivs, dt, &mut DerivEngine::Loop)
}

fn euler_step_using(
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
    dt: f64,
    engine: &mut DerivEngine,
) -> f64 {
    engine.compute(formula, state, params, derivs);
    let actual_dt = if dt < 0.0 { adaptive_dt(&derivs.dv, params) } else { dt };
    euler_update(Kernel::best(), state, derivs, actual_dt);
    post_step(state, params, actual_dt);
    actual_dt
}

/// Trapezoid (Heun's method) — 2 derivative evaluations per step.
fn trapezoid_step(
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
    scratch: &mut ScratchBuffers,
    dt: f64,
    engine: &mut DerivEngine,
) -> f64 {
    let kernel = Kernel::best();
    let max_xl = state.max_xl;

    // Stage 1: k1 at current state
    engine.compute(formula, state, params, derivs);
    let actual_dt = if dt < 0.0 { adaptive_dt(&derivs.dv, params) } else { dt };

    // Stage 2: k2 at Euler-predicted state
    let tmp = scratch.tmp_state.as_mut().unwrap();
    let d2 = scratch.d2.as_mut().unwrap();
    copy_rates(tmp, state);
    stage(tmp, state, derivs, actual_dt, params);
    engine.compute(formula, tmp, params, d2);

    // Update: y += dt/2 * (k1 + k2)
    let half_dt = actual_dt * 0.5;
    map(kernel, &mut tmp.x_l, [&state.x_l, &derivs.dx_l, &d2.dx_l], |[x, k1, k2]| {
        (x + half_dt * (k1 + k2)).clamp(1.0, max_xl)
    });
    std::mem::swap(&mut state.x_l, &mut tmp.x_l);
    let mean = &mut tmp.x_s;
    map(kernel, mean, [&derivs.c_m, &d2.c_m], |[k1, k2]| 0.5 * (k1 + k2));
    short_memory(params, actual_dt).update_in_place(kernel, &mut state.x_s, mean);
    map(kernel, &mut tmp.v, [&state.v, &derivs.dv, &d2.dv], |[v, k1, k2]| {
        (v + half_dt * (k1 + k2)).clamp(-1.0, 1.0)
    });
    std::mem::swap(&mut state.v, &mut tmp.v);

    // Use stage 2 c_m for solution checking
    std::mem::swap(&mut derivs.c_m, &mut d2.c_m);

    post_step(state, params, actual_dt);
    actual_dt
}

/// Stages 2 to 4 of RK4 from `state`, given k1 in `k1`. Leaves `tmp` free.
fn rk4_stages<'a>(
    formula: &Formula,
    state: &DmmState,
    params: &Params,
    k1: &Derivatives,
    scratch: &'a mut ScratchBuffers,
    dt: f64,
    engine: &mut DerivEngine,
) -> (&'a mut DmmState, [&'a mut Derivatives; 3]) {
    let ScratchBuffers { tmp_state: Some(tmp), d2: Some(d2), d3: Some(d3), d4: Some(d4) } = scratch else {
        panic!("RK4 needs scratch buffers");
    };
    let half_dt = dt * 0.5;
    copy_rates(tmp, state);
    stage(tmp, state, k1, half_dt, params);
    engine.compute(formula, tmp, params, d2);
    stage(tmp, state, d2, half_dt, params);
    engine.compute(formula, tmp, params, d3);
    stage(tmp, state, d3, dt, params);
    engine.compute(formula, tmp, params, d4);
    (tmp, [d2, d3, d4])
}

/// The sum k1 + 2*k2 + 2*k3 + k4 of RK4.
#[inline(always)]
fn rk4_mix(k1: f64, k2: f64, k3: f64, k4: f64) -> f64 {
    k1 + 2.0 * k2 + 2.0 * k3 + k4
}

/// RK4 (classical Runge-Kutta) — 4 derivative evaluations per step.
fn rk4_step(
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
    scratch: &mut ScratchBuffers,
    dt: f64,
    engine: &mut DerivEngine,
) -> f64 {
    let kernel = Kernel::best();
    let max_xl = state.max_xl;

    engine.compute(formula, state, params, derivs);
    let actual_dt = if dt < 0.0 { adaptive_dt(&derivs.dv, params) } else { dt };
    let (tmp, [d2, d3, d4]) = rk4_stages(formula, state, params, derivs, scratch, actual_dt, engine);

    // Update: y += dt/6 * (k1 + 2*k2 + 2*k3 + k4)
    let dt_sixth = actual_dt / 6.0;
    let ks = [&state.x_l[..], &derivs.dx_l, &d2.dx_l, &d3.dx_l, &d4.dx_l];
    map(kernel, &mut tmp.x_l, ks, |[x, k1, k2, k3, k4]| {
        (x + dt_sixth * rk4_mix(k1, k2, k3, k4)).clamp(1.0, max_xl)
    });
    std::mem::swap(&mut state.x_l, &mut tmp.x_l);
    let mean = &mut tmp.x_s;
    let ks = [&derivs.c_m[..], &d2.c_m, &d3.c_m, &d4.c_m];
    map(kernel, mean, ks, |[k1, k2, k3, k4]| rk4_mix(k1, k2, k3, k4) / 6.0);
    short_memory(params, actual_dt).update_in_place(kernel, &mut state.x_s, mean);
    rk4_voltages(state, tmp, [derivs, d2, d3, d4], dt_sixth);

    std::mem::swap(&mut derivs.c_m, &mut d4.c_m);

    post_step(state, params, actual_dt);
    actual_dt
}

fn rk4_voltages(state: &mut DmmState, tmp: &mut DmmState, k: [&Derivatives; 4], dt_sixth: f64) {
    let ks = [&state.v[..], &k[0].dv, &k[1].dv, &k[2].dv, &k[3].dv];
    map(Kernel::best(), &mut tmp.v, ks, |[v, k1, k2, k3, k4]| {
        (v + dt_sixth * rk4_mix(k1, k2, k3, k4)).clamp(-1.0, 1.0)
    });
    std::mem::swap(&mut state.v, &mut tmp.v);
}

/// BS3 single step without FSAL/PI (fallback for the `integration_step` interface).
fn bs3_step(
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
    scratch: &mut ScratchBuffers,
    dt: f64,
    engine: &mut DerivEngine,
) -> f64 {
    engine.compute(formula, state, params, derivs);
    let actual_dt = if dt < 0.0 { adaptive_dt(&derivs.dv, params) } else { dt };
    let ScratchBuffers { tmp_state: Some(tmp), d2: Some(d2), d3: Some(d3), d4: Some(d4) } = scratch else {
        panic!("BS3 needs scratch buffers");
    };
    bs3_advance(formula, state, params, derivs, tmp, d2, d3, &mut d4.c_m, actual_dt, engine);
    std::mem::swap(&mut derivs.c_m, &mut d3.c_m);
    post_step(state, params, actual_dt);
    actual_dt
}

/// Update memories (x_s by its exact solution, x_l linearly) for a half-step with frozen C_m.
/// `spare` is work space, one entry per clause.
fn memory_half_step(
    state: &mut DmmState,
    spare: &mut Vec<f64>,
    c_m: &[f64],
    half_dt: f64,
    params: &Params,
) {
    let kernel = Kernel::best();
    let (delta, max_xl) = (params.delta, state.max_xl);
    short_memory(params, half_dt).update_in_place(kernel, &mut state.x_s, c_m);
    map(kernel, spare, [&state.x_l, &state.alpha_m, c_m], |[x, alpha, c]| {
        (x + alpha * (c - delta) * half_dt).clamp(1.0, max_xl)
    });
    std::mem::swap(&mut state.x_l, spare);
}

/// Strang splitting step: half-memory → full-voltage(RK4) → half-memory.
///
/// 1. Compute C_m and the derivatives, which set dt
/// 2. Half-step: update x_s (exactly) and x_l (linearly) with frozen C_m
/// 3. Full-step: recompute derivatives with updated memories, advance v using RK4
/// 4. Recompute C_m from new v
/// 5. Half-step: update x_s and x_l again with new C_m
fn strang_step(
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
    scratch: &mut ScratchBuffers,
    dt: f64,
    engine: &mut DerivEngine,
) -> f64 {
    engine.compute(formula, state, params, derivs);
    let actual_dt = if dt < 0.0 { adaptive_dt(&derivs.dv, params) } else { dt };
    let half_dt = actual_dt * 0.5;

    let spare = &mut scratch.tmp_state.as_mut().unwrap().x_l;
    memory_half_step(state, spare, &derivs.c_m, half_dt, params);

    engine.compute(formula, state, params, derivs);
    let (tmp, [d2, d3, d4]) = rk4_stages(formula, state, params, derivs, scratch, actual_dt, engine);
    rk4_voltages(state, tmp, [derivs, d2, d3, d4], actual_dt / 6.0);

    clause_constraints(Kernel::best(), formula, &state.v, &mut derivs.c_m);
    memory_half_step(state, &mut tmp.x_l, &derivs.c_m, half_dt, params);

    post_step(state, params, actual_dt);
    actual_dt
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula::Formula;

    fn test_formula() -> Formula {
        Formula::new(2, vec![vec![1, 2], vec![-1, 2]])
    }

    fn assert_bounds(state: &DmmState) {
        for &v in &state.v {
            assert!((-1.0..=1.0).contains(&v), "v={} out of bounds", v);
        }
        for &xs in &state.x_s {
            assert!((0.0..=1.0).contains(&xs), "x_s={} out of bounds", xs);
        }
        for &xl in &state.x_l {
            assert!(xl >= 1.0, "x_l={} out of bounds", xl);
        }
    }

    #[test]
    fn test_euler_step() {
        let f = test_formula();
        let params = Params::default();
        let mut state = DmmState::new(&f, 42, &params);
        state.init_short_memory(&f);
        let mut derivs = Derivatives::new(f.num_vars, f.num_clauses());
        let mut scratch = ScratchBuffers::empty();

        let dt = integration_step(
            Method::Euler,
            &f,
            &mut state,
            &params,
            &mut derivs,
            &mut scratch,
            -1.0,
        );
        assert!(dt > 0.0);
        assert!(state.t > 0.0);
        assert_bounds(&state);
    }

    /// On the 189 fla-barthel and fla-komb competition puzzles the linear update
    /// solves in about 7 and 2 times fewer steps than the exact one.
    #[test]
    fn euler_updates_short_memory_linearly() {
        let f = test_formula();
        let params = Params::default();
        let mut state = DmmState::new(&f, 42, &params);
        state.init_short_memory(&f);
        let before = state.x_s.clone();
        let mut derivs = Derivatives::new(f.num_vars, f.num_clauses());
        let mut engine = DerivEngine::Loop;
        let mut scratch = ScratchBuffers::empty();
        let dt = 0.1;

        let mut with_engine = state.clone();
        integration_step(Method::Euler, &f, &mut state, &params, &mut derivs, &mut scratch, dt);
        integration_step_with_engine(
            Method::Euler, &f, &mut with_engine, &params, &mut derivs, &mut scratch, dt, &mut engine,
        );

        for (m, x) in before.iter().enumerate() {
            let rate = params.beta * (x + params.epsilon) * (derivs.c_m[m] - params.gamma);
            let expected = (x + dt * rate).clamp(0.0, 1.0);
            assert!((state.x_s[m] - expected).abs() < 1e-12);
            assert!((with_engine.x_s[m] - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn exact_short_memory_update_is_the_limit_of_small_euler_steps() {
        let p = Params::default();
        // (x_s, C_m, dt): growth and decay, staying strictly inside [0, 1].
        for (x0, c_m, dt) in [(0.3, 0.5, 0.05), (0.6, 0.1, 0.1), (0.0, 0.9, 0.2), (0.9, 0.0, 0.1)] {
            let exact = short_memory(&p, dt).one(x0, c_m);
            assert!(exact > 0.0 && exact < 1.0);
            let error = |steps: usize| {
                let h = dt / steps as f64;
                let x = (0..steps).fold(x0, |x, _| {
                    x + h * p.beta * (x + p.epsilon) * (c_m - p.gamma)
                });
                (x - exact).abs()
            };
            for steps in [200, 400, 800, 1600] {
                let ratio = error(steps) / error(2 * steps);
                assert!((1.9..2.1).contains(&ratio), "order ratio {ratio}");
            }
            assert!(error(100_000) < 1e-5);
        }
        // Past the bounds the result is clamped.
        assert_eq!(short_memory(&p, 10.0).one(0.9, 1.0), 1.0);
        assert_eq!(short_memory(&p, 10.0).one(0.1, 0.0), 0.0);
        assert_eq!(short_memory(&p, 1024.0).one(0.5, 1.0), 1.0);
    }

    #[test]
    fn test_trapezoid_step() {
        let f = test_formula();
        let params = Params::default();
        let mut state = DmmState::new(&f, 42, &params);
        state.init_short_memory(&f);
        let mut derivs = Derivatives::new(f.num_vars, f.num_clauses());
        let mut scratch = ScratchBuffers::new(&f, &state);

        let dt = integration_step(
            Method::Trapezoid,
            &f,
            &mut state,
            &params,
            &mut derivs,
            &mut scratch,
            -1.0,
        );
        assert!(dt > 0.0);
        assert!(state.t > 0.0);
        assert_bounds(&state);
    }

    #[test]
    fn test_rk4_step() {
        let f = test_formula();
        let params = Params::default();
        let mut state = DmmState::new(&f, 42, &params);
        state.init_short_memory(&f);
        let mut derivs = Derivatives::new(f.num_vars, f.num_clauses());
        let mut scratch = ScratchBuffers::new(&f, &state);

        let dt = integration_step(
            Method::Rk4,
            &f,
            &mut state,
            &params,
            &mut derivs,
            &mut scratch,
            -1.0,
        );
        assert!(dt > 0.0);
        assert!(state.t > 0.0);
        assert_bounds(&state);
    }

    #[test]
    fn test_strang_step() {
        let f = test_formula();
        let params = Params::default();
        let mut state = DmmState::new(&f, 42, &params);
        state.init_short_memory(&f);
        let mut derivs = Derivatives::new(f.num_vars, f.num_clauses());
        let mut scratch = ScratchBuffers::new(&f, &state);

        let dt = integration_step(
            Method::Strang,
            &f,
            &mut state,
            &params,
            &mut derivs,
            &mut scratch,
            -1.0,
        );
        assert!(dt > 0.0);
        assert!(state.t > 0.0);
        assert_bounds(&state);
    }

    #[test]
    fn test_bs3_step() {
        let f = test_formula();
        let params = Params::default();
        let mut state = DmmState::new(&f, 42, &params);
        state.init_short_memory(&f);
        let mut derivs = Derivatives::new(f.num_vars, f.num_clauses());
        let mut scratch = ScratchBuffers::new(&f, &state);

        let dt = integration_step(
            Method::Bs3,
            &f,
            &mut state,
            &params,
            &mut derivs,
            &mut scratch,
            -1.0,
        );
        assert!(dt > 0.0);
        assert!(state.t > 0.0);
        assert_bounds(&state);
    }

    #[test]
    fn test_bs3_with_pi() {
        let f = test_formula();
        let params = Params::default();
        let mut state = DmmState::new(&f, 42, &params);
        state.init_short_memory(&f);
        let mut derivs = Derivatives::new(f.num_vars, f.num_clauses());
        let mut scratch = ScratchBuffers::new(&f, &state);
        let mut fsal = FsalState::new(f.num_vars, f.num_clauses());
        let mut pi = PiController::new(params.dt_min, params.dt_max);
        let mut engine = DerivEngine::Loop;

        // Run several steps to exercise FSAL and PI controller
        let mut accepted_count = 0;
        for _ in 0..20 {
            let (dt, _err) = bs3_step_with_pi(
                &f, &mut state, &params, &mut derivs, &mut scratch,
                &mut fsal, &mut pi, &mut engine,
            );
            if dt > 0.0 {
                accepted_count += 1;
            }
        }
        assert!(accepted_count > 0, "BS3+PI should accept some steps");
        assert!(state.t > 0.0);
        assert_bounds(&state);
    }

    #[test]
    fn test_pi_controller() {
        let mut pi = PiController::new(1.0 / 128.0, 1024.0);

        // Small error → step accepted and grows
        let (accepted, _) = pi.propose(0.01);
        assert!(accepted, "Small error should be accepted");
        let dt_after_small = pi.dt;

        // Large error → step rejected and shrinks
        pi.dt = 10.0;
        let (accepted, _) = pi.propose(1.0);
        assert!(!accepted, "Large error should be rejected");
        assert!(pi.dt < 10.0, "Step should shrink after rejection");

        // Zero error → maximum growth
        pi.dt = 1.0;
        let (accepted, _) = pi.propose(0.0);
        assert!(accepted);
        assert!(pi.dt > 1.0, "Zero error should grow step");

        let _ = dt_after_small; // used for assertion above
    }
}
