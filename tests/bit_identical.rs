//! The fast derivative kernels must not move a single bit.
//!
//! The paper's measurements and every recorded benchmark count integration
//! steps, so a speedup is only safe if each step is the same step. These tests
//! hold the kernels in `spinsat::kernel` to three references:
//!
//! 1. `original_derivatives`: the clause-by-clause loop as it stood in v0.5.15,
//!    copied here unchanged;
//! 2. `original_euler_step`: v0.5.15's Euler step, also copied unchanged;
//! 3. fingerprints of the state after a few thousand steps, recorded by running
//!    v0.5.15 itself (see `GOLDEN`).
//!
//! Equality is on the raw bits of every f64, never within a tolerance.

use spinsat::dmm::{compute_derivatives, Derivatives, DmmState, Params};
use spinsat::formula::Formula;
use spinsat::integrator::euler_step;
use spinsat::kernel::{compute_derivatives_using, euler_update, max_abs, max_with, Kernel, Reads, Sums};

// --- v0.5.15, copied unchanged ---

/// `compute_derivatives` as of v0.5.15 (src/dmm.rs at d5c86d0).
fn original_derivatives(
    formula: &Formula,
    state: &DmmState,
    params: &Params,
    derivs: &mut Derivatives,
) {
    let num_clauses = formula.num_clauses();

    // Zero voltage derivatives
    for d in derivs.dv.iter_mut() {
        *d = 0.0;
    }

    for m in 0..num_clauses {
        let clause = formula.clause(m);
        let k = clause.len();

        // Compute L values: L_i = ½(1 - q_i · v_i)
        // Stack array for common case (k <= 64), heap fallback for wider clauses
        const STACK_MAX: usize = 64;
        let mut l_stack: [f64; STACK_MAX] = [0.0; STACK_MAX];
        let mut l_heap: Vec<f64>;
        let l_vals: &mut [f64] = if k <= STACK_MAX {
            &mut l_stack[..k]
        } else {
            l_heap = vec![0.0; k];
            &mut l_heap
        };
        for (i, &(var_idx, polarity)) in clause.iter().enumerate() {
            l_vals[i] = 0.5 * (1.0 - polarity * state.v[var_idx]);
        }

        // Find minimum and second minimum in one pass. Both start at 1, the largest
        // value of L: a missing literal (unit or empty clause) counts as false.
        let mut min_val = 1.0;
        let mut min_idx = 0;
        let mut second_min_val = 1.0;
        for i in 0..k {
            if l_vals[i] < min_val {
                second_min_val = min_val;
                min_val = l_vals[i];
                min_idx = i;
            } else if l_vals[i] < second_min_val {
                second_min_val = l_vals[i];
            }
        }

        let c_m = min_val;
        derivs.c_m[m] = c_m;

        // Memory derivatives
        derivs.dx_s[m] = params.beta * (state.x_s[m] + params.epsilon) * (c_m - params.gamma);
        derivs.dx_l[m] = state.alpha_m[m] * (c_m - params.delta);

        // Activity-based clause skipping: when C_m and x_s are both below threshold,
        // the clause's voltage contributions are negligible (gradient scales as xl*xs,
        // rigidity scales as c_m). Skip to save work.
        let skip_threshold = params.activity_threshold;
        if skip_threshold > 0.0 && c_m < skip_threshold && state.x_s[m] < skip_threshold {
            continue;
        }
        if k == 0 {
            continue; // no variables to push
        }

        // Voltage derivatives — fused gradient + rigidity
        let xl = state.x_l[m];
        let xs = state.x_s[m];
        let fs = xl * xs;

        // Gradient term: for literal i, min_others = min_val if i != min_idx, else second_min_val
        for (i, &(var_idx, polarity)) in clause.iter().enumerate() {
            let min_others = if i == min_idx {
                second_min_val
            } else {
                min_val
            };
            derivs.dv[var_idx] += fs * polarity * min_others;
        }

        // Rigidity term: only for the min literal
        let (var_idx, polarity) = clause[min_idx];
        let r_nm = 0.5 * (polarity - state.v[var_idx]);
        let c_factor = if params.rigidity_linear { 1.0 } else { c_m };
        derivs.dv[var_idx] += (1.0 + params.zeta * xl) * c_factor * (1.0 - xs) * r_nm;
    }
}

/// `euler_step` as of v0.5.15 (src/integrator.rs at d5c86d0), with its
/// `adaptive_dt` and `post_step` written out, on top of `original_derivatives`.
fn original_euler_step(
    formula: &Formula,
    state: &mut DmmState,
    params: &Params,
    derivs: &mut Derivatives,
) -> f64 {
    original_derivatives(formula, state, params, derivs);

    let max_dv = derivs.dv.iter().map(|x| x.abs()).fold(0.0f64, f64::max);
    let actual_dt = if max_dv > 0.0 {
        (params.dt_max.min(1.0 / max_dv)).max(params.dt_min)
    } else {
        params.dt_max
    };

    let m = formula.num_clauses();
    let n = formula.num_vars;

    for i in 0..m {
        state.x_l[i] = (state.x_l[i] + derivs.dx_l[i] * actual_dt).clamp(1.0, state.max_xl);
    }
    for i in 0..m {
        state.x_s[i] = (state.x_s[i] + derivs.dx_s[i] * actual_dt).clamp(0.0, 1.0);
    }
    for i in 0..n {
        state.v[i] = (state.v[i] + derivs.dv[i] * actual_dt).clamp(-1.0, 1.0);
    }

    state.t += actual_dt;
    if state.t - state.last_alpha_adjust_t >= params.alpha_interval {
        state.adjust_alpha_m(params);
    }
    actual_dt
}

// --- Helpers ---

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
    /// A value in [lo, hi], on a bound one time in three each.
    fn on_range(&mut self, lo: f64, hi: f64) -> f64 {
        match self.below(3) {
            0 => lo,
            1 => hi,
            _ => lo + (hi - lo) * self.unit(),
        }
    }
}

/// Random 3-SAT with a planted solution (every clause keeps at least one literal true).
fn planted3(n: usize, m: usize, seed: u64) -> Vec<Vec<i32>> {
    let mut rng = Rng(seed);
    let hidden: Vec<bool> = (0..n).map(|_| rng.below(2) == 1).collect();
    let mut clauses = Vec::with_capacity(m);
    while clauses.len() < m {
        let a = rng.below(n);
        let b = rng.below(n);
        let c = rng.below(n);
        if a == b || a == c || b == c {
            continue;
        }
        let clause: Vec<i32> = [a, b, c]
            .iter()
            .map(|&v| if rng.below(2) == 1 { v as i32 + 1 } else { -(v as i32 + 1) })
            .collect();
        if clause.iter().any(|&l| (l > 0) == hidden[l.unsigned_abs() as usize - 1]) {
            clauses.push(clause);
        }
    }
    clauses
}

/// Clauses of every awkward shape the kernels have to get right: widths 0 to 6,
/// one wider than the original loop's 64-entry stack buffer, a variable used
/// twice with the same sign and with opposite signs, and stretches of plain
/// 3-literal clauses of every length from 1 to 20 between them (so the 4- and
/// 8-clause blocks start at every offset and leave every size of remainder).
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
            2 => vec![lit(&mut rng), lit(&mut rng)],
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

/// Blocks of eight 3-literal clauses on 24 different variables, except that in
/// block after block one variable is shared by two of the clauses: every pair
/// of clauses and every pair of literal positions once, then as many blocks
/// with nothing shared. The wide kernels sum a block at once only where no
/// variable repeats, so each of these is one chance to lose or misplace a term.
fn one_repeat_per_block(n: usize, seed: u64) -> Vec<Vec<i32>> {
    let mut rng = Rng(seed);
    let mut clauses = Vec::new();
    let mut repeats = Vec::new();
    for first in 0..8 {
        for second in first + 1..8 {
            for at in 0..9 {
                repeats.push(Some((3 * first + at / 3, 3 * second + at % 3)));
            }
        }
    }
    repeats.extend(vec![None; repeats.len()]);
    for repeat in repeats {
        let mut vars: Vec<i32> = Vec::with_capacity(24);
        while vars.len() < 24 {
            let v = rng.below(n) as i32 + 1;
            if !vars.contains(&v) {
                vars.push(v);
            }
        }
        if let Some((from, to)) = repeat {
            vars[to] = vars[from];
        }
        for c in vars.chunks(3) {
            clauses.push(c.iter().map(|&v| if rng.below(2) == 1 { v } else { -v }).collect());
        }
    }
    clauses
}

/// `count` clauses of distinct variables, each as wide as one of `widths`.
fn of_widths(n: usize, count: usize, widths: &[usize], seed: u64) -> Vec<Vec<i32>> {
    let mut rng = Rng(seed);
    (0..count)
        .map(|_| {
            let width = widths[rng.below(widths.len())];
            let mut vars: Vec<i32> = Vec::with_capacity(width);
            while vars.len() < width {
                let v = rng.below(n) as i32 + 1;
                if !vars.contains(&v) {
                    vars.push(v);
                }
            }
            vars.iter().map(|&v| if rng.below(2) == 1 { v } else { -v }).collect()
        })
        .collect()
}

/// Clauses of 1 to 6 literals drawn without a look at the earlier ones.
fn repeating(n: usize, count: usize, seed: u64) -> Vec<Vec<i32>> {
    let mut rng = Rng(seed);
    let mut clauses: Vec<Vec<i32>> = Vec::new();
    for _ in 0..count {
        let width = 1 + rng.below(6);
        clauses.push(of_widths(n, width, &[1], rng.next()).concat());
    }
    // One clause in eight names its first variable again, with either sign.
    for (i, c) in clauses.iter_mut().enumerate().filter(|(i, _)| i % 8 == 3) {
        c.push(if i % 16 == 3 { c[0] } else { -c[0] });
    }
    clauses
}

/// Blocks of eight clauses of 2 to 5 literals that share no variable, except
/// for one pair of places, which is another one in each block; then as many
/// that share none.
fn one_repeat_per_mixed_block(n: usize, seed: u64) -> Vec<Vec<i32>> {
    let mut rng = Rng(seed);
    let widths = [4, 2, 5, 3, 2, 5, 4, 3];
    let owner: Vec<usize> = (0..8).flat_map(|k| vec![k; widths[k]]).collect();
    let mut repeats = Vec::new();
    for to in 0..owner.len() {
        for from in 0..to {
            if owner[from] != owner[to] {
                repeats.push(Some((from, to)));
            }
        }
    }
    repeats.extend(vec![None; repeats.len()]);
    let mut clauses = Vec::new();
    for repeat in repeats {
        let mut vars = of_widths(n, 1, &[owner.len()], rng.next()).remove(0);
        if let Some((from, to)) = repeat {
            vars[to] = vars[from].abs() * vars[to].signum();
        }
        let mut rest = &vars[..];
        for width in widths {
            clauses.push(rest[..width].to_vec());
            rest = &rest[width..];
        }
    }
    clauses
}

fn bits(xs: &[f64]) -> Vec<u64> {
    xs.iter().map(|x| x.to_bits()).collect()
}

fn assert_same_derivs(want: &Derivatives, got: &Derivatives, what: &str) {
    assert_eq!(bits(&want.c_m), bits(&got.c_m), "{what}: c_m");
    assert_eq!(bits(&want.dx_s), bits(&got.dx_s), "{what}: dx_s");
    assert_eq!(bits(&want.dx_l), bits(&got.dx_l), "{what}: dx_l");
    assert_eq!(bits(&want.dv), bits(&got.dv), "{what}: dv");
}

fn assert_same_state(want: &DmmState, got: &DmmState, what: &str) {
    assert_eq!(bits(&want.v), bits(&got.v), "{what}: v");
    assert_eq!(bits(&want.x_s), bits(&got.x_s), "{what}: x_s");
    assert_eq!(bits(&want.x_l), bits(&got.x_l), "{what}: x_l");
    assert_eq!(bits(&want.alpha_m), bits(&got.alpha_m), "{what}: alpha_m");
    assert_eq!(want.t.to_bits(), got.t.to_bits(), "{what}: t");
    assert_eq!(
        want.last_alpha_adjust_t.to_bits(),
        got.last_alpha_adjust_t.to_bits(),
        "{what}: last_alpha_adjust_t"
    );
}

/// FNV-1a over the bits of the whole state.
fn fingerprint(state: &DmmState) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    let all = state.v.iter().chain(&state.x_s).chain(&state.x_l).chain(&state.alpha_m);
    for x in all.chain([state.t, state.last_alpha_adjust_t].iter()) {
        h ^= x.to_bits();
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// The parameter sets the tests run under: defaults, the paper's rigidity,
/// clause skipping, and a fast alpha_m clock so that the per-clause alpha
/// adjustment happens many times within a short run.
fn param_sets() -> Vec<(&'static str, Params)> {
    vec![
        ("default", Params::default()),
        ("zeta 0.01", Params { zeta: 1e-2, ..Params::default() }),
        ("paper rigidity", Params { rigidity_linear: true, zeta: 1e-2, ..Params::default() }),
        ("skipping", Params { activity_threshold: 0.3, ..Params::default() }),
        ("fast alpha clock", Params { alpha_interval: 50.0, zeta: 1e-2, ..Params::default() }),
    ]
}

/// Every kernel this machine can run, with both orders of summation and both
/// ways of reading scattered numbers (the scalar kernel has only one).
fn every_way() -> Vec<(Kernel, Sums, Reads)> {
    let mut ways = Vec::new();
    for kernel in Kernel::available() {
        for sums in [Sums::ByClause, Sums::ByVariable] {
            ways.push((kernel, sums, Reads::Loads));
            if kernel != Kernel::Scalar {
                ways.push((kernel, sums, Reads::Gather));
            }
        }
    }
    ways
}

// --- Tests ---

#[test]
fn this_machine_runs_the_scalar_kernel_at_least() {
    let available = Kernel::available();
    assert_eq!(available[0], Kernel::Scalar);
    assert!(available.contains(&Kernel::best()));
    for k in &available {
        assert_eq!(Kernel::from_name(k.name()), Some(*k));
    }
    assert_eq!(Kernel::from_name("no such kernel"), None);
}

#[test]
fn every_kernel_matches_the_original_loop_on_random_states() {
    let formulas: Vec<(usize, Vec<Vec<i32>>)> = vec![
        (40, planted3(40, 172, 1)),
        (40, planted3(40, 3, 2)),
        (9, awkward(9, 3)),
        (25, awkward(25, 4)),
        (5, vec![]),
        // Fewer than eight variables: no full batch in the variable-order sums.
        (6, planted3(6, 26, 5)),
        // Variables 30..50 occur in no clause.
        (50, planted3(30, 129, 6)),
        // Large enough that most blocks of clauses share no variable.
        (400, planted3(400, 1720, 7)),
        (300, awkward(300, 8)),
        (90, one_repeat_per_block(90, 9)),
        (60, one_repeat_per_mixed_block(60, 10)),
        // Clauses of other widths, crowded and mostly apart.
        (12, of_widths(12, 150, &[2, 3], 11)),
        (30, of_widths(30, 203, &[1, 2, 3, 4, 5, 6, 7], 12)),
        (900, of_widths(900, 400, &[2, 3, 4, 5], 13)),
        // Half of the places in a block empty, or a little more or less.
        (500, of_widths(500, 400, &[2, 2, 2, 2, 2, 2, 2, 5, 6], 14)),
        // A variable twice or more in one clause, in most blocks and in few.
        (6, repeating(6, 300, 17)),
        (300, repeating(300, 300, 18)),
        // An empty clause among short ones.
        (20, (0..90).map(|i| if i % 13 == 5 { vec![] } else { vec![i % 20 + 1, -((i + 3) % 20 + 1)] }).collect()),
        // At and just above the widest clause that a block takes.
        (80, of_widths(80, 90, &[31, 32], 15)),
        (80, of_widths(80, 90, &[32, 32, 32, 32, 32, 32, 33], 16)),
    ];
    let one_width = (1..=12).map(|k| (100, of_widths(100, 8 * 12 + k, &[k], 20 + k as u64)));
    let mut rng = Rng(99);
    for (n, clauses) in formulas.into_iter().chain(one_width) {
        let formula = Formula::new(n, clauses.clone());
        let m = clauses.len();
        for trial in 0..40 {
            let params = Params {
                rigidity_linear: trial & 1 == 1,
                activity_threshold: if trial & 2 == 2 { 0.3 } else { 0.0 },
                zeta: if trial & 4 == 4 { 1e-2 } else { 1e-1 },
                ..Params::default()
            };
            let mut state = DmmState::new(&formula, 1, &params);
            // Voltages on the walls of the box are the common case in a real run.
            state.v = (0..n).map(|_| rng.on_range(-1.0, 1.0)).collect();
            if trial % 6 == 5 {
                // Equal minima in most clauses: ties must go to the first literal.
                state.v = (0..n).map(|i| if i % 2 == 0 { 0.25 } else { -0.25 }).collect();
            }
            if trial % 8 == 5 {
                // Outside the box, where the kernel may not use its lean blocks.
                state.v = (0..n).map(|_| rng.on_range(-1.5, 1.5)).collect();
            }
            if trial % 11 == 8 {
                // On the walls: every L is 0 or 1, and 1 is what an empty place has.
                state.v = (0..n).map(|_| if rng.below(2) == 1 { 1.0 } else { -1.0 }).collect();
            }
            state.x_s = (0..m)
                .map(|_| match trial % 5 {
                    0 => 1.0,
                    1 => 0.0,
                    _ => rng.on_range(0.0, 1.0),
                })
                .collect();
            let cap = if trial % 7 == 0 { state.max_xl } else { 100.0 };
            state.x_l = (0..m).map(|_| rng.on_range(1.0, cap)).collect();
            state.alpha_m = (0..m).map(|_| rng.on_range(1.0, 20.0)).collect();

            let mut want = Derivatives::new(n, m);
            original_derivatives(&formula, &state, &params, &mut want);
            for (kernel, sums, reads) in every_way() {
                let mut got = Derivatives::new(n, m);
                // Stale contents must be overwritten, not added to.
                got.dv.fill(7.0);
                compute_derivatives_using(kernel, sums, reads, &formula, &state, &params, &mut got);
                let what = format!("{} {sums:?} {reads:?} n={n} trial {trial}", kernel.name());
                assert_same_derivs(&want, &got, &what);
                // Again into the same buffers, as every later step does.
                state.v[0] = -state.v[0];
                original_derivatives(&formula, &state, &params, &mut want);
                compute_derivatives_using(kernel, sums, reads, &formula, &state, &params, &mut got);
                assert_same_derivs(&want, &got, &format!("{what}, second call"));
                state.v[0] = -state.v[0];
                original_derivatives(&formula, &state, &params, &mut want);
            }
            let mut got = Derivatives::new(n, m);
            compute_derivatives(&formula, &state, &params, &mut got);
            assert_same_derivs(&want, &got, "compute_derivatives");
        }
    }
}

#[test]
fn every_kernel_follows_the_original_trajectory_step_for_step() {
    // The last one is large enough that most blocks of clauses share no variable.
    let formulas: Vec<(usize, Vec<Vec<i32>>, usize)> = vec![
        (60, planted3(60, 258, 11), 1500),
        (25, awkward(25, 12), 1500),
        (500, planted3(500, 2150, 13), 150),
    ];
    for (n, clauses, steps) in formulas {
        let formula = Formula::new(n, clauses.clone());
        let m = clauses.len();
        let formula = &formula;
        std::thread::scope(|scope| {
        for (name, params) in param_sets() {
            scope.spawn(move || {
            for (kernel, sums, reads) in every_way() {
                let mut want = DmmState::new(formula, 7, &params);
                want.init_short_memory(formula);
                let mut got = want.clone();
                let mut d_want = Derivatives::new(n, m);
                let mut d_got = Derivatives::new(n, m);
                for step in 0..steps {
                    let dt_want = original_euler_step(formula, &mut want, &params, &mut d_want);

                    compute_derivatives_using(kernel, sums, reads, formula, &got, &params, &mut d_got);
                    let max_dv = max_abs(kernel, &d_got.dv);
                    let dt_got = if max_dv > 0.0 {
                        (params.dt_max.min(1.0 / max_dv)).max(params.dt_min)
                    } else {
                        params.dt_max
                    };
                    euler_update(kernel, &mut got, &d_got, dt_got);
                    got.t += dt_got;
                    if got.t - got.last_alpha_adjust_t >= params.alpha_interval {
                        got.adjust_alpha_m(&params);
                    }

                    let what = format!("{} {sums:?} {reads:?} / {name} / n={n} / step {step}", kernel.name());
                    assert_eq!(dt_want.to_bits(), dt_got.to_bits(), "{what}: dt");
                    assert_same_derivs(&d_want, &d_got, &what);
                    assert_same_state(&want, &got, &what);
                }
            }
            });
        }
        });
    }
}

#[test]
fn the_solvers_euler_step_is_the_original_step() {
    // `euler_step` is what a solve calls; it uses whichever kernel `Kernel::best()` picks.
    let n = 80;
    let clauses = planted3(n, 344, 21);
    let formula = Formula::new(n, clauses.clone());
    let m = clauses.len();
    for (name, params) in param_sets() {
        let mut want = DmmState::new(&formula, 3, &params);
        want.init_short_memory(&formula);
        let mut got = want.clone();
        let mut d_want = Derivatives::new(n, m);
        let mut d_got = Derivatives::new(n, m);
        for step in 0..3000 {
            let dt_want = original_euler_step(&formula, &mut want, &params, &mut d_want);
            let dt_got = euler_step(&formula, &mut got, &params, &mut d_got, -1.0);
            let what = format!("{name} / step {step}");
            assert_eq!(dt_want.to_bits(), dt_got.to_bits(), "{what}: dt");
            assert_same_derivs(&d_want, &d_got, &what);
            assert_same_state(&want, &got, &what);
        }
    }
}

/// (variables, clauses, formula seed, state seed, steps, fingerprint) recorded
/// by running this file's `golden_fingerprint` against v0.5.15 (d5c86d0) on
/// x86-64 Linux, before any change to the solver. Default parameters with
/// zeta = 0.01, the value the solver picks at this clause ratio.
const GOLDEN: [(usize, usize, u64, u64, u64, u64); 4] = [
    (100, 430, 31, 1, 4000, 0xf7666499f405dd63),
    (250, 1075, 32, 42, 6000, 0x95a7b25182460d0d),
    (600, 2580, 33, 5, 3000, 0x5aab1d3e7390b9cd),
    (30, 129, 34, 9, 20000, 0x9c657b8aaecd87d7),
];

fn golden_fingerprint(n: usize, m: usize, fseed: u64, sseed: u64, steps: u64) -> u64 {
    let formula = Formula::new(n, planted3(n, m, fseed));
    let params = Params { zeta: 1e-2, ..Params::default() };
    let mut state = DmmState::new(&formula, sseed, &params);
    state.init_short_memory(&formula);
    let mut derivs = Derivatives::new(n, m);
    for _ in 0..steps {
        euler_step(&formula, &mut state, &params, &mut derivs, -1.0);
    }
    fingerprint(&state)
}

#[test]
fn state_after_thousands_of_steps_matches_v0_5_15() {
    for (n, m, fseed, sseed, steps, want) in GOLDEN {
        let got = golden_fingerprint(n, m, fseed, sseed, steps);
        assert_eq!(
            got, want,
            "n={n} m={m}: fingerprint {got:#018x} after {steps} steps, v0.5.15 gave {want:#018x}"
        );
    }
}

#[test]
fn a_clause_added_later_is_seen_by_every_kernel() {
    // CDCL feedback appends clauses to a formula the kernels have already used.
    let n = 20;
    let mut formula = Formula::new(n, planted3(n, 86, 41));
    let params = Params::default();
    let mut rng = Rng(7);
    for added in [vec![1, -2, 3], vec![-4], vec![5, 5, -6], vec![7, -8, 9], vec![2, 3, 4, -5]] {
        for (kernel, sums, reads) in every_way() {
            // Use the formula before the change, so anything cached exists.
            let state = DmmState::new(&formula, 1, &params);
            let mut d = Derivatives::new(n, formula.num_clauses());
            compute_derivatives_using(kernel, sums, reads, &formula, &state, &params, &mut d);
        }
        formula.add_clause(&added);
        let m = formula.num_clauses();
        let mut state = DmmState::new(&formula, 1, &params);
        state.x_s = (0..m).map(|_| rng.on_range(0.0, 1.0)).collect();
        state.x_l = (0..m).map(|_| rng.on_range(1.0, 50.0)).collect();
        let mut want = Derivatives::new(n, m);
        original_derivatives(&formula, &state, &params, &mut want);
        for (kernel, sums, reads) in every_way() {
            let mut got = Derivatives::new(n, m);
            compute_derivatives_using(kernel, sums, reads, &formula, &state, &params, &mut got);
            assert_same_derivs(&want, &got, &format!("{} {sums:?} {reads:?} after adding {added:?}", kernel.name()));
        }
    }
}

#[test]
fn maxima_match_the_plain_loops() {
    let mut rng = Rng(5);
    for len in (0..40).chain([64, 100, 1000]) {
        let xs: Vec<f64> = (0..len).map(|_| rng.on_range(-3.0, 3.0)).collect();
        let want_abs = xs.iter().map(|x| x.abs()).fold(0.0f64, f64::max);
        for floor in [0.0, 1.5, 10.0] {
            let mut want = floor;
            for &x in &xs {
                if x > want {
                    want = x;
                }
            }
            for kernel in Kernel::available() {
                assert_eq!(max_abs(kernel, &xs).to_bits(), want_abs.to_bits(), "max_abs len {len}");
                assert_eq!(max_with(kernel, &xs, floor).to_bits(), want.to_bits(), "max_with len {len}");
            }
        }
    }
}
