//! Many seeds of one formula at once, on one core.
//!
//! The solver's step reads and writes voltages scattered over memory, so with
//! one run most of the time goes into collecting and distributing them. Here
//! [`LANES`] runs of the same formula, each from its own seed, advance side by
//! side: a variable's voltages in all of them lie next to each other, so one
//! vector load reads them and no sum has to wait for another.
//!
//! Every run takes exactly the steps it takes alone (`tests/batch.rs`): the
//! arithmetic is that of `kernel::clause_any`, term by term and in the same
//! order, and each run keeps its own time step, restarts and stopping point.
//! When a run ends, the next seed takes its place.
//!
//! This is for measuring how often and how fast a formula is solved. It does
//! not make one solve faster.

mod wide;

use std::time::Instant;

use crate::dmm::{count_unsat, extract_assignment, Derivatives, DmmState, Params};
use crate::finisher::{Finisher, NearMissTracker};
use crate::formula::Formula;
use crate::integrator::{euler_step, Method};
use crate::kernel::{max_with, Kernel};
use crate::solver::{RestartMode, SolverConfig, Strategy};
use wide::Wide;

/// Runs that advance side by side.
pub const LANES: usize = 8;

/// With this many runs left and no seed waiting, they are finished one at a
/// time: a step of the batch costs about as much as three single steps.
const FEW: usize = 2;

/// One value of each run, on one cache line.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Lanes([f64; LANES]);

const ZERO: Lanes = Lanes([0.0; LANES]);
const ONE: Lanes = Lanes([1.0; LANES]);

/// What a step needs of a clause besides its literals, side by side: in arrays
/// of their own, the four would lie a multiple of 4096 bytes apart, and the
/// processor would take a store to one for a store to the others.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Memory {
    x_s: Lanes,
    x_l: Lanes,
    alpha_m: Lanes,
    c_m: Lanes,
}

/// What one seed did.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SeedResult {
    pub seed: u64,
    /// The satisfying assignment, if one was found.
    pub solution: Option<Vec<bool>>,
    /// Integration steps over all restarts: those of a single run with this seed.
    pub steps: u64,
    pub restarts: u32,
    pub integration_time: f64,
    pub peak_xl_max: f64,
    pub final_dt: f64,
    /// Fewest violated clauses at any check.
    pub best_unsat: usize,
    /// The time limit ended this run (or came before it began), so `steps`
    /// depends on the machine.
    pub out_of_time: bool,
}

/// Why `solve_seeds` cannot run this configuration, if it cannot. It covers
/// plain Euler with restarts and the finisher.
pub fn unsupported(params: &Params, config: &SolverConfig) -> Option<&'static str> {
    if !matches!(config.strategy, Strategy::Fixed(Method::Euler)) {
        Some("a method other than Euler")
    } else if config.fast_kernel {
        Some("the fast kernel")
    } else if config.use_sparse_engine {
        Some("the sparse engine")
    } else if config.enable_ser {
        Some("SER")
    } else if config.cdcl_fallback || config.enable_unsat_detection {
        Some("CaDiCaL")
    } else if params.activity_threshold > 0.0 {
        Some("clause skipping")
    } else {
        #[cfg(feature = "trace")]
        if config.trace_config.is_some() {
            return Some("traces");
        }
        None
    }
}

/// Memory `solve_seeds` takes beside the formula and one run's own state.
pub fn bytes(formula: &Formula) -> u64 {
    let (n, m) = (formula.num_vars as u64, formula.num_clauses() as u64);
    // Voltages, their sums, the clauses, and two voltage vectors in each `Run`.
    (2 * n + 1) * size_of::<Lanes>() as u64 + m * size_of::<Memory>() as u64 + 2 * 8 * n * LANES as u64
}

/// Consecutive clauses, from where the last run ends to `end`, of `width`
/// literals on that many variables. Width 0 is for all others.
struct ClauseRun {
    width: usize,
    end: usize,
}

/// The state of all runs, and the step over it.
struct Batch<'a> {
    formula: &'a Formula,
    params: &'a Params,
    /// The clauses in order, cut where the width changes.
    runs: Vec<ClauseRun>,
    widest: usize,
    max_xl: f64,
    v: Vec<Lanes>,
    memory: Vec<Memory>,
    dv: Vec<Lanes>,
    /// The step the memories still have to take, from their C_m: they
    /// are brought up to date when the next step reads them, which saves a
    /// pass over the clauses. 0 where there is nothing to do.
    dt: Lanes,
}

/// What a step tells about each run.
struct StepInfo {
    /// Clauses with C_m >= 1/2 before the step.
    unsat: [usize; LANES],
    /// Largest x_l before the step.
    peak_xl: [f64; LANES],
}

impl<'a> Batch<'a> {
    fn new(formula: &'a Formula, params: &'a Params) -> Self {
        let (n, m) = (formula.num_vars, formula.num_clauses());
        let mut runs: Vec<ClauseRun> = Vec::new();
        for i in 0..m {
            let c = formula.clause(i);
            let repeats = (1..c.len()).any(|i| c[..i].iter().any(|l| l.0 == c[i].0));
            let width = if repeats || !(2..=5).contains(&c.len()) { 0 } else { c.len() };
            match runs.last_mut() {
                Some(run) if run.width == width => run.end += 1,
                _ => runs.push(ClauseRun { width, end: i + 1 }),
            }
        }
        Batch {
            formula,
            params,
            runs,
            widest: formula.max_clause_width(),
            max_xl: 0.0,
            v: vec![ZERO; n],
            memory: vec![Memory { x_s: ZERO, x_l: ONE, alpha_m: ONE, c_m: ZERO }; m],
            dv: vec![ZERO; n],
            dt: ZERO,
        }
    }

    /// Put `state` into a lane.
    fn load(&mut self, lane: usize, state: &DmmState) {
        self.max_xl = state.max_xl;
        self.dt.0[lane] = 0.0;
        for (v, &x) in self.v.iter_mut().zip(&state.v) {
            v.0[lane] = x;
        }
        for (i, c) in self.memory.iter_mut().enumerate() {
            c.x_s.0[lane] = state.x_s[i];
            c.x_l.0[lane] = state.x_l[i];
            c.alpha_m.0[lane] = state.alpha_m[i];
        }
    }

    /// Bring a lane's memories up to date.
    fn settle(&mut self, lane: usize) {
        let dt = std::mem::take(&mut self.dt.0[lane]);
        if dt == 0.0 {
            return;
        }
        let p = self.params;
        for m in &mut self.memory {
            let c = m.c_m.0[lane];
            let (xs, xl) = (&mut m.x_s.0[lane], &mut m.x_l.0[lane]);
            let dx_s = p.beta * (*xs + p.epsilon) * (c - p.gamma);
            let dx_l = m.alpha_m.0[lane] * (c - p.delta);
            *xs = (*xs + dx_s * dt).clamp(0.0, 1.0);
            *xl = (*xl + dx_l * dt).clamp(1.0, self.max_xl);
        }
    }

    /// Take a lane's state out. Its time is the caller's.
    fn store(&mut self, lane: usize, state: &mut DmmState) {
        self.settle(lane);
        for (v, x) in self.v.iter().zip(&mut state.v) {
            *x = v.0[lane];
        }
        for (i, c) in self.memory.iter().enumerate() {
            state.x_s[i] = c.x_s.0[lane];
            state.x_l[i] = c.x_l.0[lane];
            state.alpha_m[i] = c.alpha_m.0[lane];
        }
    }

    fn voltages(&self, lane: usize) -> Vec<f64> {
        self.v.iter().map(|v| v.0[lane]).collect()
    }

    /// One Euler step of every lane. `self.dt` holds their steps afterwards.
    fn step(&mut self, kernel: Kernel) -> StepInfo {
        // Safety: `runnable` checks for the instructions.
        match kernel {
            #[cfg(target_arch = "x86_64")]
            Kernel::Avx512 if kernel.runnable() && full_avx512() => unsafe { step_avx512(self) },
            #[cfg(target_arch = "x86_64")]
            Kernel::Avx2 | Kernel::Avx512 if kernel.runnable() => unsafe { step_avx2(self) },
            #[cfg(target_arch = "aarch64")]
            Kernel::Neon => unsafe { step_body::<wide::Neon>(self) },
            _ => unsafe { step_body::<wide::Plain>(self) },
        }
    }
}

/// The step needs more of AVX-512 than the single kernels do: masks of eight
/// bits, which every AVX-512 CPU but the Xeon Phi has.
#[cfg(target_arch = "x86_64")]
fn full_avx512() -> bool {
    std::arch::is_x86_feature_detected!("avx512dq") && std::arch::is_x86_feature_detected!("avx512vl")
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f,avx512dq,avx512vl,avx2")]
unsafe fn step_avx512(b: &mut Batch) -> StepInfo {
    step_body::<wide::Avx512>(b)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn step_avx2(b: &mut Batch) -> StepInfo {
    step_body::<wide::Avx2>(b)
}

/// The clause loop's view of the state: plain slices, so that the compiler
/// knows a store does not move them.
struct View<'a> {
    v: &'a [Lanes],
    memory: &'a mut [Memory],
    dv: &'a mut [Lanes],
}

/// Values that stay the same through a step.
struct Fixed<W> {
    zero: W,
    minus_zero: W,
    half: W,
    one: W,
    beta: W,
    gamma: W,
    delta: W,
    epsilon: W,
    zeta: W,
    max_xl: W,
    dt: W,
    rigidity_linear: bool,
}

struct Tally<W> {
    unsat: W,
    peak: W,
}

/// Safety: see `Wide`.
#[inline(always)]
unsafe fn step_body<W: Wide>(b: &mut Batch) -> StepInfo {
    let p = b.params;
    let f = Fixed {
        zero: W::splat(0.0),
        minus_zero: W::splat(-0.0),
        half: W::splat(0.5),
        one: W::splat(1.0),
        beta: W::splat(p.beta),
        gamma: W::splat(p.gamma),
        delta: W::splat(p.delta),
        epsilon: W::splat(p.epsilon),
        zeta: W::splat(p.zeta),
        max_xl: W::splat(b.max_xl),
        dt: W::load(&b.dt),
        rigidity_linear: p.rigidity_linear,
    };
    let mut tally = Tally { unsat: f.zero, peak: f.zero };
    b.dv.fill(ZERO);
    let formula = b.formula;
    let (starts, lits) = (formula.starts(), formula.packed());
    let m = formula.num_clauses();
    assert!(b.v.len() == formula.num_vars && b.dv.len() == formula.num_vars);
    let mut view = View {
        v: &b.v,
        memory: &mut b.memory[..m],
        dv: &mut b.dv,
    };
    let mut here = vec![f.one.lt(f.zero); b.widest];
    let mut from = 0;
    for run in &b.runs {
        // Safety: the runs cover the clauses, and `starts` has one more entry.
        let first = *starts.get_unchecked(from);
        match run.width {
            3 => clauses::<W, 3>(&mut view, from..run.end, &lits[first..], &f, &mut tally),
            2 => clauses::<W, 2>(&mut view, from..run.end, &lits[first..], &f, &mut tally),
            4 => clauses::<W, 4>(&mut view, from..run.end, &lits[first..], &f, &mut tally),
            5 => clauses::<W, 5>(&mut view, from..run.end, &lits[first..], &f, &mut tally),
            _ => {
                for m in from..run.end {
                    let c = &lits[starts[m]..starts[m + 1]];
                    clause_any(&mut view, m, c, &f, &mut tally, &mut here);
                }
            }
        }
        from = run.end;
    }

    let mut max_dv = f.zero;
    for d in &b.dv {
        let d = W::load(d);
        // |d| is the larger of d and -d.
        max_dv = d.xor(f.minus_zero).max(d).max(max_dv);
    }
    let mut dt = ZERO;
    max_dv.store(&mut dt);
    dt.0 = dt.0.map(|m| if m > 0.0 { p.dt_max.min(1.0 / m).max(p.dt_min) } else { p.dt_max });
    b.dt = dt;
    let (dt, low) = (W::load(&dt), W::splat(-1.0));
    for (v, d) in b.v.iter_mut().zip(&b.dv) {
        W::load(v).add(W::load(d).mul(dt)).clamp(low, f.one).store(v);
    }

    let (mut unsat, mut peak) = (ZERO, ZERO);
    tally.unsat.store(&mut unsat);
    tally.peak.store(&mut peak);
    StepInfo { unsat: unsat.0.map(|u| u as usize), peak_xl: peak.0 }
}

/// The sign bit of a negated literal, 0 of a plain one.
#[inline(always)]
unsafe fn sign_of<W: Wide>(lit: u32) -> W {
    W::splat(f64::from_bits(((lit & 1) as u64) << 63))
}

/// A clause's smallest L = (1 - q v) / 2, the second smallest, and the voltage
/// pull (q - v) / 2 of the smallest one's literal.
struct Minima<W> {
    min: W,
    second: W,
    pull: W,
}

/// The clause's memories brought up to date, its minima, and the weights of
/// its gradient and rigidity terms.
#[inline(always)]
unsafe fn weigh<W: Wide>(
    b: &mut View,
    m: usize,
    lits: &[u32],
    f: &Fixed<W>,
    tally: &mut Tally<W>,
    here: &mut [W::Mask],
) -> (Minima<W>, W, W) {
    let c = b.memory.get_unchecked_mut(m);
    let old = W::load(&c.c_m);
    let (xs, xl) = (W::load(&c.x_s), W::load(&c.x_l));
    let dx_s = f.beta.mul(xs.add(f.epsilon)).mul(old.sub(f.gamma));
    let dx_l = W::load(&c.alpha_m).mul(old.sub(f.delta));
    let xs = xs.add(dx_s.mul(f.dt)).clamp(f.zero, f.one);
    let xl = xl.add(dx_l.mul(f.dt)).clamp(f.one, f.max_xl);
    xs.store(&mut c.x_s);
    xl.store(&mut c.x_l);
    tally.peak = xl.max(tally.peak);

    // As in `kernel::clause_any`: both minima start at 1, and a tie keeps the
    // first literal. `here[i]` is where literal i is the smallest.
    let mut s = Minima { min: f.one, second: f.one, pull: f.zero };
    for (i, &lit) in lits.iter().enumerate() {
        // Safety: a formula's literals are below its number of variables.
        let (v, sign) = (W::load(b.v.get_unchecked((lit >> 1) as usize)), sign_of::<W>(lit));
        let l = f.half.mul(f.one.sub(v.xor(sign)));
        let pull = f.half.mul(f.one.xor(sign).sub(v));
        let less = l.lt(s.min);
        // The larger of l and the old minimum, unless the old second is smaller.
        s.second = s.min.max(l).min(s.second);
        s.min = l.min(s.min);
        if i == 0 {
            // The first literal, unless a later one is smaller.
            here[0] = f.zero.lt(f.one);
            s.pull = pull;
        } else {
            for h in &mut here[..i] {
                *h = W::and_not(*h, less);
            }
            here[i] = less;
            s.pull = W::pick(less, pull, s.pull);
        }
    }
    s.min.store(&mut c.c_m);
    tally.unsat = tally.unsat.add(W::pick(s.min.lt(f.half), f.zero, f.one));

    let c_factor = if f.rigidity_linear { f.one } else { s.min };
    let h = f.one.add(f.zeta.mul(xl)).mul(c_factor).mul(f.one.sub(xs)).mul(s.pull);
    (s, xl.mul(xs), h)
}

/// Clauses of K literals on K different variables; `lits` starts with theirs.
#[inline(always)]
unsafe fn clauses<W: Wide, const K: usize>(
    b: &mut View,
    range: std::ops::Range<usize>,
    lits: &[u32],
    f: &Fixed<W>,
    tally: &mut Tally<W>,
) {
    for (m, lits) in range.zip(lits.as_chunks::<K>().0) {
        clause(b, m, lits, f, tally);
    }
}

#[inline(always)]
unsafe fn clause<W: Wide, const K: usize>(b: &mut View, m: usize, lits: &[u32; K], f: &Fixed<W>, tally: &mut Tally<W>) {
    let mut here = [f.one.lt(f.zero); K];
    let (s, fs, h) = weigh(b, m, lits, f, tally, &mut here);
    for (&lit, &here) in lits.iter().zip(&here) {
        let g = fs.xor(sign_of(lit)).mul(W::pick(here, s.second, s.min));
        let dv = b.dv.get_unchecked_mut((lit >> 1) as usize);
        // The minimum literal gets the rigidity term after its gradient term;
        // the others get -0.0, which changes nothing.
        W::load(dv).add(g).add(W::pick(here, h, f.minus_zero)).store(dv);
    }
}

/// Any clause: the rigidity term follows every gradient term, since the
/// minimum literal's variable may occur again.
#[inline(always)]
unsafe fn clause_any<W: Wide>(
    b: &mut View,
    m: usize,
    lits: &[u32],
    f: &Fixed<W>,
    tally: &mut Tally<W>,
    here: &mut [W::Mask],
) {
    let (s, fs, h) = weigh(b, m, lits, f, tally, here);
    for (&lit, &here) in lits.iter().zip(&*here) {
        let g = fs.xor(sign_of(lit)).mul(W::pick(here, s.second, s.min));
        let dv = b.dv.get_unchecked_mut((lit >> 1) as usize);
        W::load(dv).add(g).store(dv);
    }
    for (&lit, &here) in lits.iter().zip(&*here) {
        let dv = b.dv.get_unchecked_mut((lit >> 1) as usize);
        W::load(dv).add(W::pick(here, h, f.minus_zero)).store(dv);
    }
}

/// Where a run is between two steps, and how it goes on: the bookkeeping of
/// `solver::run_attempt` and `solver::solve` for one seed.
struct Run {
    seed: u64,
    finisher: Option<(Finisher, NearMissTracker)>,
    t: f64,
    last_alpha_adjust_t: f64,
    // This attempt.
    step: u64,
    step_limit: u64,
    stagnation: u32,
    attempt_best: usize,
    attempt_voltages: Vec<f64>,
    // All attempts.
    best_ever: usize,
    best_voltages: Vec<f64>,
    restarts: u32,
    steps_before: u64,
    time_before: f64,
    peak_xl: f64,
    last_dt: f64,
}

/// What a run does next.
enum Next {
    Step,
    Restart(RestartMode, u64),
    Done(Option<Vec<bool>>, bool),
}

impl Run {
    fn new(seed: u64, formula: &Formula, state: &DmmState, config: &SolverConfig) -> Run {
        Run {
            seed,
            finisher: config
                .finisher
                .as_ref()
                .map(|c| (Finisher::new(formula, c.clone()), NearMissTracker::new(c.max_unsat))),
            t: 0.0,
            last_alpha_adjust_t: 0.0,
            step: 0,
            step_limit: config.max_steps.unwrap_or(u64::MAX),
            stagnation: 0,
            attempt_best: formula.num_clauses(),
            attempt_voltages: state.v.clone(),
            best_ever: formula.num_clauses(),
            best_voltages: state.v.clone(),
            restarts: 0,
            steps_before: 0,
            time_before: 0.0,
            peak_xl: 0.0,
            last_dt: 0.0,
        }
    }

    /// After a step in which `unsat` clauses were violated. `late` is whether
    /// the time limit has passed, `v` the voltages after the step.
    fn after_step(
        &mut self,
        formula: &Formula,
        config: &SolverConfig,
        unsat: usize,
        late: bool,
        deadline: Option<Instant>,
        v: impl Fn() -> Vec<f64>,
    ) -> Next {
        self.step += 1;
        if unsat == 0 {
            let found = extract_assignment(&v());
            if formula.verify(&found) {
                self.finish_attempt();
                return Next::Done(Some(found), false);
            }
        }
        if let Some((finisher, tracker)) = self.finisher.as_mut() {
            if tracker.observe(unsat.min(finisher.config().max_unsat + 1)) {
                let budget = (finisher.config().budget_per_var * formula.num_vars as f64).ceil() as u64;
                let seed = self
                    .seed
                    .wrapping_add(finisher.runs.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                if let Some(found) = finisher.run(&extract_assignment(&v()), budget, seed, deadline) {
                    if formula.verify(&found) {
                        self.finish_attempt();
                        return Next::Done(Some(found), false);
                    }
                }
            }
        }

        let mut ended = self.step >= self.step_limit || late;
        if !ended && self.step.is_multiple_of(config.stagnation_check_interval) {
            if unsat < self.attempt_best {
                self.attempt_best = unsat;
                self.attempt_voltages = v();
                self.stagnation = 0;
            } else {
                self.stagnation += 1;
            }
            ended = self.stagnation >= config.stagnation_patience;
        }
        if !ended {
            return Next::Step;
        }

        if unsat < self.attempt_best {
            self.attempt_best = unsat;
            self.attempt_voltages = v();
        }
        if self.attempt_best < self.best_ever {
            self.best_ever = self.attempt_best;
            self.best_voltages = std::mem::take(&mut self.attempt_voltages);
        }
        self.finish_attempt();
        if config.max_steps.is_some_and(|cap| self.steps_before >= cap) {
            return Next::Done(None, false);
        }
        if late {
            return Next::Done(None, true);
        }
        self.restarts += 1;
        if self.restarts >= config.max_restarts {
            return Next::Done(None, false);
        }
        let mode = config.restart_mode.at(self.restarts);
        Next::Restart(mode, self.seed.wrapping_add(self.restarts as u64 * 7919))
    }

    fn finish_attempt(&mut self) {
        self.steps_before += self.step;
        self.time_before += self.t;
    }

    fn restart(&mut self, formula: &Formula, config: &SolverConfig, state: &mut DmmState, mode: RestartMode, seed: u64) {
        mode.apply(state, formula, &self.best_voltages, seed, config);
        self.t = state.t;
        self.last_alpha_adjust_t = state.last_alpha_adjust_t;
        self.step = 0;
        self.step_limit = config.max_steps.map_or(u64::MAX, |cap| cap - self.steps_before);
        self.stagnation = 0;
        self.attempt_best = formula.num_clauses();
        self.attempt_voltages = state.v.clone();
        if let Some((_, tracker)) = self.finisher.as_mut() {
            tracker.reset();
        }
    }

    fn result(self, solution: Option<Vec<bool>>, out_of_time: bool) -> SeedResult {
        SeedResult {
            seed: self.seed,
            best_unsat: if solution.is_some() { 0 } else { self.best_ever },
            solution,
            steps: self.steps_before,
            restarts: self.restarts,
            integration_time: self.time_before,
            peak_xl_max: self.peak_xl,
            final_dt: self.last_dt,
            out_of_time,
        }
    }
}

/// Run `formula` from each of `seeds` and hand every result to `done` as it
/// comes, which is not the order of `seeds`. `config.initial_seed` is not
/// used. `config.max_steps` is each seed's own limit; `config.timeout_secs`
/// is for all of them together.
///
/// Each result is that of `solver::solve` with that seed, as long as the time
/// limit is not reached. Panics if `unsupported` names a reason.
pub fn solve_seeds(
    formula: &Formula,
    params: &Params,
    config: &SolverConfig,
    seeds: &[u64],
    done: impl FnMut(SeedResult),
) {
    solve_seeds_with(Kernel::best(), formula, params, config, seeds, done)
}

/// `solve_seeds` with a given kernel for the steps side by side.
pub fn solve_seeds_with(
    kernel: Kernel,
    formula: &Formula,
    params: &Params,
    config: &SolverConfig,
    seeds: &[u64],
    mut done: impl FnMut(SeedResult),
) {
    if let Some(what) = unsupported(params, config) {
        panic!("solve_seeds cannot run {what}");
    }
    let start = Instant::now();
    let limit = (config.timeout_secs - config.time_already_used_secs.max(0.0)).max(0.0);
    let deadline = std::time::Duration::try_from_secs_f64(limit).ok().and_then(|d| start.checked_add(d));
    let out_of_time = || deadline.is_some_and(|d| Instant::now() >= d);
    // Read the clock about every two million literals, as a single run does.
    let clock_every = (2_000_000 / (LANES * formula.total_literals()).max(1)).max(1);

    let begin = |seed: u64| {
        let mut state = DmmState::new(formula, seed, params);
        state.init_short_memory(formula);
        let run = Run::new(seed, formula, &state, config);
        (run, state)
    };
    let mut waiting = seeds.iter().copied();
    let mut runs: [Option<Run>; LANES] = std::array::from_fn(|_| None);
    let mut batch = Batch::new(formula, params);
    let mut state = DmmState::new(formula, 0, params);
    let mut step = 0usize;
    if seeds.len() > FEW {
        for (lane, slot) in runs.iter_mut().enumerate() {
            if let Some(seed) = waiting.next() {
                let (run, s) = begin(seed);
                batch.load(lane, &s);
                *slot = Some(run);
            }
        }
    }

    // Seeds wait only while every lane is taken, or if there were too few to start.
    while runs.iter().flatten().count() > FEW {
        let info = batch.step(kernel);
        step += 1;
        let late = step.is_multiple_of(clock_every) && out_of_time();
        for lane in 0..LANES {
            let Some(run) = runs[lane].as_mut() else { continue };
            let dt = batch.dt.0[lane];
            run.last_dt = dt;
            // The x_l this step read are those the last one left.
            if run.step > 0 {
                run.peak_xl = run.peak_xl.max(info.peak_xl[lane]);
            }
            run.t += dt;
            if run.t - run.last_alpha_adjust_t >= params.alpha_interval {
                batch.store(lane, &mut state);
                state.t = run.t;
                state.adjust_alpha_m(params);
                run.last_alpha_adjust_t = state.last_alpha_adjust_t;
                batch.load(lane, &state);
            }
            let next = run.after_step(formula, config, info.unsat[lane], late, deadline, || batch.voltages(lane));
            if matches!(next, Next::Step) {
                continue;
            }
            batch.store(lane, &mut state);
            run.peak_xl = max_with(Kernel::best(), &state.x_l, run.peak_xl);
            match next {
                Next::Step => {}
                Next::Restart(mode, seed) => {
                    run.restart(formula, config, &mut state, mode, seed);
                    batch.load(lane, &state);
                }
                Next::Done(solution, out) => {
                    done(runs[lane].take().unwrap().result(solution, out));
                    if let Some(seed) = waiting.next() {
                        let (run, s) = begin(seed);
                        batch.load(lane, &s);
                        runs[lane] = Some(run);
                    }
                }
            }
        }
    }

    // The last few, one after the other.
    let clock_every = clock_every * LANES;
    let mut derivs = Derivatives::new(formula.num_vars, formula.num_clauses());
    let unfinished = (0..LANES).filter_map(|lane| runs[lane].take().map(|run| (lane, run))).collect::<Vec<_>>();
    let mut one = |mut run: Run, mut state: DmmState| {
        state.t = run.t;
        state.last_alpha_adjust_t = run.last_alpha_adjust_t;
        let mut step = 0usize;
        loop {
            run.last_dt = euler_step(formula, &mut state, params, &mut derivs, -1.0);
            run.t = state.t;
            run.peak_xl = max_with(Kernel::best(), &state.x_l, run.peak_xl);
            step += 1;
            let late = step.is_multiple_of(clock_every) && out_of_time();
            match run.after_step(formula, config, count_unsat(&derivs.c_m), late, deadline, || state.v.clone()) {
                Next::Step => {}
                Next::Restart(mode, seed) => run.restart(formula, config, &mut state, mode, seed),
                Next::Done(solution, out) => return done(run.result(solution, out)),
            }
        }
    };
    for (lane, mut run) in unfinished {
        batch.store(lane, &mut state);
        run.peak_xl = max_with(Kernel::best(), &state.x_l, run.peak_xl);
        one(run, state.clone());
    }
    for seed in waiting {
        let (run, state) = begin(seed);
        one(run, state);
    }
}
