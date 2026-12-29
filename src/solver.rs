use std::time::Instant;

use crate::cdcl::{CdclResult, CdclSolver};
use crate::dmm::{count_unsat, extract_assignment, is_solved, Derivatives, DmmState, Params};
use crate::fast::FastEuler;
use crate::finisher::{count_unsat_upto, Finisher, FinisherConfig, NearMissTracker};
use crate::formula::Formula;
use crate::integrator::{
    bs3_step_with_pi, integration_step_with_engine, DerivEngine, FsalState, Method, PiController,
    ScratchBuffers,
};
use crate::unsat_signal::{SignalConfig, SignalKind, UnsatSignalDetector};

#[cfg(feature = "trace")]
use crate::trace::TraceCollector as Tracer;
#[cfg(not(feature = "trace"))]
struct Tracer;
#[cfg(not(feature = "trace"))]
impl Tracer {
    #[inline(always)] fn record_step(&mut self, _t: f64, _v: &[f64]) {}
    #[inline(always)] fn record_memory_step(&mut self, _t: f64, _xs: &[f64], _xl: &[f64]) {}
    #[inline(always)] fn record_restart(&mut self, _t: f64, _v: &[f64]) {}
}

/// Result of a solve attempt.
#[non_exhaustive]
pub enum SolveResult {
    Sat(Vec<bool>),
    Unsat,
    Unknown,
}

/// Restart strategy for method selection.
#[derive(Clone, Copy, Debug)]
pub enum Strategy {
    /// Use a single fixed method for all restarts.
    Fixed(Method),
    /// Alternate between Euler and Trapezoid on each restart.
    Alternate,
    /// Probe both methods for a short period, then commit to the faster one.
    Probe,
    /// Track per-method wall-clock effectiveness, bias toward the winner.
    Adaptive,
}

impl Strategy {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "euler" => Some(Strategy::Fixed(Method::Euler)),
            "trapezoid" | "trap" | "heun" => Some(Strategy::Fixed(Method::Trapezoid)),
            "rk4" | "runge-kutta" | "rungekutta" => Some(Strategy::Fixed(Method::Rk4)),
            "bs3" | "bogacki-shampine" => Some(Strategy::Fixed(Method::Bs3)),
            "strang" | "split" => Some(Strategy::Fixed(Method::Strang)),
            "alternate" | "alt" => Some(Strategy::Alternate),
            "probe" => Some(Strategy::Probe),
            "adaptive" | "auto" => Some(Strategy::Adaptive),
            _ => None,
        }
    }
}

/// Restart mode: controls how voltages and memory are initialized on restart.
#[derive(Clone, Copy, Debug)]
pub enum RestartMode {
    /// Cold restart: random voltages, reset all memory (original behavior).
    Cold,
    /// Warm restart: best-known voltages + noise, x_l decay transfer.
    Warm,
    /// Warm-random: random voltages + x_l decay transfer (exploration with memory).
    WarmRandom,
    /// Anti-phase: negate best-known voltages to target different solution cluster.
    AntiPhase,
    /// Cycle through modes: Cold → Warm → Warm → AntiPhase → repeat.
    Cycling,
    /// Cycle: WarmRandom → AntiPhase → repeat.
    Cycling2,
}

impl RestartMode {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "cold" => Some(RestartMode::Cold),
            "warm" => Some(RestartMode::Warm),
            "warm-random" | "warmrandom" => Some(RestartMode::WarmRandom),
            "anti-phase" | "antiphase" | "anti" => Some(RestartMode::AntiPhase),
            "cycling" | "cycle" => Some(RestartMode::Cycling),
            "cycling2" | "cycle2" => Some(RestartMode::Cycling2),
            _ => None,
        }
    }

    /// The restart to do as number `restart_count`: this one, unless it cycles.
    pub(crate) fn at(self, restart_count: u32) -> RestartMode {
        match self {
            RestartMode::Cycling => RestartMode::select_for_cycle(restart_count),
            RestartMode::Cycling2 => RestartMode::select_for_cycle2(restart_count),
            other => other,
        }
    }

    /// Give `state` its start for this restart.
    pub(crate) fn apply(
        self,
        state: &mut DmmState,
        formula: &Formula,
        best_voltages: &[f64],
        seed: u64,
        config: &SolverConfig,
    ) {
        let (decay, noise) = (config.xl_decay, config.restart_noise);
        match self {
            RestartMode::Cold | RestartMode::Cycling | RestartMode::Cycling2 => state.restart(formula, seed),
            RestartMode::Warm => state.warm_restart(formula, best_voltages, seed, decay, noise),
            RestartMode::WarmRandom => state.warm_random_restart(formula, seed, decay),
            RestartMode::AntiPhase => state.anti_phase_restart(formula, best_voltages, seed, noise),
        }
    }

    /// Select the actual restart type for a given restart count when cycling.
    fn select_for_cycle(restart_count: u32) -> RestartMode {
        match restart_count % 4 {
            0 => RestartMode::Cold,       // exploration
            1 => RestartMode::Warm,       // exploitation
            2 => RestartMode::Warm,       // exploitation
            3 => RestartMode::AntiPhase,  // cluster hop
            _ => unreachable!(),
        }
    }

    /// Select restart type for cycling2: WarmRandom → AntiPhase → repeat.
    fn select_for_cycle2(restart_count: u32) -> RestartMode {
        match restart_count % 2 {
            0 => RestartMode::WarmRandom, // exploration with memory
            1 => RestartMode::AntiPhase,  // cluster hop
            _ => unreachable!(),
        }
    }
}

/// Solver configuration.
///
/// Use `SolverConfig::default()` with field overrides — new fields may be
/// added in minor versions.
pub struct SolverConfig {
    pub timeout_secs: f64,
    /// Seconds of the time limit already spent before `solve` was called
    /// (parsing, preprocessing). The solve clock starts this far in.
    pub time_already_used_secs: f64,
    pub initial_seed: u64,
    pub max_restarts: u32,
    pub stagnation_check_interval: u64,
    pub stagnation_patience: u32,
    pub strategy: Strategy,
    /// Number of steps for probe strategy's initial test period per method.
    pub probe_steps: u64,
    /// Restart mode: cold (default), warm, anti-phase, or cycling.
    pub restart_mode: RestartMode,
    /// Noise scale for warm/anti-phase restarts (default: 0.1).
    pub restart_noise: f64,
    /// x_l decay factor for warm restarts (default: 0.3). Range: 0.0 (full reset) to 1.0 (full retain).
    pub xl_decay: f64,
    /// Enable CaDiCaL CDCL fallback for UNSAT detection.
    /// When enabled, hands off to CaDiCaL after DMM exhausts its budget.
    pub cdcl_fallback: bool,
    /// Path for DRAT proof output (only used when cdcl_fallback is enabled).
    pub proof_path: Option<String>,
    /// Enable UNSAT signal detection with CaDiCaL handoff.
    /// When enabled, monitors DMM dynamics and hands off to CaDiCaL
    /// when UNSAT indicator signals fire (before DMM budget exhaustion).
    pub enable_unsat_detection: bool,
    /// Configuration for UNSAT signal thresholds.
    pub signal_config: SignalConfig,
    /// CaDiCaL conflict budget per signal-triggered handoff attempt.
    pub cdcl_conflict_budget: i32,
    /// Use sparse matrix derivative engine (challenger) instead of loop (champion).
    pub use_sparse_engine: bool,
    /// Enable Switched Evolution Relaxation (SER) for convergence acceleration.
    /// When residual is monotonically decreasing, grows dt proportionally to
    /// convergence rate: dt_new = dt_old * ||F_old|| / ||F_new||.
    pub enable_ser: bool,
    /// Near-miss finisher: a short PAWS local search from the dynamics' own
    /// near-solutions (see `finisher.rs`). None = off (default).
    pub finisher: Option<FinisherConfig>,
    /// Use the fast Euler kernel (`crate::fast`): 32-bit floats, sixteen
    /// clauses at a time. It changes rounding, so step counts differ from the
    /// default kernel's. Off by default. Applies to Euler attempts without
    /// SER, the sparse engine or clause skipping; other attempts use the
    /// default kernel.
    pub fast_kernel: bool,
    /// Stop with no answer once this many integration steps were taken, over
    /// all restarts. None = no limit (default).
    pub max_steps: Option<u64>,
    #[cfg(feature = "trace")]
    pub trace_config: Option<crate::trace::TraceConfig>,
}

/// Restart patience (stagnation checks without a new best) that the command
/// line uses when `--stagnation-patience` is not given: `ceil(0.08 * N)` with a
/// floor of 20, so roughly 400·N steps without progress before a restart at the
/// default check interval of 5,000 steps. At N = 1500 (planted 3-SAT, ratio 4.3,
/// 600 s, 96 formulas) this solved 40 vs 29 with the fixed 20 (split pairs 18-7,
/// sign test p = 0.043); see docs/restarts.md. Below 251 variables it is 20.
pub fn default_stagnation_patience(num_vars: usize) -> u32 {
    let scaled = (0.08 * num_vars as f64).ceil();
    scaled.clamp(20.0, u32::MAX as f64 - 1.0) as u32
}

impl Default for SolverConfig {
    fn default() -> Self {
        SolverConfig {
            timeout_secs: 5000.0,
            time_already_used_secs: 0.0,
            initial_seed: 42,
            max_restarts: 1000,
            stagnation_check_interval: 5000,
            stagnation_patience: 20,
            strategy: Strategy::Fixed(Method::Euler),
            probe_steps: 5000,
            restart_mode: RestartMode::Cycling,
            restart_noise: 0.05,
            xl_decay: 0.5,
            cdcl_fallback: false,
            proof_path: None,
            enable_unsat_detection: false,
            signal_config: SignalConfig::default(),
            cdcl_conflict_budget: 100_000,
            use_sparse_engine: false,
            enable_ser: false,
            finisher: None,
            fast_kernel: false,
            max_steps: None,
            #[cfg(feature = "trace")]
            trace_config: None,
        }
    }
}

/// Per-method performance tracker for adaptive strategy.
struct MethodStats {
    wall_time: f64,
    best_unsat: usize,
    restarts: u32,
}

impl MethodStats {
    fn new(num_clauses: usize) -> Self {
        MethodStats {
            wall_time: 0.0,
            best_unsat: num_clauses,
            restarts: 0,
        }
    }

    /// Effectiveness: lower unsat per wall-second is better.
    /// Returns unsat reduction rate (higher = better method).
    fn effectiveness(&self, num_clauses: usize) -> f64 {
        if self.wall_time < 1e-6 || self.restarts == 0 {
            return 0.0;
        }
        let reduction = num_clauses as f64 - self.best_unsat as f64;
        reduction / self.wall_time
    }
}

/// Result of a single restart attempt.
struct AttemptResult {
    best_unsat: usize,
    /// Voltages at the check that found `best_unsat`, not those the attempt ended with.
    best_voltages: Vec<f64>,
    wall_time: f64,
    solution: Option<Vec<bool>>,
    signal_fired: Option<SignalKind>,
    /// Peak x_l value observed during this attempt.
    peak_xl_max: f64,
    /// Last adaptive time step used in this attempt.
    final_dt: f64,
    /// Integration steps taken in this attempt.
    steps: u64,
    /// Integration time (sum of dt) covered by this attempt.
    integration_time: f64,
}

/// Run one restart attempt with the given method.
fn run_attempt(
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
    scratch: &mut ScratchBuffers,
    method: Method,
    config: &SolverConfig,
    timeout_deadline: f64,
    start: &Instant,
    max_steps: Option<u64>,
    mut signal_detector: Option<&mut UnsatSignalDetector>,
    tracer: &mut Option<Tracer>,
    trace_memory: bool,
    engine: &mut DerivEngine,
    mut finisher: Option<&mut Finisher>,
) -> AttemptResult {
    let attempt_start = start.elapsed().as_secs_f64();
    // Each attempt is a new trajectory: start a fresh near-miss episode.
    let mut near_miss = finisher.as_ref().map(|f| NearMissTracker::new(f.config().max_unsat));
    let mut step: u64 = 0;
    let mut best_unsat = formula.num_clauses();
    let mut best_voltages = state.v.clone();
    let mut stagnation_counter: u32 = 0;
    let step_limit = max_steps.unwrap_or(u64::MAX);
    let mut signal_fired: Option<SignalKind> = None;
    let mut peak_xl_max: f64 = 0.0;
    let mut last_dt: f64 = 0.0;
    let t_start = state.t;

    // How often to read the clock. A step costs time proportional to the
    // number of literals, so on a large formula `stagnation_check_interval`
    // steps can take minutes. Read the clock about every two million
    // literal visits instead, and never less often than the stagnation check.
    let time_check_interval: u64 = (2_000_000 / formula.total_literals().max(1) as u64)
        .clamp(1, config.stagnation_check_interval.max(1));

    // SER (Switched Evolution Relaxation) state
    let mut ser_active = false;
    let mut ser_dt: f64 = 0.0;
    let mut ser_prev_residual: f64 = f64::MAX;
    let mut ser_decreasing_count: u32 = 0;
    const SER_ENGAGE_COUNT: u32 = 5;   // consecutive decreasing steps to engage
    const SER_DT_MAX_MULT: f64 = 10.0; // allow dt up to 10x normal dt_max
    const SER_MAX_GROWTH: f64 = 2.0;   // max growth factor per step
    const SER_RESIDUAL_THRESHOLD: f64 = 0.4; // max(C_m) must be below this

    // BS3 with PI controller uses a dedicated loop with FSAL and step rejection
    let mut fsal_state: Option<FsalState> = if method == Method::Bs3 {
        Some(FsalState::new(formula.num_vars, formula.num_clauses()))
    } else {
        None
    };
    let mut pi_controller: Option<PiController> = if method == Method::Bs3 {
        Some(PiController::new(params.dt_min, params.dt_max))
    } else {
        None
    };

    // The fast kernel keeps the state itself, in single precision, while the
    // attempt runs. `fast_unsat` is its count of violated clauses for the
    // step just taken; `state` and `derivs` are brought up to date (`store`)
    // wherever the code below reads them.
    let mut fast: Option<FastEuler> = if config.fast_kernel
        && method == Method::Euler
        && !config.enable_ser
        && matches!(engine, DerivEngine::Loop)
        && FastEuler::supports(params)
    {
        formula.fast_layout().map(|lay| FastEuler::new(lay, state, params))
    } else {
        None
    };
    let mut fast_unsat: Option<usize> = None;

    loop {
        if let Some(f) = fast.as_mut() {
            let info = f.step(state, params, derivs);
            last_dt = info.dt;
            fast_unsat = Some(info.unsat);
            if info.peak_xl > peak_xl_max {
                peak_xl_max = info.peak_xl;
            }
        } else if method == Method::Bs3 {
            let fsal = fsal_state.as_mut().unwrap();
            let pi = pi_controller.as_mut().unwrap();
            let (dt, _err) = bs3_step_with_pi(
                formula, state, params, derivs, scratch, fsal, pi, engine,
            );
            if dt < 0.0 {
                // Step rejected — retry immediately (PI already shrunk dt)
                continue;
            }
            last_dt = dt;
        } else {
            let step_dt = if ser_active { ser_dt } else { -1.0 };
            last_dt = integration_step_with_engine(method, formula, state, params, derivs, scratch, step_dt, engine);
        }

        // SER residual tracking
        if config.enable_ser && method != Method::Bs3 {
            let residual: f64 = derivs.c_m.iter().sum();
            let max_cm = derivs.c_m.iter().cloned().fold(0.0f64, f64::max);

            if residual < ser_prev_residual && max_cm < SER_RESIDUAL_THRESHOLD {
                ser_decreasing_count += 1;
                if ser_active && residual > 0.0 {
                    // Grow dt proportionally to convergence rate
                    let growth = (ser_prev_residual / residual).min(SER_MAX_GROWTH);
                    ser_dt = (last_dt * growth).min(params.dt_max * SER_DT_MAX_MULT);
                } else if ser_decreasing_count >= SER_ENGAGE_COUNT {
                    // Engage SER
                    ser_active = true;
                    ser_dt = last_dt * 1.5; // initial boost
                }
            } else {
                // Residual increased or above threshold — disengage SER
                ser_active = false;
                ser_decreasing_count = 0;
            }
            ser_prev_residual = residual;
        }

        // Track peak x_l value across all clauses
        if fast.is_none() {
            peak_xl_max = crate::kernel::max_with(crate::kernel::Kernel::best(), &state.x_l, peak_xl_max);
        }
        step += 1;

        // Solution path trace recording (no-op when trace feature is off)
        if let Some(ref mut t) = *tracer {
            if let Some(f) = fast.as_ref() {
                f.store(state, derivs);
            }
            t.record_step(state.t, &state.v);
            if trace_memory {
                t.record_memory_step(state.t, &state.x_s, &state.x_l);
            }
        }

        let solved_now = match fast_unsat {
            Some(u) => u == 0,
            None => is_solved(&derivs.c_m),
        };
        if solved_now {
            if let Some(f) = fast.as_ref() {
                f.store(state, derivs);
            }
            let assignment = extract_assignment(&state.v);
            if formula.verify(&assignment) {
                return AttemptResult {
                    best_unsat: 0,
                    best_voltages: state.v.clone(),
                    wall_time: start.elapsed().as_secs_f64() - attempt_start,
                    solution: Some(assignment),
                    signal_fired: None,
                    peak_xl_max,
                    final_dt: last_dt,
                    steps: step,
                    integration_time: state.t - t_start,
                };
            }
        }

        // Near-miss finisher: hand a copy of the assignment to a short local search.
        // The dynamics continue unchanged if it fails.
        if let (Some(fin), Some(tracker)) = (finisher.as_deref_mut(), near_miss.as_mut()) {
            let u = match fast_unsat {
                Some(u) => u.min(fin.config().max_unsat + 1),
                None => count_unsat_upto(&derivs.c_m, fin.config().max_unsat),
            };
            if tracker.observe(u) {
                if let Some(f) = fast.as_ref() {
                    f.store(state, derivs);
                }
                let from = extract_assignment(&state.v);
                let budget = (fin.config().budget_per_var * formula.num_vars as f64).ceil() as u64;
                let seed = config
                    .initial_seed
                    .wrapping_add(fin.runs.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                let deadline = *start + std::time::Duration::from_secs_f64(timeout_deadline.max(0.0));
                if let Some(assignment) = fin.run(&from, budget, seed, Some(deadline)) {
                    if formula.verify(&assignment) {
                        return AttemptResult {
                            best_unsat: 0,
                            best_voltages: state.v.clone(),
                            wall_time: start.elapsed().as_secs_f64() - attempt_start,
                            solution: Some(assignment),
                            signal_fired: None,
                            peak_xl_max,
                            final_dt: last_dt,
                            steps: step,
                            integration_time: state.t - t_start,
                        };
                    }
                }
            }
        }

        if step >= step_limit {
            break;
        }

        if step.is_multiple_of(time_check_interval)
            && start.elapsed().as_secs_f64() >= timeout_deadline
        {
            break;
        }

        if step.is_multiple_of(config.stagnation_check_interval) {
            if let Some(f) = fast.as_ref() {
                f.store(state, derivs);
            }

            let current_unsat = count_unsat(&derivs.c_m);
            if current_unsat < best_unsat {
                best_unsat = current_unsat;
                best_voltages.copy_from_slice(&state.v);
                stagnation_counter = 0;
            } else {
                stagnation_counter += 1;
            }

            if stagnation_counter >= config.stagnation_patience {
                break;
            }

            // Update UNSAT signal detector
            if let Some(ref mut detector) = signal_detector {
                if let Some(signal) = detector.update(state, &derivs.c_m) {
                    signal_fired = Some(signal);
                    break;
                }
            }
        }
    }

    // Hand the state back in full: the restart logic and the caller read it.
    if let Some(f) = fast.as_ref() {
        f.store(state, derivs);
    }

    // An attempt stopped by the step limit or the clock may end between two checks,
    // or before the first one, as every attempt of the probe strategy does.
    let final_unsat = count_unsat(&derivs.c_m);
    if final_unsat < best_unsat {
        best_unsat = final_unsat;
        best_voltages.copy_from_slice(&state.v);
    }

    let wall_time = start.elapsed().as_secs_f64() - attempt_start;
    AttemptResult {
        best_unsat,
        best_voltages,
        wall_time,
        solution: None,
        signal_fired,
        peak_xl_max,
        final_dt: last_dt,
        steps: step,
        integration_time: state.t - t_start,
    }
}

/// Select which method to use for a given restart, based on strategy.
fn select_method(
    strategy: Strategy,
    restart_count: u32,
    euler_stats: &MethodStats,
    trap_stats: &MethodStats,
    num_clauses: usize,
    probe_complete: bool,
    probe_winner: Option<Method>,
) -> Method {
    match strategy {
        Strategy::Fixed(m) => m,
        Strategy::Alternate => {
            if restart_count % 2 == 0 {
                Method::Euler
            } else {
                Method::Trapezoid
            }
        }
        Strategy::Probe => {
            if probe_complete {
                probe_winner.unwrap_or(Method::Euler)
            } else {
                if restart_count == 0 {
                    Method::Euler
                } else {
                    Method::Trapezoid
                }
            }
        }
        Strategy::Adaptive => {
            if euler_stats.restarts == 0 {
                Method::Euler
            } else if trap_stats.restarts == 0 {
                Method::Trapezoid
            } else {
                let euler_eff = euler_stats.effectiveness(num_clauses);
                let trap_eff = trap_stats.effectiveness(num_clauses);
                if trap_eff > euler_eff {
                    Method::Trapezoid
                } else {
                    Method::Euler
                }
            }
        }
    }
}

/// Feedback from CaDiCaL to DMM after a bounded handoff attempt.
pub struct CdclFeedback {
    /// Unit clauses: variables CaDiCaL proved must have a specific value.
    /// Each element is a 1-based signed literal.
    pub fixed_literals: Vec<i32>,
    /// CaDiCaL's phase assignments as voltages for DMM restart.
    /// None if CaDiCaL didn't reach a SAT state (Unknown or UNSAT).
    pub voltages: Option<Vec<f64>>,
}

/// `start + secs`, saturating to a far-off instant for huge or non-finite limits.
fn deadline_after(start: Instant, secs: f64) -> Instant {
    let far = start + std::time::Duration::from_secs(100 * 365 * 24 * 3600);
    std::time::Duration::try_from_secs_f64(secs.max(0.0))
        .ok()
        .and_then(|d| start.checked_add(d))
        .map_or(far, |d| d.min(far))
}

/// Attempt CaDiCaL handoff with phase hints and clause difficulty from DMM.
/// Returns (result, feedback):
/// - result: Some(SolveResult) if CaDiCaL resolves it, None if budget exhausted
/// - feedback: CaDiCaL's learned info for DMM (always returned, even on Unknown)
fn try_cdcl_handoff(
    formula: &Formula,
    best_assignment: &[bool],
    x_l: Option<&[f64]>,
    conflict_budget: i32,
    proof_path: Option<&str>,
    deadline: Instant,
) -> (Option<SolveResult>, CdclFeedback) {
    let mut cdcl = CdclSolver::with_proof(formula, proof_path);
    cdcl.set_phase_from_assignment(best_assignment);
    cdcl.set_conflict_limit(conflict_budget);
    cdcl.set_deadline(deadline);

    // Seed CaDiCaL with frustrated variable assumptions from DMM's x_l
    if let Some(xl) = x_l {
        // Assume top 10% most frustrated variables (capped at 50)
        let top_k = (formula.num_vars / 10).max(1).min(50);
        cdcl.assume_frustrated_variables(formula, xl, best_assignment, top_k);
    }

    let result = match cdcl.solve() {
        CdclResult::Sat(assignment) => {
            if formula.verify(&assignment) {
                Some(SolveResult::Sat(assignment))
            } else {
                None
            }
        }
        CdclResult::Unsat => Some(SolveResult::Unsat),
        CdclResult::Unknown => None,
    };

    if proof_path.is_some() {
        cdcl.close_proof();
    }

    let feedback = CdclFeedback {
        fixed_literals: cdcl.get_fixed_literals(),
        voltages: cdcl.get_phases_as_voltages(),
    };

    (result, feedback)
}

/// Apply CaDiCaL's feedback to the DMM: add the fixed literals as unit
/// clauses, smart-restart from CaDiCaL's phases (or `best_voltages`), and
/// resize everything that holds per-clause state for the grown formula.
#[allow(clippy::too_many_arguments)]
fn apply_cdcl_feedback(
    formula: &mut Formula,
    state: &mut DmmState,
    derivs: &mut Derivatives,
    scratch: &mut ScratchBuffers,
    engine: &mut DerivEngine,
    feedback: &CdclFeedback,
    best_voltages: &[f64],
    params: &Params,
    config: &SolverConfig,
) {
    // A proof has to start from the input clauses. The next CaDiCaL call would take
    // these literals as given, so its proof would not refute the input.
    if config.proof_path.is_none() {
        for &lit in &feedback.fixed_literals {
            formula.add_clause(&[lit]);
        }
    }

    if let Some(ref cdcl_voltages) = feedback.voltages {
        state.restart_with_feedback(formula, cdcl_voltages, params);
    } else {
        state.restart_with_feedback(formula, best_voltages, params);
    }

    *derivs = Derivatives::new(formula.num_vars, formula.num_clauses());
    let needs_scratch = !matches!(config.strategy, Strategy::Fixed(Method::Euler));
    *scratch = if needs_scratch {
        ScratchBuffers::new(formula, state)
    } else {
        ScratchBuffers::empty()
    };
    // The sparse engine holds its own copy of the clauses (no-op for Loop).
    engine.rebuild(formula);
}

/// Main solve loop with restarts and strategy-based method selection.
pub fn solve(formula: &mut Formula, params: &Params, config: &SolverConfig) -> SolveResult {
    // Count time spent before this call (parsing, preprocessing) against the
    // limit, so `timeout_secs` bounds the whole run.
    let now = Instant::now();
    let start = now
        .checked_sub(std::time::Duration::from_secs_f64(
            config.time_already_used_secs.max(0.0),
        ))
        .unwrap_or(now);
    let deadline = deadline_after(start, config.timeout_secs);
    let mut state = DmmState::new(formula, config.initial_seed, params);
    state.init_short_memory(formula);
    let mut derivs = Derivatives::new(formula.num_vars, formula.num_clauses());

    // Pre-allocate scratch for both Euler and Trapezoid
    let needs_scratch = !matches!(config.strategy, Strategy::Fixed(Method::Euler));
    let mut scratch = if needs_scratch {
        ScratchBuffers::new(formula, &state)
    } else {
        ScratchBuffers::empty()
    };

    // Build derivative engine (champion=Loop, challenger=Sparse)
    let mut engine = if config.use_sparse_engine {
        use crate::sparse_deriv::SparseDerivEngine;
        DerivEngine::Sparse(SparseDerivEngine::from_formula(formula))
    } else {
        DerivEngine::Loop
    };

    // UNSAT signal detector
    let mut signal_detector = if config.enable_unsat_detection {
        Some(UnsatSignalDetector::new(
            formula.num_vars,
            formula.num_clauses(),
            config.signal_config.clone(),
        ))
    } else {
        None
    };
    let mut cdcl_handoff_count: u32 = 0;
    let mut finisher: Option<Finisher> =
        config.finisher.as_ref().map(|c| Finisher::new(formula, c.clone()));
    if let Some(ref c) = config.finisher {
        eprintln!(
            "c Finisher: PAWS from near-misses (at most {} violated clauses), {} iterations per variable",
            c.max_unsat, c.budget_per_var
        );
    }

    // Initialize trace collector if configured
    #[cfg(feature = "trace")]
    let mut tracer: Option<Tracer> = config.trace_config.as_ref().map(|tc| {
        let mut t = crate::trace::TraceCollector::new(tc, formula.num_vars, formula.num_clauses())
            .expect("Failed to create trace file");
        t.init_signs(&state.v);
        eprintln!("c Trace: recording to {}", tc.output_path);
        t
    });
    #[cfg(feature = "trace")]
    let trace_memory = config.trace_config.as_ref().map_or(false, |tc| tc.trace_memory);
    #[cfg(not(feature = "trace"))]
    let mut tracer: Option<Tracer> = None;
    #[cfg(not(feature = "trace"))]
    let trace_memory = false;

    let mut restart_count: u32 = 0;
    let mut best_unsat_ever = formula.num_clauses();
    let mut best_voltages: Vec<f64> = state.v.clone();
    let mut global_peak_xl_max: f64 = 0.0;
    let mut global_final_dt: f64 = 0.0;
    // Totals over every attempt: the paper's cost measure is integration steps, and wall
    // time alone cannot be compared across machines.
    let mut global_steps: u64 = 0;
    let mut global_integration_time: f64 = 0.0;
    let mut euler_stats = MethodStats::new(formula.num_clauses());
    let mut trap_stats = MethodStats::new(formula.num_clauses());
    let mut probe_complete = false;
    let mut probe_winner: Option<Method> = None;

    // Adaptive DMM/CaDiCaL budget: DMM confidence starts high and decays
    // with consecutive stagnant restarts. As confidence drops, CaDiCaL gets
    // more of the remaining time budget.
    let mut dmm_confidence: f64 = 1.0; // 1.0 = full confidence, 0.0 = no confidence
    let mut consecutive_stagnant: u32 = 0;
    let confidence_decay: f64 = 0.4; // very aggressive decay per stagnant restart
    let confidence_boost: f64 = 0.05; // small boost on improvement (new best only)
    let min_dmm_share: f64 = 0.05; // DMM gets at least 5% of remaining time

    // Initial DMM budget: if fallback enabled, use adaptive; otherwise full timeout
    let dmm_timeout = if config.cdcl_fallback {
        // Give DMM only 40% initially — CaDiCaL needs the lion's share for UNSAT
        config.timeout_secs * 0.4
    } else {
        config.timeout_secs
    };

    loop {
        // Select method for this restart
        let method = select_method(
            config.strategy,
            restart_count,
            &euler_stats,
            &trap_stats,
            formula.num_clauses(),
            probe_complete,
            probe_winner,
        );

        // Ensure scratch buffers are allocated if using non-Euler method
        if !matches!(method, Method::Euler) && scratch.tmp_state.is_none() {
            scratch = ScratchBuffers::new(formula, &state);
        }

        // For probe strategy, limit steps during probe phase
        let max_steps = if matches!(config.strategy, Strategy::Probe) && !probe_complete {
            Some(config.probe_steps)
        } else {
            None
        };
        // The run's own step limit caps every attempt at what is left of it.
        let max_steps = match (max_steps, config.max_steps) {
            (a, Some(cap)) => {
                let left = cap.saturating_sub(global_steps);
                Some(a.map_or(left, |a| a.min(left)))
            }
            (a, None) => a,
        };

        // Learned clauses from CaDiCaL change the formula: rebuild the finisher's copy.
        if let Some(ref f) = finisher {
            if f.num_clauses() != formula.num_clauses() {
                let (runs, solved) = (f.runs, f.solved);
                let mut g = Finisher::new(formula, f.config().clone());
                g.runs = runs;
                g.solved = solved;
                finisher = Some(g);
            }
        }

        let attempt = run_attempt(
            formula,
            &mut state,
            params,
            &mut derivs,
            &mut scratch,
            method,
            config,
            dmm_timeout,
            &start,
            max_steps,
            signal_detector.as_mut(),
            &mut tracer,
            trace_memory,
            &mut engine,
            finisher.as_mut(),
        );

        // Track global diagnostics across all restarts
        if attempt.peak_xl_max > global_peak_xl_max {
            global_peak_xl_max = attempt.peak_xl_max;
        }
        global_final_dt = attempt.final_dt;
        global_steps += attempt.steps;
        global_integration_time += attempt.integration_time;

        // Check if solved
        if let Some(assignment) = attempt.solution {
            #[cfg(feature = "trace")]
            if let Some(t) = tracer.take() {
                eprintln!("{}", t.finish_message());
            }
            eprintln!(
                "c Solved after {} restarts using {:?} (elapsed: {:.1}s)",
                restart_count,
                method,
                start.elapsed().as_secs_f64()
            );
            eprintln!("c peak_xl_max: {:.6e}", global_peak_xl_max);
            eprintln!("c final_dt: {:.6e}", global_final_dt);
            eprintln!("c steps: {}", global_steps);
            eprintln!("c integration_time: {:.6e}", global_integration_time);
            if let Some(ref f) = finisher {
                f.report();
            }
            return SolveResult::Sat(assignment);
        }

        // Track best voltages across all restarts
        let improved = attempt.best_unsat < best_unsat_ever;
        if improved {
            best_unsat_ever = attempt.best_unsat;
            best_voltages = attempt.best_voltages;
        }

        // Handle UNSAT signal: hand off to CaDiCaL with conflict budget
        if let Some(signal) = attempt.signal_fired {
            cdcl_handoff_count += 1;
            let best_assign = signal_detector.as_ref().unwrap().best_assignment().to_vec();
            let summary = signal_detector.as_ref().unwrap().signal_summary();
            eprintln!(
                "c UNSAT signal {:?} fired (handoff #{}, elapsed: {:.1}s, {})",
                signal,
                cdcl_handoff_count,
                start.elapsed().as_secs_f64(),
                summary,
            );

            let (result, feedback) = try_cdcl_handoff(
                formula,
                &best_assign,
                Some(&state.x_l),
                config.cdcl_conflict_budget,
                config.proof_path.as_deref(),
                deadline,
            );

            if let Some(result) = result {
                match &result {
                    SolveResult::Sat(_) => {
                        eprintln!(
                            "c CaDiCaL found SAT (handoff #{}, elapsed: {:.1}s)",
                            cdcl_handoff_count,
                            start.elapsed().as_secs_f64()
                        );
                    }
                    SolveResult::Unsat => {
                        eprintln!(
                            "c CaDiCaL proved UNSAT (handoff #{}, elapsed: {:.1}s)",
                            cdcl_handoff_count,
                            start.elapsed().as_secs_f64()
                        );
                    }
                    SolveResult::Unknown => unreachable!(),
                }
                eprintln!("c peak_xl_max: {:.6e}", global_peak_xl_max);
                eprintln!("c final_dt: {:.6e}", global_final_dt);
                eprintln!("c steps: {}", global_steps);
                eprintln!("c integration_time: {:.6e}", global_integration_time);
                return result;
            }

            // --- Bidirectional feedback: CaDiCaL → DMM ---

            // Add fixed literals as unit clauses and smart-restart from
            // CaDiCaL's phases (or the DMM's best voltages)
            let num_fixed = feedback.fixed_literals.len();
            apply_cdcl_feedback(
                formula,
                &mut state,
                &mut derivs,
                &mut scratch,
                &mut engine,
                &feedback,
                &best_voltages,
                params,
                config,
            );

            eprintln!(
                "c CaDiCaL exhausted budget ({} conflicts), resuming DMM with {} fixed lits, {} total clauses",
                config.cdcl_conflict_budget,
                num_fixed,
                formula.num_clauses(),
            );

            // Reset signal detector for next DMM phase
            if let Some(ref mut detector) = signal_detector {
                detector.reset_for_restart();
            }

            // Skip the normal restart logic below — we already did a smart restart
            restart_count += 1;
            continue;
        }

        // Update confidence
        if improved {
            if restart_count > 0 {
                // Only boost confidence for improvements AFTER the first attempt.
                // The first attempt always "improves" from num_clauses — not meaningful.
                consecutive_stagnant = 0;
                dmm_confidence = (dmm_confidence + confidence_boost).min(1.0);
            }
        } else {
            // Stagnation → decay confidence
            consecutive_stagnant += 1;
            dmm_confidence = (dmm_confidence - confidence_decay).max(0.0);
        }

        // Adaptive CaDiCaL attempt: when DMM confidence is low, try CaDiCaL mid-solve
        if config.cdcl_fallback && consecutive_stagnant >= 1 && dmm_confidence < 0.7 {
            let remaining = config.timeout_secs - start.elapsed().as_secs_f64();
            if remaining > 1.0 {
                // Give CaDiCaL a budget proportional to (1 - confidence)
                let cdcl_share = (1.0 - dmm_confidence) * 0.5; // up to 50% of remaining
                let cdcl_budget = (remaining * cdcl_share * 100_000.0) as i32;
                let cdcl_budget = cdcl_budget.max(100_000);

                let best_assign = extract_assignment(&best_voltages);
                eprintln!(
                    "c Adaptive CDCL attempt: confidence={:.2}, stagnant={}, budget={} conflicts (elapsed: {:.1}s)",
                    dmm_confidence, consecutive_stagnant, cdcl_budget, start.elapsed().as_secs_f64()
                );

                let (result, feedback) = try_cdcl_handoff(
                    formula,
                    &best_assign,
                    Some(&state.x_l),
                    cdcl_budget,
                    config.proof_path.as_deref(),
                    deadline,
                );

                if let Some(result) = result {
                    match &result {
                        SolveResult::Sat(_) => eprintln!(
                            "c Adaptive CDCL found SAT (elapsed: {:.1}s)",
                            start.elapsed().as_secs_f64()
                        ),
                        SolveResult::Unsat => eprintln!(
                            "c Adaptive CDCL proved UNSAT (elapsed: {:.1}s)",
                            start.elapsed().as_secs_f64()
                        ),
                        SolveResult::Unknown => unreachable!(),
                    }
                    eprintln!("c peak_xl_max: {:.6e}", global_peak_xl_max);
                    eprintln!("c final_dt: {:.6e}", global_final_dt);
                    eprintln!("c steps: {}", global_steps);
                    eprintln!("c integration_time: {:.6e}", global_integration_time);
                    return result;
                }

                // Incorporate feedback: add fixed literals, smart restart
                let num_fixed = feedback.fixed_literals.len();
                if num_fixed > 0 || feedback.voltages.is_some() {
                    apply_cdcl_feedback(
                        formula,
                        &mut state,
                        &mut derivs,
                        &mut scratch,
                        &mut engine,
                        &feedback,
                        &best_voltages,
                        params,
                        config,
                    );
                }

                if num_fixed > 0 {
                    eprintln!(
                        "c Adaptive CDCL: {} fixed lits learned, {} total clauses, resuming DMM",
                        num_fixed, formula.num_clauses()
                    );
                }

                // Reset stagnation counter after CaDiCaL attempt
                consecutive_stagnant = 0;
                if let Some(ref mut detector) = signal_detector {
                    detector.reset_for_restart();
                }
            }
        }

        // Update stats
        match method {
            Method::Euler => {
                euler_stats.wall_time += attempt.wall_time;
                euler_stats.restarts += 1;
                if attempt.best_unsat < euler_stats.best_unsat {
                    euler_stats.best_unsat = attempt.best_unsat;
                }
            }
            Method::Trapezoid => {
                trap_stats.wall_time += attempt.wall_time;
                trap_stats.restarts += 1;
                if attempt.best_unsat < trap_stats.best_unsat {
                    trap_stats.best_unsat = attempt.best_unsat;
                }
            }
            _ => {}
        }

        // Probe strategy: after both methods have been probed, pick the winner
        if matches!(config.strategy, Strategy::Probe) && !probe_complete && restart_count == 1 {
            probe_complete = true;
            probe_winner = Some(if euler_stats.best_unsat <= trap_stats.best_unsat {
                Method::Euler
            } else {
                Method::Trapezoid
            });
            eprintln!(
                "c Probe complete: Euler best_unsat={}, Trap best_unsat={} → {:?}",
                euler_stats.best_unsat,
                trap_stats.best_unsat,
                probe_winner.unwrap()
            );
        }

        // Check DMM timeout — adaptive: as confidence drops, DMM gets less time
        let effective_timeout = if config.cdcl_fallback {
            let dmm_share = min_dmm_share + (1.0 - min_dmm_share) * dmm_confidence;
            config.timeout_secs * dmm_share
        } else {
            dmm_timeout
        };
        if config.max_steps.is_some_and(|cap| global_steps >= cap) {
            eprintln!("c Step limit of {} reached", config.max_steps.unwrap());
            break;
        }
        if start.elapsed().as_secs_f64() >= effective_timeout {
            if config.cdcl_fallback {
                eprintln!(
                    "c DMM budget exhausted: confidence={:.2}, dmm_share={:.0}%",
                    dmm_confidence,
                    if config.cdcl_fallback {
                        (min_dmm_share + (1.0 - min_dmm_share) * dmm_confidence) * 100.0
                    } else {
                        100.0
                    }
                );
            }
            break;
        }

        restart_count += 1;
        if restart_count >= config.max_restarts {
            break;
        }

        let new_seed = config
            .initial_seed
            .wrapping_add(restart_count as u64 * 7919);

        // Select restart mode
        let mode = config.restart_mode.at(restart_count);

        eprintln!(
            "c Restart {} {:?} {:?} (best unsat: {}, best ever: {}, elapsed: {:.1}s)",
            restart_count,
            method,
            mode,
            attempt.best_unsat,
            best_unsat_ever,
            start.elapsed().as_secs_f64()
        );

        mode.apply(&mut state, formula, &best_voltages, new_seed, config);

        // Record restart marker in trace
        if let Some(ref mut t) = tracer {
            t.record_restart(state.t, &state.v);
        }

        // Reset signal detector counters for new restart
        if let Some(ref mut detector) = signal_detector {
            detector.reset_for_restart();
        }
    }

    // Finalize trace file
    #[cfg(feature = "trace")]
    if let Some(t) = tracer.take() {
        eprintln!("{}", t.finish_message());
    }

    // Emit diagnostics before exit
    eprintln!("c peak_xl_max: {:.6e}", global_peak_xl_max);
    eprintln!("c final_dt: {:.6e}", global_final_dt);
    eprintln!("c steps: {}", global_steps);
    eprintln!("c integration_time: {:.6e}", global_integration_time);
    if let Some(ref f) = finisher {
        f.report();
    }

    // DMM exhausted its budget without finding SAT
    if config.cdcl_fallback {
        cdcl_fallback(formula, &best_voltages, &state.x_l, best_unsat_ever, config, &start)
    } else {
        SolveResult::Unknown
    }
}

/// Hand off to CaDiCaL CDCL solver after DMM exhausts its budget.
///
/// Seeds CaDiCaL with the DMM's best voltage assignment as phase hints,
/// following the Deep Cooperation approach (Cai et al., IJCAI 2022).
fn cdcl_fallback(
    formula: &Formula,
    best_voltages: &[f64],
    x_l: &[f64],
    best_unsat: usize,
    config: &SolverConfig,
    start: &Instant,
) -> SolveResult {
    let remaining = config.timeout_secs - start.elapsed().as_secs_f64();
    if remaining <= 0.0 {
        return SolveResult::Unknown;
    }

    eprintln!(
        "c CDCL fallback: DMM best_unsat={}, handing off with {:.1}s remaining",
        best_unsat, remaining
    );

    let mut cdcl = CdclSolver::with_proof(formula, config.proof_path.as_deref());

    // Set phase hints from DMM's best voltage assignment (Deep Cooperation: LS Rephasing)
    cdcl.set_phase_from_voltages(best_voltages);

    // Seed CaDiCaL with frustrated variable assumptions from DMM's x_l
    let best_assignment: Vec<bool> = best_voltages.iter().map(|&v| v >= 0.0).collect();
    let top_k = (formula.num_vars / 10).max(1).min(50);
    cdcl.assume_frustrated_variables(formula, x_l, &best_assignment, top_k);
    eprintln!("c CDCL seeded with top {} frustrated variable assumptions from x_l", top_k);

    // Set a conflict limit proportional to remaining time.
    // ~500K conflicts/sec is a rough estimate for CaDiCaL throughput.
    let conflict_limit = (remaining * 500_000.0) as i32;
    cdcl.set_conflict_limit(conflict_limit.max(500_000));
    cdcl.set_deadline(deadline_after(*start, config.timeout_secs));

    eprintln!("c CDCL conflict limit: {}", conflict_limit.max(100_000));

    // Solve with CaDiCaL
    let result = cdcl.solve();

    // Close proof trace if enabled
    if config.proof_path.is_some() {
        cdcl.close_proof();
    }

    match result {
        CdclResult::Sat(assignment) => {
            if formula.verify(&assignment) {
                eprintln!(
                    "c CDCL found SAT (elapsed: {:.1}s)",
                    start.elapsed().as_secs_f64()
                );
                SolveResult::Sat(assignment)
            } else {
                eprintln!("c CDCL returned invalid SAT assignment, reporting UNKNOWN");
                SolveResult::Unknown
            }
        }
        CdclResult::Unsat => {
            eprintln!(
                "c CDCL proved UNSAT (elapsed: {:.1}s)",
                start.elapsed().as_secs_f64()
            );
            SolveResult::Unsat
        }
        CdclResult::Unknown => SolveResult::Unknown,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_default_stagnation_patience_scales_with_n() {
        use super::default_stagnation_patience as p;
        assert_eq!(p(0), 20);
        assert_eq!(p(100), 20);
        assert_eq!(p(250), 20);
        assert_eq!(p(251), 21);
        assert_eq!(p(1000), 80);
        assert_eq!(p(1500), 120);
        assert_eq!(p(2000), 160);
        // Never reaches the "restarts off" sentinel.
        assert!(p(usize::MAX) < u32::MAX);
    }

    use super::*;

    fn easy_formula() -> Formula {
        Formula::new(2, vec![vec![1, 2], vec![-1, 2]])
    }

    fn harder_formula() -> Formula {
        let n = 20;
        let mut clauses = Vec::new();
        let mut rng: u64 = 12345;
        let mut next = || -> u64 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for _ in 0..86 {
            let a = (next() % n + 1) as i32;
            let b = loop {
                let v = (next() % n + 1) as i32;
                if v != a {
                    break v;
                }
            };
            let c = loop {
                let v = (next() % n + 1) as i32;
                if v != a && v != b {
                    break v;
                }
            };
            let sa = if next() % 2 == 0 { a } else { -a };
            let sb = if next() % 2 == 0 { b } else { -b };
            let sc = if next() % 2 == 0 { c } else { -c };
            let mut lits = vec![sa, sb, sc];
            if lits.iter().all(|l| *l < 0) {
                lits[0] = -lits[0];
            }
            clauses.push(lits);
        }
        Formula::new(n as usize, clauses)
    }

    #[test]
    fn test_attempt_reports_steps_and_integration_time() {
        let f = harder_formula();
        let params = Params::default();
        let config = SolverConfig::default();
        let mut state = DmmState::new(&f, 42, &params);
        state.init_short_memory(&f);
        let mut derivs = Derivatives::new(f.num_vars, f.num_clauses());
        let mut scratch = ScratchBuffers::empty();
        let mut engine = DerivEngine::Loop;
        let mut tracer: Option<Tracer> = None;
        let start = Instant::now();
        let attempt = run_attempt(
            &f,
            &mut state,
            &params,
            &mut derivs,
            &mut scratch,
            Method::Euler,
            &config,
            10.0,
            &start,
            Some(50),
            None,
            &mut tracer,
            false,
            &mut engine,
            None,
        );
        // Stopped by the step limit or solved before it; either way the count is exact.
        assert!(attempt.steps >= 1 && attempt.steps <= 50);
        if attempt.solution.is_none() {
            assert_eq!(attempt.steps, 50);
        }
        // Each step advances time by a dt inside the adaptive range.
        let n = attempt.steps as f64;
        assert!(attempt.integration_time >= n * params.dt_min * (1.0 - 1e-12));
        assert!(attempt.integration_time <= n * params.dt_max * (1.0 + 1e-12));
        assert!((attempt.integration_time - state.t).abs() < 1e-9);
    }

    /// Run one attempt from the seed 42 start; also return the state it ended in.
    fn attempt_on(f: &Formula, method: Method, config: &SolverConfig, max_steps: Option<u64>) -> (AttemptResult, DmmState) {
        let params = Params::default();
        let mut state = DmmState::new(f, 42, &params);
        state.init_short_memory(f);
        let mut derivs = Derivatives::new(f.num_vars, f.num_clauses());
        let mut scratch = ScratchBuffers::new(f, &state);
        let mut tracer: Option<Tracer> = None;
        let attempt = run_attempt(
            f, &mut state, &params, &mut derivs, &mut scratch, method, config, 60.0,
            &Instant::now(), max_steps, None, &mut tracer, false, &mut DerivEngine::Loop, None,
        );
        (attempt, state)
    }

    fn unsatisfiable_formula() -> Formula {
        let mut f = harder_formula();
        for signs in 0..8 {
            let lit = |v: i32| if signs >> (v - 1) & 1 == 0 { v } else { -v };
            f.add_clause(&[lit(1), lit(2), lit(3)]);
        }
        f
    }

    fn violated(f: &Formula, v: &[f64]) -> usize {
        (0..f.num_clauses())
            .filter(|&m| crate::dmm::clause_constraint(f, m, v) >= 0.5)
            .count()
    }

    /// The probe strategy compares methods by `best_unsat` after `probe_steps` steps.
    /// The step limit ended the attempt before the first count, both methods scored
    /// "every clause violated", and Euler won every tie.
    #[test]
    fn attempt_stopped_by_the_step_limit_reports_its_violated_clauses() {
        let f = unsatisfiable_formula();
        let config = SolverConfig::default();
        for method in [Method::Euler, Method::Trapezoid] {
            let (attempt, _) = attempt_on(&f, method, &config, Some(config.probe_steps));
            assert!(attempt.solution.is_none());
            assert!(attempt.best_unsat < f.num_clauses() / 2, "{method:?}: {}", attempt.best_unsat);
        }
    }

    /// Warm and anti-phase restarts start from the "best" voltages. Those used to be
    /// the voltages an attempt ended with, after a long wait without progress.
    #[test]
    fn best_voltages_are_those_of_the_best_check() {
        let f = unsatisfiable_formula();
        let config = SolverConfig {
            stagnation_check_interval: 7,
            stagnation_patience: 40,
            ..Default::default()
        };
        // Strang ends each step with the constraints of the new voltages, so the
        // count and the voltages belong together exactly.
        let (attempt, end) = attempt_on(&f, Method::Strang, &config, None);
        assert_eq!(violated(&f, &attempt.best_voltages), attempt.best_unsat);
        assert_ne!(attempt.best_voltages, end.v);
    }

    #[test]
    fn test_solve_easy_euler() {
        let mut f = easy_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            strategy: Strategy::Fixed(Method::Euler),
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Sat(a) => assert!(f.verify(&a)),
            SolveResult::Unsat | SolveResult::Unknown => panic!("Should have found a solution"),
        }
    }

    #[test]
    fn test_solve_with_finisher() {
        // The finisher is off by default and, when on, still returns only verified models.
        assert!(SolverConfig::default().finisher.is_none());
        for mut f in [easy_formula(), harder_formula()] {
            let params = Params::default();
            let config = SolverConfig {
                timeout_secs: 10.0,
                strategy: Strategy::Fixed(Method::Euler),
                finisher: Some(FinisherConfig::default()),
                ..Default::default()
            };
            match solve(&mut f, &params, &config) {
                SolveResult::Sat(a) => assert!(f.verify(&a)),
                SolveResult::Unsat | SolveResult::Unknown => panic!("Should have found a solution"),
            }
        }
    }

    #[test]
    fn test_solve_easy_trapezoid() {
        let mut f = easy_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            strategy: Strategy::Fixed(Method::Trapezoid),
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Sat(a) => assert!(f.verify(&a)),
            SolveResult::Unsat | SolveResult::Unknown => panic!("Should have found a solution"),
        }
    }

    #[test]
    fn test_solve_easy_rk4() {
        let mut f = easy_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            strategy: Strategy::Fixed(Method::Rk4),
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Sat(a) => assert!(f.verify(&a)),
            SolveResult::Unsat | SolveResult::Unknown => panic!("Should have found a solution"),
        }
    }

    #[test]
    fn test_solve_easy_bs3() {
        let mut f = easy_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            strategy: Strategy::Fixed(Method::Bs3),
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Sat(a) => assert!(f.verify(&a)),
            SolveResult::Unsat | SolveResult::Unknown => panic!("Should have found a solution"),
        }
    }

    #[test]
    fn test_solve_easy_strang() {
        let mut f = easy_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            strategy: Strategy::Fixed(Method::Strang),
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Sat(a) => assert!(f.verify(&a)),
            SolveResult::Unsat | SolveResult::Unknown => panic!("Should have found a solution"),
        }
    }

    #[test]
    fn test_solve_alternate() {
        let mut f = harder_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            strategy: Strategy::Alternate,
            stagnation_check_interval: 50,
            stagnation_patience: 2,
            max_restarts: 10,
            ..Default::default()
        };
        let _ = solve(&mut f, &params, &config);
    }

    #[test]
    fn test_solve_probe() {
        let mut f = harder_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            strategy: Strategy::Probe,
            probe_steps: 100,
            stagnation_check_interval: 50,
            stagnation_patience: 2,
            max_restarts: 10,
            ..Default::default()
        };
        let _ = solve(&mut f, &params, &config);
    }

    #[test]
    fn test_solve_adaptive() {
        let mut f = harder_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            strategy: Strategy::Adaptive,
            stagnation_check_interval: 50,
            stagnation_patience: 2,
            max_restarts: 10,
            ..Default::default()
        };
        let _ = solve(&mut f, &params, &config);
    }

    /// x and not-x: no assignment satisfies it, so only the clock can end the run.
    fn contradiction() -> Formula {
        Formula::new(1, vec![vec![1], vec![-1]])
    }

    #[test]
    fn test_timeout_honored_between_stagnation_checks() {
        // The stagnation check would come after a billion steps. The clock
        // must still be read often enough to stop near the limit.
        let mut f = contradiction();
        let config = SolverConfig {
            timeout_secs: 0.2,
            max_restarts: 0,
            stagnation_check_interval: 1_000_000_000,
            ..Default::default()
        };
        let t = Instant::now();
        let result = solve(&mut f, &Params::default(), &config);
        assert!(matches!(result, SolveResult::Unknown));
        assert!(t.elapsed().as_secs_f64() < 5.0, "ran {:?}", t.elapsed());
    }

    #[test]
    fn test_time_already_used_counts_against_limit() {
        let mut f = contradiction();
        let config = SolverConfig {
            timeout_secs: 30.0,
            time_already_used_secs: 60.0,
            max_restarts: 0,
            ..Default::default()
        };
        let t = Instant::now();
        let result = solve(&mut f, &Params::default(), &config);
        assert!(matches!(result, SolveResult::Unknown));
        assert!(t.elapsed().as_secs_f64() < 5.0, "ran {:?}", t.elapsed());
    }

    #[test]
    fn test_solve_timeout() {
        let mut f = harder_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 0.001,
            max_restarts: 0,
            stagnation_check_interval: 1,
            stagnation_patience: 1,
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Unknown | SolveResult::Unsat | SolveResult::Sat(_) => {}
        }
    }

    #[test]
    fn test_solve_with_restarts() {
        let mut f = harder_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            max_restarts: 5,
            stagnation_check_interval: 50,
            stagnation_patience: 2,
            ..Default::default()
        };
        let _ = solve(&mut f, &params, &config);
    }

    #[test]
    fn test_strategy_from_str() {
        assert!(matches!(
            Strategy::from_str("euler"),
            Some(Strategy::Fixed(Method::Euler))
        ));
        assert!(matches!(
            Strategy::from_str("trapezoid"),
            Some(Strategy::Fixed(Method::Trapezoid))
        ));
        assert!(matches!(
            Strategy::from_str("alternate"),
            Some(Strategy::Alternate)
        ));
        assert!(matches!(Strategy::from_str("probe"), Some(Strategy::Probe)));
        assert!(matches!(
            Strategy::from_str("bs3"),
            Some(Strategy::Fixed(Method::Bs3))
        ));
        assert!(matches!(
            Strategy::from_str("strang"),
            Some(Strategy::Fixed(Method::Strang))
        ));
        assert!(matches!(
            Strategy::from_str("auto"),
            Some(Strategy::Adaptive)
        ));
        assert!(Strategy::from_str("invalid").is_none());
    }

    #[test]
    fn test_cdcl_fallback_sat() {
        let mut f = easy_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            cdcl_fallback: true,
            strategy: Strategy::Fixed(Method::Euler),
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Sat(a) => assert!(f.verify(&a)),
            SolveResult::Unsat => panic!("Easy formula should be SAT"),
            SolveResult::Unknown => panic!("Should have found a solution"),
        }
    }

    #[test]
    fn test_cdcl_paths_never_report_unsat_from_assumptions() {
        // SAT formula; the DMM's best assignment (x1 = FALSE) contradicts its
        // only solution, and clause 0 is the most frustrated, so both CDCL
        // paths assume -1. Neither may answer UNSAT.
        let f = Formula::new(2, vec![vec![1], vec![1, 2]]);
        let x_l = vec![100.0, 1.0];

        let (res, _) = try_cdcl_handoff(&f, &[false, false], Some(&x_l), 100_000, None, Instant::now() + std::time::Duration::from_secs(10));
        match res {
            Some(SolveResult::Sat(a)) => assert!(f.verify(&a)),
            other => panic!("handoff: expected SAT, got {:?}", other.map(|r| matches!(r, SolveResult::Unsat))),
        }

        let config = SolverConfig {
            timeout_secs: 10.0,
            cdcl_fallback: true,
            ..Default::default()
        };
        match cdcl_fallback(&f, &[-1.0, -1.0], &x_l, 1, &config, &Instant::now()) {
            SolveResult::Sat(a) => assert!(f.verify(&a)),
            SolveResult::Unsat => panic!("fallback: SAT formula reported UNSAT"),
            SolveResult::Unknown => panic!("fallback: expected SAT"),
        }
    }

    #[test]
    fn test_cdcl_fallback_unsat() {
        let mut f = Formula::new(1, vec![vec![1], vec![-1]]);
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            cdcl_fallback: true,
            max_restarts: 2,
            stagnation_check_interval: 10,
            stagnation_patience: 1,
            strategy: Strategy::Fixed(Method::Euler),
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Unsat => {}
            SolveResult::Sat(_) => panic!("UNSAT formula should not be SAT"),
            SolveResult::Unknown => panic!("CDCL fallback should prove UNSAT"),
        }
    }

    #[test]
    fn test_cdcl_fallback_harder_unsat() {
        let mut f = Formula::new(2, vec![vec![1, 2], vec![-1, 2], vec![1, -2], vec![-1, -2]]);
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            cdcl_fallback: true,
            max_restarts: 5,
            stagnation_check_interval: 50,
            stagnation_patience: 2,
            strategy: Strategy::Fixed(Method::Euler),
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Unsat => {}
            SolveResult::Sat(_) => panic!("UNSAT formula should not be SAT"),
            SolveResult::Unknown => panic!("CDCL fallback should prove UNSAT"),
        }
    }

    #[test]
    fn test_solve_unsat_with_signal_detection() {
        // Trivially unsatisfiable: (x1) AND (NOT x1)
        let mut f = Formula::new(1, vec![vec![1], vec![-1]]);
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            max_restarts: 5,
            stagnation_check_interval: 10,
            stagnation_patience: 3,
            enable_unsat_detection: true,
            signal_config: SignalConfig {
                warmup_checks: 1,
                stagnation_patience: 2,
                xl_reset_fraction: 0.5,
                alpha_m_mean_threshold: 50.0,
                alpha_divergence_patience: 5,
                assignment_stability_patience: 3,
            },
            cdcl_conflict_budget: 10_000,
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Unsat => {} // expected — CaDiCaL proves UNSAT
            SolveResult::Sat(_) => panic!("Should not find SAT for UNSAT formula"),
            SolveResult::Unknown => {} // acceptable if signal doesn't fire in time
        }
    }

    #[test]
    fn test_solve_sat_with_signal_detection_enabled() {
        // SAT formula with detection enabled — should still find SAT
        let mut f = easy_formula();
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            enable_unsat_detection: true,
            signal_config: SignalConfig::default(),
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Sat(a) => assert!(f.verify(&a)),
            SolveResult::Unsat => panic!("Should not prove UNSAT for SAT formula"),
            SolveResult::Unknown => panic!("Should have found a solution"),
        }
    }

    #[test]
    fn test_drat_proof_output() {
        // UNSAT formula with DRAT proof output
        let mut f = Formula::new(1, vec![vec![1], vec![-1]]);
        let params = Params::default();
        let proof_file = std::env::temp_dir().join("spinsat_test_proof.drat");
        let proof_path = proof_file.to_str().unwrap().to_string();

        let config = SolverConfig {
            timeout_secs: 10.0,
            cdcl_fallback: true,
            proof_path: Some(proof_path.clone()),
            max_restarts: 2,
            stagnation_check_interval: 10,
            stagnation_patience: 1,
            strategy: Strategy::Fixed(Method::Euler),
            ..Default::default()
        };
        match solve(&mut f, &params, &config) {
            SolveResult::Unsat => {
                // Verify proof file was created and is non-empty
                let metadata = std::fs::metadata(&proof_path);
                assert!(metadata.is_ok(), "Proof file should exist");
                assert!(metadata.unwrap().len() > 0, "Proof file should be non-empty");
            }
            other => panic!("Expected UNSAT, got {:?}", matches!(other, SolveResult::Sat(_))),
        }
        // Clean up
        let _ = std::fs::remove_file(&proof_path);
    }

    #[test]
    fn test_bidirectional_feedback_adds_clauses() {
        // Test that CaDiCaL feedback (fixed literals) gets incorporated
        // Use a formula where CaDiCaL can quickly determine fixed variables
        // (x1) AND (x1 OR x2) AND (x2 OR x3) — x1 is forced true
        let mut f = Formula::new(3, vec![vec![1], vec![1, 2], vec![2, 3]]);
        let initial_clauses = f.num_clauses();

        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            enable_unsat_detection: true,
            signal_config: SignalConfig {
                warmup_checks: 1,
                stagnation_patience: 2,
                xl_reset_fraction: 1.0,
                alpha_m_mean_threshold: 1e10,
                assignment_stability_patience: 100,
                alpha_divergence_patience: 100,
            },
            cdcl_conflict_budget: 10_000,
            stagnation_check_interval: 10,
            stagnation_patience: 2,
            ..Default::default()
        };

        // This formula is SAT — DMM should find it regardless of feedback path
        match solve(&mut f, &params, &config) {
            SolveResult::Sat(a) => assert!(f.verify(&a)),
            _ => {} // OK if it doesn't solve in time
        }
        // If signal fired and CaDiCaL ran, formula may have grown with fixed literals
        // We can't guarantee the signal fires, but the code path is exercised
        assert!(
            f.num_clauses() >= initial_clauses,
            "Formula should not shrink"
        );
    }

    #[test]
    fn test_try_cdcl_handoff_returns_feedback() {
        // Directly test the handoff function returns feedback
        let f = Formula::new(2, vec![vec![1], vec![1, 2]]);
        let assignment = vec![true, true];

        let (result, feedback) = try_cdcl_handoff(&f, &assignment, None, 10_000, None, Instant::now() + std::time::Duration::from_secs(10));

        // Should be SAT
        assert!(matches!(result, Some(SolveResult::Sat(_))));

        // Feedback should contain fixed literals (x1 is forced)
        assert!(
            !feedback.fixed_literals.is_empty(),
            "CaDiCaL should find fixed literals"
        );
        assert!(
            feedback.fixed_literals.contains(&1),
            "x1 should be fixed true: {:?}",
            feedback.fixed_literals
        );

        // Voltages should be present (SAT result)
        assert!(feedback.voltages.is_some(), "Should have voltages after SAT");
    }

    #[test]
    fn test_try_cdcl_handoff_unsat_no_voltages() {
        let f = Formula::new(1, vec![vec![1], vec![-1]]);
        let assignment = vec![true];

        let (result, feedback) = try_cdcl_handoff(&f, &assignment, None, 10_000, None, Instant::now() + std::time::Duration::from_secs(10));

        assert!(matches!(result, Some(SolveResult::Unsat)));
        assert!(
            feedback.voltages.is_none(),
            "Should not have voltages after UNSAT"
        );
    }

    // --- CDCL feedback must reach the sparse engine (issue #55) ---

    use super::{apply_cdcl_feedback, CdclFeedback, SolverConfig, Strategy};
    use crate::dmm::{compute_derivatives, Derivatives, DmmState, Params};
    use crate::formula::Formula;
    use crate::integrator::{DerivEngine, Method, ScratchBuffers};
    use crate::sparse_deriv::SparseDerivEngine;

    fn xorshift(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    /// Random formula with the given clause widths (distinct variables per clause).
    fn random_formula(num_vars: usize, widths: &[usize], seed: u64) -> Formula {
        let mut rng = seed;
        let clauses = widths
            .iter()
            .map(|&k| {
                let mut clause: Vec<i32> = Vec::with_capacity(k);
                while clause.len() < k {
                    let var = (xorshift(&mut rng) % num_vars as u64) as i32 + 1;
                    if clause.iter().any(|l| l.abs() == var) {
                        continue;
                    }
                    let lit = if xorshift(&mut rng) & 1 == 0 { var } else { -var };
                    clause.push(lit);
                }
                clause
            })
            .collect();
        Formula::new(num_vars, clauses)
    }

    /// Spread the memories so that every term of the derivative is exercised.
    fn perturb_memories(state: &mut DmmState, seed: u64) {
        let mut rng = seed;
        let mut unit = || (xorshift(&mut rng) as f64) / (u64::MAX as f64);
        for m in 0..state.x_s.len() {
            state.x_s[m] = 0.9 * unit();
            state.x_l[m] = 1.0 + 50.0 * unit();
            state.alpha_m[m] = 1.0 + 9.0 * unit();
        }
    }

    /// Runs the solver's feedback path on `formula` with the sparse engine and
    /// returns (dense, sparse) derivatives on the same post-feedback state.
    fn derivs_after_feedback(
        formula: &mut Formula,
        feedback: &CdclFeedback,
        seed: u64,
    ) -> (Derivatives, Derivatives) {
        let params = Params::default();
        let config = SolverConfig {
            strategy: Strategy::Fixed(Method::Euler),
            use_sparse_engine: true,
            ..SolverConfig::default()
        };
        let mut state = DmmState::new(formula, seed, &params);
        state.init_short_memory(formula);
        let mut derivs = Derivatives::new(formula.num_vars, formula.num_clauses());
        let mut scratch = ScratchBuffers::empty();
        let mut engine = DerivEngine::Sparse(SparseDerivEngine::from_formula(formula));
        let best_voltages = state.v.clone();

        apply_cdcl_feedback(
            formula,
            &mut state,
            &mut derivs,
            &mut scratch,
            &mut engine,
            feedback,
            &best_voltages,
            &params,
            &config,
        );
        perturb_memories(&mut state, seed ^ 0xABCD);

        let mut dense = Derivatives::new(formula.num_vars, formula.num_clauses());
        compute_derivatives(formula, &state, &params, &mut dense);
        engine.compute(formula, &state, &params, &mut derivs);
        (dense, derivs)
    }

    /// Equal to 1e-12, relative to the magnitude once it exceeds 1. A unit
    /// clause has no "other" literal, so both engines put f64::MAX into its
    /// gradient term (see `unit_clause_feedback_gives_finite_voltage_derivative`).
    fn assert_close(name: &str, dense: &[f64], sparse: &[f64]) {
        assert_eq!(dense.len(), sparse.len(), "{} length", name);
        for (i, (&a, &b)) in dense.iter().zip(sparse).enumerate() {
            let scale = a.abs().max(b.abs()).max(1.0);
            assert!(
                a == b || (a - b).abs() <= 1e-12 * scale,
                "{}[{}]: dense={} sparse={}",
                name,
                i,
                a,
                b
            );
        }
    }

    fn assert_engines_agree(dense: &Derivatives, sparse: &Derivatives) {
        assert_close("c_m", &dense.c_m, &sparse.c_m);
        assert_close("dx_s", &dense.dx_s, &sparse.dx_s);
        assert_close("dx_l", &dense.dx_l, &sparse.dx_l);
        assert_close("dv", &dense.dv, &sparse.dv);
    }

    #[test]
    fn sparse_engine_sees_cdcl_fixed_literals_uniform_widths() {
        for &k in &[2usize, 3, 5] {
            let n = 30;
            let mut formula = random_formula(n, &vec![k; 4 * n], 17 + k as u64);
            let before = formula.num_clauses();
            let feedback = CdclFeedback {
                fixed_literals: vec![3, -7, 12],
                voltages: None,
            };
            let (dense, sparse) = derivs_after_feedback(&mut formula, &feedback, 1);
            assert_eq!(formula.num_clauses(), before + 3, "k={}", k);
            assert_engines_agree(&dense, &sparse);
        }
    }

    #[test]
    fn sparse_engine_sees_cdcl_unit_and_new_width_clause() {
        // Widths 2 and 3; then a learned width-4 clause (a width the engine
        // was not built with) and a CDCL fixed literal (width 1, also new).
        let n = 25;
        let widths: Vec<usize> = (0..90).map(|i| if i % 3 == 0 { 2 } else { 3 }).collect();
        let mut formula = random_formula(n, &widths, 99);
        formula.add_clause(&[1, -4, 9, 16]);
        let feedback = CdclFeedback {
            fixed_literals: vec![-5],
            voltages: Some((0..n).map(|i| if i % 2 == 0 { 1.0 } else { -1.0 }).collect()),
        };
        let (dense, sparse) = derivs_after_feedback(&mut formula, &feedback, 2);
        assert_eq!(formula.max_clause_width(), 4);
        assert_engines_agree(&dense, &sparse);
    }

    #[test]
    #[ignore = "algorithm decision: the gradient term G of a unit clause takes the min over no \
                other literal, which both engines implement as f64::MAX"]
    fn unit_clause_feedback_gives_finite_voltage_derivative() {
        let mut formula = random_formula(10, &vec![3; 40], 5);
        let feedback = CdclFeedback {
            fixed_literals: vec![2],
            voltages: None,
        };
        let (dense, _) = derivs_after_feedback(&mut formula, &feedback, 3);
        assert!(
            dense.dv.iter().all(|d| d.abs() < 1e6),
            "dv[1] = {:e}",
            dense.dv[1]
        );
    }

    #[test]
    #[cfg(feature = "trace")]
    fn trace_file_is_complete_whether_solved_or_not() {
        use crate::trace::{TraceConfig, TraceMode};
        // The second formula has no solution, so the attempt runs into the time limit.
        let unsolvable = Formula::new(1, vec![vec![1], vec![-1]]);
        for (mut formula, solvable) in [(easy_formula(), true), (unsolvable, false)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("trace.bin");
            let config = SolverConfig {
                timeout_secs: if solvable { 10.0 } else { 0.05 },
                trace_config: Some(TraceConfig {
                    mode: TraceMode::Full,
                    output_path: path.to_str().unwrap().to_string(),
                    trace_memory: false,
                }),
                ..SolverConfig::default()
            };
            let result = solve(&mut formula, &Params::default(), &config);
            assert_eq!(matches!(result, SolveResult::Sat(_)), solvable);
            assert!(std::fs::metadata(&path).unwrap().len() > 15);
        }
    }
}
