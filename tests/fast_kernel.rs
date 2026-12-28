//! The fast kernel (`spinsat::fast`, `--fast-kernel`) changes rounding on
//! purpose, so it cannot be held to the bits of the default kernel. These
//! tests hold it to what it must still be:
//!
//! 1. the same equations: one fast step from a state lands, within
//!    single-precision error, where the default kernel's step lands;
//! 2. the same on every machine: the portable code and the AVX-512 code
//!    return the same bits, step after step;
//! 3. a correct solver: models are verified, the step limit holds, and
//!    nothing changes unless the switch is on.
//!
//! Whether its solve rates match the default kernel's is a statistical
//! question, answered by measurement in docs/kernels.md, not here.

use spinsat::dmm::{count_unsat, Derivatives, DmmState, Params};
use spinsat::fast::{FastEuler, FastLayout};
use spinsat::formula::Formula;
use spinsat::integrator::euler_step;
use spinsat::kernel::{Kernel, Reads};
use spinsat::solver::{solve, SolveResult, SolverConfig};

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
}

/// A random 3-SAT formula with a hidden solution.
fn planted3(n: usize, m: usize, seed: u64) -> Vec<Vec<i32>> {
    let mut rng = Rng(seed);
    let hidden: Vec<bool> = (0..n).map(|_| rng.below(2) == 1).collect();
    let mut clauses = Vec::with_capacity(m);
    while clauses.len() < m {
        let (a, b, c) = (rng.below(n), rng.below(n), rng.below(n));
        if a == b || a == c || b == c {
            continue;
        }
        let clause: Vec<i32> =
            [a, b, c].iter().map(|&v| if rng.below(2) == 1 { v as i32 + 1 } else { -(v as i32 + 1) }).collect();
        if clause.iter().any(|&l| (l > 0) == hidden[l.unsigned_abs() as usize - 1]) {
            clauses.push(clause);
        }
    }
    clauses
}

/// 3-literal clauses mixed with every other shape: widths 0 to 6, a
/// 70-literal clause, and a variable used twice in one clause.
fn awkward(n: usize, seed: u64) -> Vec<Vec<i32>> {
    let mut rng = Rng(seed);
    let lit = |rng: &mut Rng| {
        let v = rng.below(n) as i32 + 1;
        if rng.below(2) == 1 { v } else { -v }
    };
    let mut clauses = Vec::new();
    for stretch in 1..=20 {
        clauses.extend(planted3(n, stretch, seed + stretch as u64));
        let odd: Vec<i32> = match stretch % 8 {
            0 => vec![],
            1 => vec![lit(&mut rng)],
            2 => vec![1, -2],
            3 => (0..4 + rng.below(3)).map(|_| lit(&mut rng)).collect(),
            4 => vec![3, 3, -5],
            5 => vec![4, -4, 6],
            6 => vec![-2, 7, -2],
            _ => (0..70).map(|_| lit(&mut rng)).collect(),
        };
        clauses.push(odd);
    }
    clauses
}

fn formulas() -> Vec<(&'static str, Formula)> {
    vec![
        ("planted n=120", Formula::new(120, planted3(120, 516, 11))),
        ("planted n=40", Formula::new(40, planted3(40, 172, 12))),
        ("awkward n=60", Formula::new(60, awkward(60, 13))),
        ("tiny n=6", Formula::new(6, planted3(6, 20, 14))),
        ("unused variables", Formula::new(90, planted3(50, 200, 15))),
    ]
}

fn param_sets() -> Vec<Params> {
    let mut paper = Params::default();
    paper.zeta = 3e-3;
    paper.rigidity_linear = true;
    let mut clock = Params::default();
    clock.zeta = 1e-2;
    // Fire the alpha_m clock every few steps instead of every 10^4 time units.
    clock.alpha_interval = 3.0;
    vec![Params::default().with_auto_zeta(4.3), paper, clock]
}

/// The state with every number rounded to single precision, so that both
/// kernels start from exactly the same point.
fn rounded(state: &DmmState) -> DmmState {
    let mut s = state.clone();
    for xs in [&mut s.v, &mut s.x_s, &mut s.x_l, &mut s.alpha_m] {
        for x in xs.iter_mut() {
            *x = *x as f32 as f64;
        }
    }
    s
}

fn bits(xs: &[f64]) -> Vec<u64> {
    xs.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn the_switch_is_off_by_default() {
    let config = SolverConfig::default();
    assert!(!config.fast_kernel);
    assert!(config.max_steps.is_none());
}

/// One fast step against one default step from the same state.
///
/// Single precision carries about 7 digits. The sums into `dv` add up to a
/// few dozen terms, so allow 1e-4 relative to the size of each number: far
/// looser than rounding needs, far tighter than a wrong formula would pass.
#[test]
fn one_step_matches_the_default_kernel_to_single_precision() {
    for (name, f) in formulas() {
        for (pi, params) in param_sets().into_iter().enumerate() {
            let (n, m) = (f.num_vars, f.num_clauses());
            let lay = FastLayout::build(&f).unwrap();
            let mut walk = DmmState::new(&f, 7, &params);
            walk.init_short_memory(&f);
            let mut d = Derivatives::new(n, m);
            let mut compared = 0;
            for step in 0..600 {
                if [0, 1, 5, 20, 100, 300, 599].contains(&step) {
                    let start = rounded(&walk);
                    // The default kernel, in double precision.
                    let mut exact = start.clone();
                    let mut de = Derivatives::new(n, m);
                    let dt_exact = euler_step(&f, &mut exact, &params, &mut de, -1.0);
                    // If the alpha_m clock fired, the fast step stored and
                    // reloaded; the comparison still holds.
                    let mut fast_state = start.clone();
                    let mut df = Derivatives::new(n, m);
                    let mut fast = FastEuler::with_kernel(&lay, &fast_state, &params, Kernel::Scalar);
                    let info = fast.step(&mut fast_state, &params, &mut df);
                    fast.store(&mut fast_state, &mut df);

                    let what = format!("{name}, params {pi}, step {step}");
                    let close = |a: f64, b: f64| (a - b).abs() <= 1e-4 * a.abs().max(b.abs()).max(1.0);
                    assert!(close(info.dt, dt_exact), "{what}: dt {} vs {}", info.dt, dt_exact);
                    for (label, a, b) in [
                        ("v", &exact.v, &fast_state.v),
                        ("x_s", &exact.x_s, &fast_state.x_s),
                        ("x_l", &exact.x_l, &fast_state.x_l),
                        ("alpha_m", &exact.alpha_m, &fast_state.alpha_m),
                        ("c_m", &de.c_m, &df.c_m),
                    ] {
                        for (i, (&x, &y)) in a.iter().zip(b.iter()).enumerate() {
                            assert!(close(x, y), "{what}: {label}[{i}] {x} vs {y}");
                        }
                    }
                    assert!(close(exact.t, fast_state.t), "{what}: t");
                    // Violated clauses: equal, unless a clause sits on the line.
                    let on_the_line = de.c_m.iter().filter(|&&c| (c - 0.5).abs() < 1e-5).count();
                    let want = count_unsat(&de.c_m);
                    assert!(
                        info.unsat.abs_diff(want) <= on_the_line,
                        "{what}: {} violated, default kernel counts {want}",
                        info.unsat
                    );
                    assert!(close(info.peak_xl, exact.x_l.iter().cloned().fold(0.0, f64::max)), "{what}: peak x_l");
                    compared += 1;
                }
                euler_step(&f, &mut walk, &params, &mut d, -1.0);
            }
            assert_eq!(compared, 7);
        }
    }
}

/// The portable code, the AVX2 code and the AVX-512 code are the same function.
#[test]
fn portable_avx2_and_avx512_return_the_same_bits() {
    let wide: Vec<Kernel> =
        [Kernel::Avx2, Kernel::Avx512].into_iter().filter(|k| Kernel::available().contains(k)).collect();
    if wide.len() < 2 {
        eprintln!("this machine tests the portable fast kernel against {wide:?} only");
    }
    std::thread::scope(|scope| {
        for kernel in wide {
            for reads in [Reads::Gather, Reads::Loads] {
                scope.spawn(move || same_bits_as_portable(kernel, reads));
            }
        }
    });
}

fn same_bits_as_portable(kernel: Kernel, reads: Reads) {
    for (name, f) in formulas() {
        for (pi, params) in param_sets().into_iter().enumerate() {
            let (n, m) = (f.num_vars, f.num_clauses());
            let lay = FastLayout::build(&f).unwrap();
            let mut start = DmmState::new(&f, 5, &params);
            start.init_short_memory(&f);
            let (mut sa, mut sb) = (start.clone(), start.clone());
            let (mut da, mut db) = (Derivatives::new(n, m), Derivatives::new(n, m));
            let mut a = FastEuler::with_kernel(&lay, &sa, &params, Kernel::Scalar);
            let mut b = FastEuler::with_kernel(&lay, &sb, &params, kernel).reading(reads);
            assert_eq!((a.name(), b.name()), ("portable", kernel.name()));
            for step in 0..3000 {
                let ia = a.step(&mut sa, &params, &mut da);
                let ib = b.step(&mut sb, &params, &mut db);
                let what = format!("{} {reads:?}, {name}, params {pi}, step {step}", kernel.name());
                assert_eq!(ia.dt.to_bits(), ib.dt.to_bits(), "{what}: dt");
                assert_eq!(ia.unsat, ib.unsat, "{what}: violated clauses");
                assert_eq!(ia.peak_xl.to_bits(), ib.peak_xl.to_bits(), "{what}: peak x_l");
                if step % 97 == 0 || step == 2999 {
                    a.store(&mut sa, &mut da);
                    b.store(&mut sb, &mut db);
                    assert_eq!(bits(&sa.v), bits(&sb.v), "{what}: v");
                    assert_eq!(bits(&sa.x_s), bits(&sb.x_s), "{what}: x_s");
                    assert_eq!(bits(&sa.x_l), bits(&sb.x_l), "{what}: x_l");
                    assert_eq!(bits(&sa.alpha_m), bits(&sb.alpha_m), "{what}: alpha_m");
                    assert_eq!(bits(&da.c_m), bits(&db.c_m), "{what}: c_m");
                    assert_eq!(sa.t.to_bits(), sb.t.to_bits(), "{what}: t");
                }
            }
        }
    }
}

/// The state stays inside its bounds, and the pads never leak into it.
#[test]
fn the_state_stays_in_bounds() {
    for (name, f) in formulas() {
        let params = Params::default().with_auto_zeta(4.3);
        let (n, m) = (f.num_vars, f.num_clauses());
        let lay = FastLayout::build(&f).unwrap();
        let mut s = DmmState::new(&f, 9, &params);
        s.init_short_memory(&f);
        let mut d = Derivatives::new(n, m);
        let mut fast = FastEuler::with_kernel(&lay, &s, &params, Kernel::Scalar);
        let mut t = 0.0;
        for _ in 0..2000 {
            let info = fast.step(&mut s, &params, &mut d);
            assert!(info.dt >= params.dt_min * 0.999 && info.dt <= params.dt_max, "{name}: dt {}", info.dt);
            assert!(info.unsat <= m);
            t += info.dt;
        }
        fast.store(&mut s, &mut d);
        assert!((s.t - t).abs() < 1e-6 * t.max(1.0), "{name}: time");
        assert!(s.v.iter().all(|v| (-1.0..=1.0).contains(v)), "{name}: v");
        assert!(s.x_s.iter().all(|x| (0.0..=1.0).contains(x)), "{name}: x_s");
        assert!(s.x_l.iter().all(|&x| x >= 1.0 && x <= s.max_xl as f32 as f64), "{name}: x_l");
        assert!(s.alpha_m.iter().all(|&a| a >= 1.0), "{name}: alpha_m");
        assert!(d.c_m.iter().all(|c| (0.0..=1.0).contains(c)), "{name}: c_m");
    }
}

/// End to end: the solver finds verified models with the switch on.
#[test]
fn the_solver_solves_with_the_fast_kernel() {
    for seed in [1u64, 2, 3] {
        let clauses = planted3(150, 600, 40 + seed);
        let mut f = Formula::new(150, clauses.clone());
        let params = Params::default().with_auto_zeta(4.0);
        let config = SolverConfig { timeout_secs: 120.0, initial_seed: seed, fast_kernel: true, ..Default::default() };
        match solve(&mut f, &params, &config) {
            SolveResult::Sat(model) => {
                for c in &clauses {
                    assert!(c.iter().any(|&l| (l > 0) == model[l.unsigned_abs() as usize - 1]), "model violates {c:?}");
                }
            }
            _ => panic!("seed {seed}: no model for an easy planted formula"),
        }
    }
}

/// Shapes the blocks cannot hold go through the one-at-a-time path, and the
/// solver still returns a verified model.
#[test]
fn the_solver_solves_mixed_widths_with_the_fast_kernel() {
    let mut rng = Rng(77);
    let n = 80;
    let hidden: Vec<bool> = (0..n).map(|_| rng.below(2) == 1).collect();
    let mut clauses: Vec<Vec<i32>> = Vec::new();
    while clauses.len() < 260 {
        let width = 2 + rng.below(4);
        let c: Vec<i32> = (0..width)
            .map(|_| {
                let v = rng.below(n);
                if rng.below(2) == 1 { v as i32 + 1 } else { -(v as i32 + 1) }
            })
            .collect();
        if c.iter().any(|&l| (l > 0) == hidden[l.unsigned_abs() as usize - 1]) {
            clauses.push(c);
        }
    }
    let mut f = Formula::new(n, clauses.clone());
    let (blocked, single) = f.fast_layout().unwrap().counts();
    assert!(blocked > 0 && single > 0, "want both paths: {blocked} in blocks, {single} single");
    let params = Params::default().with_auto_zeta(3.25);
    let config = SolverConfig { timeout_secs: 120.0, initial_seed: 4, fast_kernel: true, ..Default::default() };
    match solve(&mut f, &params, &config) {
        SolveResult::Sat(model) => {
            for c in &clauses {
                assert!(c.iter().any(|&l| (l > 0) == model[l.unsigned_abs() as usize - 1]), "model violates {c:?}");
            }
        }
        _ => panic!("no model for an easy mixed-width formula"),
    }
}

/// `max_steps` ends a run that cannot succeed, with either kernel.
#[test]
fn the_step_limit_ends_a_run() {
    // (x) and (not x): unsatisfiable, so only the limit can end the run.
    for fast_kernel in [false, true] {
        let mut f = Formula::new(3, vec![vec![1], vec![-1], vec![1, 2, 3]]);
        let params = Params::default();
        let config =
            SolverConfig { timeout_secs: 600.0, max_steps: Some(12_345), fast_kernel, ..Default::default() };
        let started = std::time::Instant::now();
        assert!(matches!(solve(&mut f, &params, &config), SolveResult::Unknown));
        assert!(started.elapsed().as_secs_f64() < 60.0, "the step limit did not end the run");
    }
}
