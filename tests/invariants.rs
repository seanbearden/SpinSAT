//! Invariants every integration method must hold on real formulas.
//!
//! Methods come from `integrator::Method` and strategies from `solver::Strategy`.

use std::process::Command;

use spinsat::dmm::{
    clause_constraint, compute_derivatives, extract_assignment, is_solved, Derivatives, DmmState,
    Params,
};
use spinsat::formula::Formula;
use spinsat::integrator::{
    bs3_step_with_pi, integration_step, integration_step_with_engine, DerivEngine, FsalState,
    Method, PiController, ScratchBuffers,
};
use spinsat::solver::{solve, SolveResult, SolverConfig, Strategy};
use spinsat::sparse_deriv::SparseDerivEngine;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Random k-SAT with distinct variables per clause, satisfied by a hidden assignment.
fn planted(n: usize, m: usize, k: usize, seed: u64) -> Vec<Vec<i32>> {
    let mut rng = Rng(seed);
    let hidden: Vec<bool> = (0..n).map(|_| rng.next() & 1 == 1).collect();
    let mut clauses = Vec::new();
    while clauses.len() < m {
        let mut vars: Vec<usize> = Vec::new();
        while vars.len() < k {
            let v = rng.below(n);
            if !vars.contains(&v) {
                vars.push(v);
            }
        }
        let clause: Vec<i32> = vars
            .iter()
            .map(|&v| {
                if rng.next() & 1 == 1 {
                    v as i32 + 1
                } else {
                    -(v as i32 + 1)
                }
            })
            .collect();
        if clause
            .iter()
            .any(|&l| hidden[l.unsigned_abs() as usize - 1] == (l > 0))
        {
            clauses.push(clause);
        }
    }
    clauses
}

/// (name, number of variables, clauses, clause width)
fn instances() -> Vec<(&'static str, usize, Vec<Vec<i32>>, usize)> {
    vec![
        ("3sat-20", 20, planted(20, 86, 3, 1), 3),
        ("3sat-50", 50, planted(50, 215, 3, 2), 3),
        ("3sat-200", 200, planted(200, 860, 3, 3), 3),
        ("5sat-40", 40, planted(40, 600, 5, 4), 5),
    ]
}

/// Every way to take one step.
#[derive(Clone, Copy, Debug)]
enum Entry {
    Plain(Method),
    Loop(Method),
    Sparse(Method),
    Bs3PiLoop,
    Bs3PiSparse,
}

fn entries() -> Vec<Entry> {
    let methods = [
        Method::Euler,
        Method::Trapezoid,
        Method::Rk4,
        Method::Bs3,
        Method::Strang,
    ];
    let mut all = vec![Entry::Bs3PiLoop, Entry::Bs3PiSparse];
    for m in methods {
        all.extend([Entry::Plain(m), Entry::Loop(m), Entry::Sparse(m)]);
    }
    all
}

fn assert_state(state: &DmmState, derivs: &Derivatives, what: &str) {
    for &v in &state.v {
        assert!((-1.0..=1.0).contains(&v), "{what}: v={v}");
    }
    for &x in &state.x_s {
        assert!((0.0..=1.0).contains(&x), "{what}: x_s={x}");
    }
    for &x in &state.x_l {
        assert!(x >= 1.0 && x <= state.max_xl, "{what}: x_l={x}");
    }
    assert!(state.t.is_finite(), "{what}: t={}", state.t);
    assert!(
        state.alpha_m.iter().all(|a| a.is_finite() && *a >= 1.0),
        "{what}: alpha_m"
    );
    for d in [&derivs.dv, &derivs.dx_s, &derivs.dx_l, &derivs.c_m] {
        assert!(
            d.iter().all(|x| x.is_finite()),
            "{what}: derivative not finite"
        );
    }
}

/// Step until solved or `max_steps`, checking the invariants after every step.
/// Returns (accepted and rejected steps, model, final voltages).
fn run(
    entry: Entry,
    formula: &Formula,
    params: &Params,
    seed: u64,
    max_xl: Option<f64>,
    max_steps: usize,
) -> (usize, Option<Vec<bool>>, Vec<f64>) {
    let mut state = DmmState::new(formula, seed, params);
    state.init_short_memory(formula);
    if let Some(x) = max_xl {
        state.max_xl = x;
    }
    let mut derivs = Derivatives::new(formula.num_vars, formula.num_clauses());
    let mut scratch = ScratchBuffers::new(formula, &state);
    let mut fsal = FsalState::new(formula.num_vars, formula.num_clauses());
    let mut pi = PiController::new(params.dt_min, params.dt_max);
    let mut engine = match entry {
        Entry::Sparse(_) | Entry::Bs3PiSparse => {
            DerivEngine::Sparse(SparseDerivEngine::from_formula(formula))
        }
        _ => DerivEngine::Loop,
    };
    for step in 1..=max_steps {
        let dt = match entry {
            Entry::Plain(m) => integration_step(
                m,
                formula,
                &mut state,
                params,
                &mut derivs,
                &mut scratch,
                -1.0,
            ),
            Entry::Loop(m) | Entry::Sparse(m) => integration_step_with_engine(
                m,
                formula,
                &mut state,
                params,
                &mut derivs,
                &mut scratch,
                -1.0,
                &mut engine,
            ),
            Entry::Bs3PiLoop | Entry::Bs3PiSparse => {
                bs3_step_with_pi(
                    formula,
                    &mut state,
                    params,
                    &mut derivs,
                    &mut scratch,
                    &mut fsal,
                    &mut pi,
                    &mut engine,
                )
                .0
            }
        };
        let what = format!("{entry:?} step {step}");
        // BS3 with PI control returns -dt for a rejected step.
        assert!(
            (params.dt_min..=params.dt_max).contains(&dt.abs()),
            "{what}: dt={dt}"
        );
        assert_state(&state, &derivs, &what);
        if dt > 0.0 && is_solved(&derivs.c_m) {
            let model = extract_assignment(&state.v);
            if formula.verify(&model) {
                for m in 0..formula.num_clauses() {
                    assert!(
                        clause_constraint(formula, m, &state.v) < 0.5,
                        "{what}: clause {m}"
                    );
                }
                return (step, Some(model), state.v);
            }
        }
    }
    (max_steps, None, state.v)
}

fn params_for(formula: &Formula) -> Params {
    Params::default().with_auto_zeta(formula.num_clauses() as f64 / formula.num_vars as f64)
}

#[test]
fn every_method_stays_in_bounds_and_repeats_exactly() {
    for (name, n, clauses, _) in instances() {
        let formula = Formula::new(n, clauses);
        let params = params_for(&formula);
        for entry in entries() {
            let first = run(entry, &formula, &params, 11, None, 600);
            let second = run(entry, &formula, &params, 11, None, 600);
            assert_eq!(first, second, "{name} {entry:?}");
            if n == 20 {
                assert!(first.1.is_some(), "{name} {entry:?}: not solved");
            }
        }
    }
}

/// A low x_l cap and frequent alpha_m adjustment reach the clamps and resets that
/// default parameters only reach after very long runs.
#[test]
fn every_method_stays_in_bounds_at_the_memory_cap() {
    for (_, n, clauses, _) in instances() {
        let formula = Formula::new(n, clauses);
        let params = Params {
            alpha_interval: 2.0,
            ..params_for(&formula)
        };
        for entry in entries() {
            run(entry, &formula, &params, 5, Some(3.0), 200);
        }
    }
}

/// A unit clause has no "other literals"; their minimum used to be f64::MAX,
/// which overflowed dv to infinity, and to NaN for opposing units.
#[test]
fn unit_clauses_stay_finite() {
    let formula = Formula::new(2, vec![vec![1], vec![-1], vec![1, 2]]);
    let params = Params::default();
    for sparse in [false, true] {
        let mut state = DmmState::new(&formula, 1, &params);
        state.x_s = vec![1.0; 3];
        state.x_l = vec![100.0; 3];
        let mut derivs = Derivatives::new(2, 3);
        if sparse {
            SparseDerivEngine::from_formula(&formula).compute(
                &formula,
                &state,
                &params,
                &mut derivs,
            );
        } else {
            compute_derivatives(&formula, &state, &params, &mut derivs);
        }
        assert_state(&state, &derivs, &format!("sparse={sparse}"));
    }
    for entry in entries() {
        run(entry, &formula, &params, 1, None, 200);
    }
}

/// An empty clause is never satisfied. It used to panic with an index out of bounds.
#[test]
fn empty_clause_is_unsatisfied_and_does_not_panic() {
    let formula = Formula::new(2, vec![vec![1, 2], vec![]]);
    let params = Params::default();
    assert_eq!(clause_constraint(&formula, 1, &[0.0, 0.0]), 1.0);
    for entry in entries() {
        assert_eq!(
            run(entry, &formula, &params, 1, None, 50).1,
            None,
            "{entry:?}"
        );
    }
}

/// The PI controller used to reject a step at dt_min and retry it unchanged forever.
#[test]
fn bs3_pi_accepts_a_step_at_the_minimum_step_size() {
    let formula = Formula::new(20, planted(20, 86, 3, 1));
    let params = Params::default();
    let mut state = DmmState::new(&formula, 3, &params);
    state.x_s = vec![0.5; 86];
    state.x_l = vec![state.max_xl; 86];
    let mut derivs = Derivatives::new(20, 86);
    let mut scratch = ScratchBuffers::new(&formula, &state);
    let mut fsal = FsalState::new(20, 86);
    let mut pi = PiController::new(params.dt_min, params.dt_max);
    let mut engine = DerivEngine::Loop;
    // Shrinking from dt=1 to dt_min by at least 0.9 per rejection takes under 50 tries.
    let accepted = (0..100).any(|_| {
        bs3_step_with_pi(
            &formula,
            &mut state,
            &params,
            &mut derivs,
            &mut scratch,
            &mut fsal,
            &mut pi,
            &mut engine,
        )
        .0 > 0.0
    });
    assert!(accepted);
}

#[test]
fn bs3_pi_starts_inside_the_step_range() {
    for (lo, hi) in [(1.0 / 128.0, 0.5), (2.0, 8.0)] {
        let mut pi = PiController::new(lo, hi);
        assert!((lo..=hi).contains(&pi.dt), "new: {}", pi.dt);
        pi.reset();
        assert!((lo..=hi).contains(&pi.dt), "reset: {}", pi.dt);
    }
}

/// The alpha_m adjustment can reset x_l after the last BS3 stage was evaluated.
#[test]
fn bs3_pi_does_not_reuse_derivatives_of_a_modified_state() {
    let formula = Formula::new(20, planted(20, 86, 3, 1));
    let params = Params {
        alpha_interval: 5.0,
        ..Params::default()
    };
    let mut state = DmmState::new(&formula, 3, &params);
    state.init_short_memory(&formula);
    state.max_xl = 1.01;
    let mut derivs = Derivatives::new(20, 86);
    let mut scratch = ScratchBuffers::new(&formula, &state);
    let mut fsal = FsalState::new(20, 86);
    let mut pi = PiController::new(params.dt_min, params.dt_max);
    let mut engine = DerivEngine::Loop;
    let mut fresh = Derivatives::new(20, 86);
    let (mut reused, mut discarded) = (0, 0);
    for _ in 0..200 {
        let (dt, _) = bs3_step_with_pi(
            &formula,
            &mut state,
            &params,
            &mut derivs,
            &mut scratch,
            &mut fsal,
            &mut pi,
            &mut engine,
        );
        if dt > 0.0 && !fsal.valid {
            discarded += 1;
        }
        if fsal.valid {
            reused += 1;
            compute_derivatives(&formula, &state, &params, &mut fresh);
            assert_eq!(fsal.derivs.dv, fresh.dv);
            assert_eq!(fsal.derivs.dx_l, fresh.dx_l);
        }
    }
    assert!(
        reused > 0 && discarded > 0,
        "reused {reused}, discarded {discarded}"
    );
}

#[test]
fn warm_restarts_keep_long_memory_in_bounds() {
    let formula = Formula::new(3, vec![vec![1, 2, 3]]);
    for decay in [-1.0, 0.0, 0.5, 1.0, 1e9] {
        for random in [false, true] {
            let mut state = DmmState::new(&formula, 1, &Params::default());
            state.x_l = vec![500.0];
            if random {
                state.warm_random_restart(&formula, 2, decay);
            } else {
                state.warm_restart(&formula, &[0.0; 3], 2, decay, 0.1);
            }
            assert!(
                state.x_l[0] >= 1.0 && state.x_l[0] <= state.max_xl,
                "{}",
                state.x_l[0]
            );
        }
    }
}

// --- Slow reference for the right-hand side ---

/// C_m, dv, dx_s, dx_l written directly from the equations in CLAUDE.md, with
/// G = q · min over the other literals of (1 - q v)/2 (1 if there are none) and
/// R = (q - v)/2 for the first literal attaining C_m. As in the code: alpha is per
/// clause, the rigidity term has an extra factor C_m unless `rigidity_linear`, and
/// clauses with C_m and x_s below `activity_threshold` add nothing to dv.
fn reference(n: usize, clauses: &[Vec<i32>], s: &DmmState, p: &Params) -> Derivatives {
    let mut out = Derivatives::new(n, clauses.len());
    for (m, clause) in clauses.iter().enumerate() {
        let q = |lit: i32| if lit > 0 { 1.0 } else { -1.0 };
        let var = |lit: i32| lit.unsigned_abs() as usize - 1;
        let l: Vec<f64> = clause
            .iter()
            .map(|&x| 0.5 * (1.0 - q(x) * s.v[var(x)]))
            .collect();
        let c = l.iter().copied().fold(1.0, f64::min);
        out.c_m[m] = c;
        out.dx_s[m] = p.beta * (s.x_s[m] + p.epsilon) * (c - p.gamma);
        out.dx_l[m] = s.alpha_m[m] * (c - p.delta);
        if p.activity_threshold > 0.0 && c < p.activity_threshold && s.x_s[m] < p.activity_threshold
        {
            continue;
        }
        let first_min = l.iter().position(|&x| x == c);
        for (i, &lit) in clause.iter().enumerate() {
            let others = l
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .fold(1.0, |a: f64, (_, &x)| a.min(x));
            let g = q(lit) * others;
            let r = if first_min == Some(i) {
                0.5 * (q(lit) - s.v[var(lit)])
            } else {
                0.0
            };
            let c_factor = if p.rigidity_linear { 1.0 } else { c };
            out.dv[var(lit)] += s.x_l[m] * s.x_s[m] * g
                + (1.0 + p.zeta * s.x_l[m]) * (1.0 - s.x_s[m]) * c_factor * r;
        }
    }
    out
}

/// A value in [lo, hi], on a bound one time in three each.
fn on_range(rng: &mut Rng, lo: f64, hi: f64) -> f64 {
    match rng.below(3) {
        0 => lo,
        1 => hi,
        _ => lo + (hi - lo) * rng.unit(),
    }
}

fn assert_close(a: &[f64], b: &[f64], what: &str) {
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        // 1e-12, relative for the large sums that x_l near its cap produces.
        assert!(
            (x - y).abs() <= 1e-12 * x.abs().max(1.0),
            "{what}[{i}]: {x} vs {y}"
        );
    }
}

#[test]
fn right_hand_side_matches_the_slow_reference() {
    // Widths 1 to 6 cover each branch of the sparse minimum search.
    let mut mixed = Vec::new();
    for k in 1..=6 {
        mixed.extend(planted(12, 15, k, 20 + k as u64));
    }
    let mut cases: Vec<(usize, Vec<Vec<i32>>)> =
        instances().into_iter().map(|(_, n, c, _)| (n, c)).collect();
    cases.push((12, mixed));

    let mut rng = Rng(99);
    for (n, clauses) in cases {
        let formula = Formula::new(n, clauses.clone());
        let m = clauses.len();
        let mut engine = SparseDerivEngine::from_formula(&formula);
        for trial in 0..60 {
            let params = Params {
                rigidity_linear: trial & 1 == 1,
                activity_threshold: if trial & 2 == 2 { 0.3 } else { 0.0 },
                ..Params::default()
            };
            let mut state = DmmState::new(&formula, 1, &params);
            state.v = (0..n).map(|_| on_range(&mut rng, -1.0, 1.0)).collect();
            // x_s = 1 leaves only the gradient term, x_s = 0 only the rigidity term.
            state.x_s = (0..m)
                .map(|_| match trial % 5 {
                    0 => 1.0,
                    1 => 0.0,
                    _ => on_range(&mut rng, 0.0, 1.0),
                })
                .collect();
            let cap = if trial % 7 == 0 { state.max_xl } else { 100.0 };
            state.x_l = (0..m).map(|_| on_range(&mut rng, 1.0, cap)).collect();
            state.alpha_m = (0..m).map(|_| on_range(&mut rng, 1.0, 20.0)).collect();

            let want = reference(n, &clauses, &state, &params);
            let mut sparse = Derivatives::new(n, m);
            engine.compute(&formula, &state, &params, &mut sparse);
            let mut looped = Derivatives::new(n, m);
            compute_derivatives(&formula, &state, &params, &mut looped);
            for (name, got) in [("sparse", &sparse), ("loop", &looped)] {
                assert_close(&want.c_m, &got.c_m, &format!("{name} c_m"));
                assert_close(&want.dv, &got.dv, &format!("{name} dv"));
                assert_close(&want.dx_s, &got.dx_s, &format!("{name} dx_s"));
                assert_close(&want.dx_l, &got.dx_l, &format!("{name} dx_l"));
            }
            for c in 0..m {
                let direct = clause_constraint(&formula, c, &state.v);
                assert!((direct - want.c_m[c]).abs() <= 1e-12);
            }
        }
    }
}

// --- Solver level ---

const STRATEGIES: [&str; 8] = [
    "euler",
    "trapezoid",
    "rk4",
    "bs3",
    "strang",
    "alternate",
    "probe",
    "auto",
];

#[test]
fn every_strategy_reports_only_satisfying_models() {
    for (name, n, clauses, _) in instances() {
        for strategy in STRATEGIES {
            for use_sparse_engine in [false, true] {
                let mut formula = Formula::new(n, clauses.clone());
                let params = params_for(&formula);
                let config = SolverConfig {
                    timeout_secs: 1e9,
                    strategy: Strategy::from_str(strategy).unwrap(),
                    use_sparse_engine,
                    ..SolverConfig::default()
                };
                match solve(&mut formula, &params, &config) {
                    SolveResult::Sat(model) => {
                        assert!(formula.verify(&model), "{name} {strategy}")
                    }
                    _ => panic!("{name} {strategy} sparse={use_sparse_engine}: not solved"),
                }
            }
        }
    }
}

/// `solve` does not return its step count, so read it from the command line.
/// `auto` picks a method by wall-clock speed from the third attempt on, so this
/// only holds for it while an instance is solved within two attempts.
#[test]
fn every_strategy_repeats_its_step_count_and_model() {
    let dir = tempfile::tempdir().unwrap();
    for (name, n, clauses, _) in instances() {
        let path = dir.path().join(format!("{name}.cnf"));
        let mut cnf = format!("p cnf {n} {}\n", clauses.len());
        for clause in &clauses {
            for lit in clause {
                cnf += &format!("{lit} ");
            }
            cnf += "0\n";
        }
        std::fs::write(&path, cnf).unwrap();

        for strategy in STRATEGIES {
            let once = || {
                let out = Command::new(env!("CARGO_BIN_EXE_spinsat"))
                    .args(["-m", strategy, "-s", "7", "--no-preprocess"])
                    .arg(&path)
                    .output()
                    .unwrap();
                let err = String::from_utf8(out.stderr).unwrap();
                let steps = err
                    .lines()
                    .find(|l| l.starts_with("c steps:"))
                    .unwrap()
                    .to_string();
                let model = String::from_utf8(out.stdout).unwrap();
                assert!(
                    model.starts_with("s SATISFIABLE"),
                    "{name} {strategy}: {model}"
                );
                (steps, model)
            };
            assert_eq!(once(), once(), "{name} {strategy}");
        }
    }
}
