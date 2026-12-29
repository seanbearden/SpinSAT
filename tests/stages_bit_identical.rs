//! The integration methods other than Euler must not move a single bit.
//!
//! The module `original` holds the steps of v0.5.22 (src/integrator.rs at
//! 1666471): plain loops with one call of `exp` per clause, copied unchanged
//! but for the names. The solver's versions work on several clauses at once and
//! must follow them bit for bit, on every kernel this CPU can run. (The
//! derivatives inside a step are held to their own reference in
//! `bit_identical.rs`.)

use spinsat::dmm::{clause_constraint, Derivatives, DmmState, Params};
use spinsat::formula::Formula;
use spinsat::integrator::{
    bs3_step_with_pi, integration_step, integration_step_with_engine, DerivEngine, FsalState, Method,
    PiController, ScratchBuffers,
};
use spinsat::kernel::{clause_constraints, Kernel};

#[allow(clippy::all)]
mod original {
    use super::*;

    pub fn adaptive_dt(dv: &[f64], params: &Params) -> f64 {
        let max_dv = dv.iter().fold(0.0f64, |a, x| a.max(x.abs()));
        if max_dv > 0.0 {
            (params.dt_max.min(1.0 / max_dv)).max(params.dt_min)
        } else {
            params.dt_max
        }
    }

    pub fn analytical_xs(x_s: f64, c_m: f64, dt: f64, beta: f64, epsilon: f64, gamma: f64) -> f64 {
        let exponent = beta * (c_m - gamma) * dt;
        ((x_s + epsilon) * exponent.exp() - epsilon).clamp(0.0, 1.0)
    }

    /// Post-step bookkeeping: track time and check α_m adjustment.
    pub fn post_step(state: &mut DmmState, params: &Params, dt: f64) {
        state.t += dt;
        if state.t - state.last_alpha_adjust_t >= params.alpha_interval {
            state.adjust_alpha_m(params);
        }
    }

    /// Set tmp_state = base_state + dt * derivatives, with clamping.
    /// Uses analytical x_s update (exact solution with C_m frozen) instead of Euler step.
    pub fn set_tmp_state(
        tmp: &mut DmmState,
        base: &DmmState,
        dv: &[f64],
        c_m: &[f64],
        dx_l: &[f64],
        dt: f64,
        params: &Params,
    ) {
        for i in 0..base.v.len() {
            tmp.v[i] = (base.v[i] + dt * dv[i]).clamp(-1.0, 1.0);
        }
        for i in 0..base.x_s.len() {
            tmp.x_s[i] =
                analytical_xs(base.x_s[i], c_m[i], dt, params.beta, params.epsilon, params.gamma);
        }
        for i in 0..base.x_l.len() {
            tmp.x_l[i] = (base.x_l[i] + dt * dx_l[i]).clamp(1.0, base.max_xl);
        }
        // Copy alpha_m from base (it doesn't change during intermediate steps)
        tmp.alpha_m.clear();
        tmp.alpha_m.extend_from_slice(&base.alpha_m);
    }

    pub fn set_tmp_v_only(tmp: &mut DmmState, base: &DmmState, dv: &[f64], dt: f64) {
        for i in 0..base.v.len() {
            tmp.v[i] = (base.v[i] + dt * dv[i]).clamp(-1.0, 1.0);
        }
    }

    pub fn trapezoid_step(
        formula: &Formula,
        state: &mut DmmState,
        params: &Params,
        derivs: &mut Derivatives,
        scratch: &mut ScratchBuffers,
        dt: f64,
        engine: &mut DerivEngine,
    ) -> f64 {
        let m = formula.num_clauses();
        let n = formula.num_vars;

        engine.compute(formula, state, params, derivs);
        let actual_dt = if dt < 0.0 {
            adaptive_dt(&derivs.dv, params)
        } else {
            dt
        };

        let tmp = scratch.tmp_state.as_mut().unwrap();
        set_tmp_state(tmp, state, &derivs.dv, &derivs.c_m, &derivs.dx_l, actual_dt, params);
        let d2 = scratch.d2.as_mut().unwrap();
        engine.compute(formula, tmp, params, d2);

        let half_dt = actual_dt * 0.5;
        for i in 0..m {
            state.x_l[i] =
                (state.x_l[i] + half_dt * (derivs.dx_l[i] + d2.dx_l[i])).clamp(1.0, state.max_xl);
        }
        for i in 0..m {
            let avg_cm = 0.5 * (derivs.c_m[i] + d2.c_m[i]);
            state.x_s[i] = analytical_xs(
                state.x_s[i],
                avg_cm,
                actual_dt,
                params.beta,
                params.epsilon,
                params.gamma,
            );
        }
        for i in 0..n {
            state.v[i] = (state.v[i] + half_dt * (derivs.dv[i] + d2.dv[i])).clamp(-1.0, 1.0);
        }
        derivs.c_m.copy_from_slice(&d2.c_m);
        post_step(state, params, actual_dt);
        actual_dt
    }

    pub fn rk4_step(
        formula: &Formula,
        state: &mut DmmState,
        params: &Params,
        derivs: &mut Derivatives,
        scratch: &mut ScratchBuffers,
        dt: f64,
        engine: &mut DerivEngine,
    ) -> f64 {
        let m = formula.num_clauses();
        let n = formula.num_vars;

        engine.compute(formula, state, params, derivs);
        let actual_dt = if dt < 0.0 {
            adaptive_dt(&derivs.dv, params)
        } else {
            dt
        };

        let half_dt = actual_dt * 0.5;
        let tmp = scratch.tmp_state.as_mut().unwrap();

        set_tmp_state(tmp, state, &derivs.dv, &derivs.c_m, &derivs.dx_l, half_dt, params);
        let d2 = scratch.d2.as_mut().unwrap();
        engine.compute(formula, tmp, params, d2);

        set_tmp_state(tmp, state, &d2.dv, &d2.c_m, &d2.dx_l, half_dt, params);
        let d3 = scratch.d3.as_mut().unwrap();
        engine.compute(formula, tmp, params, d3);

        set_tmp_state(tmp, state, &d3.dv, &d3.c_m, &d3.dx_l, actual_dt, params);
        let d4 = scratch.d4.as_mut().unwrap();
        engine.compute(formula, tmp, params, d4);

        let dt_sixth = actual_dt / 6.0;
        for i in 0..m {
            let dx = derivs.dx_l[i] + 2.0 * d2.dx_l[i] + 2.0 * d3.dx_l[i] + d4.dx_l[i];
            state.x_l[i] = (state.x_l[i] + dt_sixth * dx).clamp(1.0, state.max_xl);
        }
        for i in 0..m {
            let avg_cm = (derivs.c_m[i] + 2.0 * d2.c_m[i] + 2.0 * d3.c_m[i] + d4.c_m[i]) / 6.0;
            state.x_s[i] = analytical_xs(
                state.x_s[i],
                avg_cm,
                actual_dt,
                params.beta,
                params.epsilon,
                params.gamma,
            );
        }
        for i in 0..n {
            let dx = derivs.dv[i] + 2.0 * d2.dv[i] + 2.0 * d3.dv[i] + d4.dv[i];
            state.v[i] = (state.v[i] + dt_sixth * dx).clamp(-1.0, 1.0);
        }
        derivs.c_m.copy_from_slice(&d4.c_m);
        post_step(state, params, actual_dt);
        actual_dt
    }

    /// BS3 single step with engine (fallback for integration_step interface).
    pub fn bs3_step(
        formula: &Formula,
        state: &mut DmmState,
        params: &Params,
        derivs: &mut Derivatives,
        scratch: &mut ScratchBuffers,
        dt: f64,
        engine: &mut DerivEngine,
    ) -> f64 {
        let m = formula.num_clauses();
        let n = formula.num_vars;

        engine.compute(formula, state, params, derivs);
        let actual_dt = if dt < 0.0 {
            adaptive_dt(&derivs.dv, params)
        } else {
            dt
        };

        let tmp = scratch.tmp_state.as_mut().unwrap();

        let half_dt = actual_dt * 0.5;
        set_tmp_state(tmp, state, &derivs.dv, &derivs.c_m, &derivs.dx_l, half_dt, params);
        let d2 = scratch.d2.as_mut().unwrap();
        engine.compute(formula, tmp, params, d2);

        let three_quarter_dt = actual_dt * 0.75;
        set_tmp_v_only(tmp, state, &d2.dv, three_quarter_dt);
        for i in 0..m {
            tmp.x_s[i] =
                analytical_xs(state.x_s[i], d2.c_m[i], three_quarter_dt, params.beta, params.epsilon, params.gamma);
        }
        for i in 0..m {
            tmp.x_l[i] = (state.x_l[i] + three_quarter_dt * d2.dx_l[i]).clamp(1.0, state.max_xl);
        }
        let d3 = scratch.d3.as_mut().unwrap();
        engine.compute(formula, tmp, params, d3);

        let c1 = 2.0 / 9.0;
        let c2 = 1.0 / 3.0;
        let c3 = 4.0 / 9.0;

        for i in 0..m {
            let dx = c1 * derivs.dx_l[i] + c2 * d2.dx_l[i] + c3 * d3.dx_l[i];
            state.x_l[i] = (state.x_l[i] + actual_dt * dx).clamp(1.0, state.max_xl);
        }
        for i in 0..m {
            let avg_cm = c1 * derivs.c_m[i] + c2 * d2.c_m[i] + c3 * d3.c_m[i];
            state.x_s[i] = analytical_xs(
                state.x_s[i], avg_cm, actual_dt, params.beta, params.epsilon, params.gamma,
            );
        }
        for i in 0..n {
            let dx = c1 * derivs.dv[i] + c2 * d2.dv[i] + c3 * d3.dv[i];
            state.v[i] = (state.v[i] + actual_dt * dx).clamp(-1.0, 1.0);
        }

        derivs.c_m.copy_from_slice(&d3.c_m);
        post_step(state, params, actual_dt);
        actual_dt
    }

    pub fn compute_all_cm(formula: &Formula, v: &[f64], c_m: &mut [f64]) {
        for m in 0..formula.num_clauses() {
            c_m[m] = clause_constraint(formula, m, v);
        }
    }

    pub fn memory_half_step(state: &mut DmmState, c_m: &[f64], half_dt: f64, params: &Params) {
        let m = c_m.len();
        for i in 0..m {
            state.x_s[i] = analytical_xs(
                state.x_s[i], c_m[i], half_dt, params.beta, params.epsilon, params.gamma,
            );
        }
        for i in 0..m {
            let dx_l = state.alpha_m[i] * (c_m[i] - params.delta);
            state.x_l[i] = (state.x_l[i] + dx_l * half_dt).clamp(1.0, state.max_xl);
        }
    }

    /// Strang splitting step with pluggable derivative engine.
    pub fn strang_step(
        formula: &Formula,
        state: &mut DmmState,
        params: &Params,
        derivs: &mut Derivatives,
        scratch: &mut ScratchBuffers,
        dt: f64,
        engine: &mut DerivEngine,
    ) -> f64 {
        let n = formula.num_vars;

        // Step 1: Compute C_m and derivatives
        engine.compute(formula, state, params, derivs);
        let actual_dt = if dt < 0.0 {
            adaptive_dt(&derivs.dv, params)
        } else {
            dt
        };
        let half_dt = actual_dt * 0.5;

        // Step 2: Half-step memories with frozen C_m
        memory_half_step(state, &derivs.c_m, half_dt, params);

        // Step 3: Full-step voltages using RK4 with updated memories
        engine.compute(formula, state, params, derivs);
        let tmp = scratch.tmp_state.as_mut().unwrap();

        set_tmp_state(tmp, state, &derivs.dv, &derivs.c_m, &derivs.dx_l, half_dt, params);
        let d2 = scratch.d2.as_mut().unwrap();
        engine.compute(formula, tmp, params, d2);

        set_tmp_state(tmp, state, &d2.dv, &d2.c_m, &d2.dx_l, half_dt, params);
        let d3 = scratch.d3.as_mut().unwrap();
        engine.compute(formula, tmp, params, d3);

        set_tmp_state(tmp, state, &d3.dv, &d3.c_m, &d3.dx_l, actual_dt, params);
        let d4 = scratch.d4.as_mut().unwrap();
        engine.compute(formula, tmp, params, d4);

        let dt_sixth = actual_dt / 6.0;
        for i in 0..n {
            let dx = derivs.dv[i] + 2.0 * d2.dv[i] + 2.0 * d3.dv[i] + d4.dv[i];
            state.v[i] = (state.v[i] + dt_sixth * dx).clamp(-1.0, 1.0);
        }

        // Step 4: Recompute C_m from new voltages
        compute_all_cm(formula, &state.v, &mut derivs.c_m);

        // Step 5: Half-step memories with new C_m
        memory_half_step(state, &derivs.c_m, half_dt, params);

        post_step(state, params, actual_dt);
        actual_dt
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
        let m = formula.num_clauses();
        let n = formula.num_vars;

        // Stage 1: use FSAL cache or compute fresh
        if fsal.valid {
            // Copy cached FSAL derivs into derivs
            derivs.dv.copy_from_slice(&fsal.derivs.dv);
            derivs.dx_s.copy_from_slice(&fsal.derivs.dx_s);
            derivs.dx_l.copy_from_slice(&fsal.derivs.dx_l);
            derivs.c_m.copy_from_slice(&fsal.derivs.c_m);
        } else {
            engine.compute(formula, state, params, derivs);
        }

        let dt = pi.dt;
        let tmp = scratch.tmp_state.as_mut().unwrap();

        // Stage 2: k2 at y + dt/2 * k1
        let half_dt = dt * 0.5;
        set_tmp_state(tmp, state, &derivs.dv, &derivs.c_m, &derivs.dx_l, half_dt, params);
        let d2 = scratch.d2.as_mut().unwrap();
        engine.compute(formula, tmp, params, d2);

        // Stage 3: k3 at y + 3/4*dt * k2
        let three_quarter_dt = dt * 0.75;
        set_tmp_v_only(tmp, state, &d2.dv, three_quarter_dt);
        for i in 0..m {
            tmp.x_s[i] =
                analytical_xs(state.x_s[i], d2.c_m[i], three_quarter_dt, params.beta, params.epsilon, params.gamma);
        }
        for i in 0..m {
            tmp.x_l[i] = (state.x_l[i] + three_quarter_dt * d2.dx_l[i]).clamp(1.0, state.max_xl);
        }
        let d3 = scratch.d3.as_mut().unwrap();
        engine.compute(formula, tmp, params, d3);

        // 3rd-order solution: y_new = y + dt * (2/9*k1 + 1/3*k2 + 4/9*k3)
        // Compute error estimate: err = y_3rd - y_2nd
        //   = dt * ((2/9 - 7/24)*k1 + (1/3 - 1/4)*k2 + (4/9 - 1/3)*k3 - 1/8*k4)
        //   = dt * (-1/72*k1 + 1/12*k2 + 1/9*k3 - 1/8*k4)
        // But we need k4 first, which requires the 3rd-order state.

        // Apply 3rd-order update to get new state
        let c1 = 2.0 / 9.0;
        let c2 = 1.0 / 3.0;
        let c3 = 4.0 / 9.0;

        // Save old state for potential rejection
        let v_old: Vec<f64> = state.v.clone();
        let xs_old: Vec<f64> = state.x_s.clone();
        let xl_old: Vec<f64> = state.x_l.clone();
        let t_old = state.t;

        for i in 0..m {
            let dx = c1 * derivs.dx_l[i] + c2 * d2.dx_l[i] + c3 * d3.dx_l[i];
            state.x_l[i] = (state.x_l[i] + dt * dx).clamp(1.0, state.max_xl);
        }
        for i in 0..m {
            let avg_cm = c1 * derivs.c_m[i] + c2 * d2.c_m[i] + c3 * d3.c_m[i];
            state.x_s[i] = analytical_xs(
                state.x_s[i], avg_cm, dt, params.beta, params.epsilon, params.gamma,
            );
        }
        for i in 0..n {
            let dx = c1 * derivs.dv[i] + c2 * d2.dv[i] + c3 * d3.dv[i];
            state.v[i] = (state.v[i] + dt * dx).clamp(-1.0, 1.0);
        }

        // Stage 4 (FSAL): k4 at the new state
        engine.compute(formula, state, params, &mut fsal.derivs);

        // Error estimate: diff between 3rd and 2nd order solutions (voltage only)
        // err = dt * (-1/72*k1 + 1/12*k2 + 1/9*k3 - 1/8*k4)
        let e1 = -1.0 / 72.0;
        let e2 = 1.0 / 12.0;
        let e3 = 1.0 / 9.0;
        let e4 = -1.0 / 8.0;

        let mut err_max: f64 = 0.0;
        for i in 0..n {
            let ei = dt * (e1 * derivs.dv[i] + e2 * d2.dv[i] + e3 * d3.dv[i] + e4 * fsal.derivs.dv[i]);
            // Scale by max(|v_old|, |v_new|, threshold) for relative error
            let scale = state.v[i].abs().max(v_old[i].abs()).max(0.1);
            let rel_err = (ei / scale).abs();
            if rel_err > err_max {
                err_max = rel_err;
            }
        }

        let (accepted, _new_dt) = pi.propose(err_max);

        // A step at the minimum size cannot be shrunk: retrying it would repeat forever.
        if accepted || dt <= params.dt_min {
            // Update c_m for solution checking
            derivs.c_m.copy_from_slice(&fsal.derivs.c_m);
            let adjusted_at = state.last_alpha_adjust_t;
            post_step(state, params, dt);
            // An alpha_m adjustment changes dx_l and may reset x_l, so k4 is stale then.
            fsal.valid = state.last_alpha_adjust_t == adjusted_at;
            (dt, err_max)
        } else {
            // Reject: restore old state
            state.v.copy_from_slice(&v_old);
            state.x_s.copy_from_slice(&xs_old);
            state.x_l.copy_from_slice(&xl_old);
            state.t = t_old;
            fsal.valid = false;
            // Return negative dt to signal rejection to caller
            (-dt, err_max)
        }
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// `m` random clauses of `widths` literals each, all true under one assignment.
fn planted(n: usize, m: usize, widths: &[usize], seed: u64) -> Formula {
    let mut rng = Rng(seed);
    let hidden: Vec<bool> = (0..n).map(|_| rng.next() % 2 == 0).collect();
    let mut clauses = Vec::new();
    while clauses.len() < m {
        let k = widths[rng.next() as usize % widths.len()];
        let mut vars: Vec<usize> = Vec::new();
        while vars.len() < k {
            let v = rng.next() as usize % n;
            if !vars.contains(&v) {
                vars.push(v);
            }
        }
        let clause: Vec<i32> =
            vars.iter().map(|&v| if rng.next() % 2 == 0 { v as i32 + 1 } else { -(v as i32 + 1) }).collect();
        if clause.iter().any(|&l| hidden[l.unsigned_abs() as usize - 1] == (l > 0)) {
            clauses.push(clause);
        }
    }
    Formula::new(n, clauses)
}

struct Run {
    state: DmmState,
    derivs: Derivatives,
    scratch: ScratchBuffers,
    fsal: FsalState,
    pi: PiController,
    engine: DerivEngine,
}

impl Run {
    fn new(formula: &Formula, params: &Params, max_xl: Option<f64>) -> Run {
        let mut state = DmmState::new(formula, 5, params);
        state.init_short_memory(formula);
        state.max_xl = max_xl.unwrap_or(state.max_xl);
        Run {
            derivs: Derivatives::new(formula.num_vars, formula.num_clauses()),
            scratch: ScratchBuffers::new(formula, &state),
            fsal: FsalState::new(formula.num_vars, formula.num_clauses()),
            pi: PiController::new(params.dt_min, params.dt_max),
            engine: DerivEngine::Loop,
            state,
        }
    }
}

fn assert_same(want: &Run, got: &Run, what: &str) {
    let (a, b) = (&want.state, &got.state);
    for (name, x, y) in [
        ("v", &a.v, &b.v),
        ("x_s", &a.x_s, &b.x_s),
        ("x_l", &a.x_l, &b.x_l),
        ("alpha_m", &a.alpha_m, &b.alpha_m),
        ("c_m", &want.derivs.c_m, &got.derivs.c_m),
    ] {
        assert_eq!(x.len(), y.len(), "{what}: {name}");
        for (i, (x, y)) in x.iter().zip(y).enumerate() {
            assert_eq!(x.to_bits(), y.to_bits(), "{what}: {name}[{i}] {x} {y}");
        }
    }
    assert_eq!(a.t.to_bits(), b.t.to_bits(), "{what}: t");
    assert_eq!(a.last_alpha_adjust_t.to_bits(), b.last_alpha_adjust_t.to_bits(), "{what}: adjusted at");
}

/// `None` is BS3 with its step controller, the one a solve uses.
const METHODS: [Option<Method>; 5] =
    [Some(Method::Trapezoid), Some(Method::Rk4), Some(Method::Bs3), Some(Method::Strang), None];

/// One step of `run` with the original code or the solver's; returns dt and,
/// for BS3 with its controller, the error estimate.
fn step(run: &mut Run, method: Option<Method>, f: &Formula, p: &Params, dt: f64, new: bool) -> (f64, f64) {
    let Run { state: s, derivs: d, scratch: b, fsal, pi, engine: e } = run;
    let dt = match (method, new) {
        (None, true) => return bs3_step_with_pi(f, s, p, d, b, fsal, pi, e),
        (None, false) => return original::bs3_step_with_pi(f, s, p, d, b, fsal, pi, e),
        (Some(m), true) if s.t == 0.0 => integration_step(m, f, s, p, d, b, dt),
        (Some(m), true) => integration_step_with_engine(m, f, s, p, d, b, dt, e),
        (Some(Method::Trapezoid), false) => original::trapezoid_step(f, s, p, d, b, dt, e),
        (Some(Method::Rk4), false) => original::rk4_step(f, s, p, d, b, dt, e),
        (Some(Method::Bs3), false) => original::bs3_step(f, s, p, d, b, dt, e),
        (Some(Method::Strang), false) => original::strang_step(f, s, p, d, b, dt, e),
        (Some(Method::Euler), false) => unreachable!("covered by bit_identical.rs"),
    };
    (dt, 0.0)
}

fn follow_the_original() {
    // Sizes that leave remainders after blocks of eight and four, one with
    // clauses of other widths, and one of the size the solver is entered with.
    let formulas = [
        ("61 variables", planted(61, 263, &[3], 1), 3000),
        ("mixed widths", planted(40, 171, &[1, 2, 3, 3, 3, 3, 5], 2), 3000),
        ("one clause", planted(3, 1, &[3], 3), 300),
        ("500 variables", planted(500, 2150, &[3], 4), 400),
    ];
    let usual = || Params { zeta: 1e-2, ..Params::default() };
    let settings = [
        ("usual", usual(), None, -1.0),
        // A short cycle and a low ceiling: alpha_m changes and x_l is reset often.
        ("restless memory", Params { alpha_interval: 0.5, ..usual() }, Some(30.0), -1.0),
        ("skipping", Params { activity_threshold: 0.01, ..usual() }, None, -1.0),
        // beta * dt = 1000 takes the exponent past where the block code hands over.
        ("fixed huge step", Params { dt_max: 100.0, ..usual() }, None, 50.0),
    ];
    let mut rejected = 0;
    for (size, formula, steps) in &formulas {
        for (setting, params, max_xl, dt) in &settings {
            for method in METHODS {
                let mut want = Run::new(formula, params, *max_xl);
                let mut got = Run::new(formula, params, *max_xl);
                if *dt > 0.0 {
                    (want.pi.dt, got.pi.dt) = (*dt, *dt);
                }
                for k in 0..*steps {
                    let a = step(&mut want, method, formula, params, *dt, false);
                    let b = step(&mut got, method, formula, params, *dt, true);
                    let what = format!("{size}, {setting}, {method:?}, step {k}");
                    assert_eq!((a.0.to_bits(), a.1.to_bits()), (b.0.to_bits(), b.1.to_bits()), "{what}: dt");
                    assert_same(&want, &got, &what);
                    rejected += usize::from(a.0 < 0.0);
                }
            }
        }
    }
    assert!(rejected >= 50, "only {rejected} rejected steps: that path was hardly tested");
}

/// The kernel is chosen once per process, so each one gets its own.
#[test]
fn every_method_follows_the_original_on_every_kernel() {
    const CHILD: &str = "SPINSAT_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return follow_the_original();
    }
    let mut children = Vec::new();
    for kernel in Kernel::available() {
        for reads in ["gather", "loads"] {
            if matches!(kernel, Kernel::Scalar | Kernel::Neon) && reads == "loads" {
                continue; // these kernels have only one way
            }
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "every_method_follows_the_original_on_every_kernel"])
                .env(CHILD, "1")
                .env("SPINSAT_KERNEL", kernel.name())
                .env("SPINSAT_READS", reads)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            children.push((kernel.name(), reads, child));
        }
    }
    for (kernel, reads, child) in children {
        let out = child.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && text.contains("1 passed"), "{kernel}, {reads}:\n{text}");
    }
}

#[test]
fn all_clause_constraints_at_once_are_those_of_one_clause() {
    let mut rng = Rng(8);
    let cases = [
        (30, 200, &[3][..]),
        (30, 203, &[3]),
        (30, 5, &[3]),
        (25, 150, &[1, 2, 3, 3, 3, 3, 3, 4]),
        (40, 150, &[2]),
        (40, 150, &[5]),
        (40, 150, &[7, 6, 1, 5]),
        (60, 90, &[32, 31, 33]),
    ];
    for (n, m, widths) in cases {
        for trial in 0..30 {
            let f = planted(n, m, widths, 100 + trial);
            // Beyond [-1, 1] too, where the cap at 1 matters.
            let wide = if trial % 3 == 0 { 3.0 } else { 1.0 };
            let v: Vec<f64> = (0..n)
                .map(|_| match rng.next() % 6 {
                    0 => 1.0,
                    1 => -1.0,
                    2 => 0.0,
                    3 if trial % 5 == 0 => f64::NAN,
                    _ => wide * (2.0 * rng.unit() - 1.0),
                })
                .collect();
            for kernel in Kernel::available() {
                let mut got = vec![7.0; m];
                clause_constraints(kernel, &f, &v, &mut got);
                for (i, c) in got.iter().enumerate() {
                    assert_eq!(c.to_bits(), clause_constraint(&f, i, &v).to_bits(), "{} clause {i}", kernel.name());
                }
            }
        }
    }
}
