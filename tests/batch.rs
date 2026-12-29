//! `batch::solve_seeds` must give each seed exactly the run it gets alone.
//!
//! Two references: the program run once per seed (`spinsat -s <seed>`), which
//! goes through `solver::solve`, and a batch of one seed, which takes its
//! steps with `integrator::euler_step` and is compared on the raw bits.

use std::collections::BTreeMap;
use std::process::Command;

use spinsat::batch::{bytes, solve_seeds, solve_seeds_with, unsupported, SeedResult, LANES};
use spinsat::dmm::Params;
use spinsat::finisher::FinisherConfig;
use spinsat::formula::Formula;
use spinsat::integrator::Method;
use spinsat::kernel::Kernel;
use spinsat::solver::{solve, RestartMode, SolveResult, SolverConfig, Strategy};

/// A small generator of its own, so that the formulas never change.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
}

/// `m` clauses of the given widths, each true under a hidden assignment. With
/// `repeats` a clause may hold a variable twice, with either sign.
fn planted(seed: u64, n: usize, m: usize, widths: &[usize], repeats: bool) -> Vec<Vec<i32>> {
    let mut random = Random(seed);
    let hidden: Vec<bool> = (0..n).map(|_| random.below(2) == 1).collect();
    let mut clauses = Vec::new();
    while clauses.len() < m {
        let width = widths[random.below(widths.len())];
        let mut clause: Vec<i32> = Vec::new();
        while clause.len() < width {
            let v = random.below(n) as i32 + 1;
            if repeats || !clause.iter().any(|l| l.abs() == v) {
                clause.push(if random.below(2) == 1 { v } else { -v });
            }
        }
        if clause.iter().any(|&l| (l > 0) == hidden[l.unsigned_abs() as usize - 1]) {
            clauses.push(clause);
        }
    }
    clauses
}

/// 3-SAT with a hidden solution that no literal leans to (Barthel et al. 2002,
/// p0 = 0.08), so that runs restart before they solve it.
fn hard(seed: u64, n: usize, m: usize) -> Vec<Vec<i32>> {
    let mut random = Random(seed);
    let clause = |random: &mut Random| {
        // Three, two or one true literals; every variable is true.
        let positive = match random.below(100) {
            0..8 => 3,
            8..42 => 2,
            _ => 1,
        };
        let mut clause: Vec<i32> = Vec::new();
        while clause.len() < 3 {
            let v = random.below(n) as i32 + 1;
            if !clause.iter().any(|l| l.abs() == v) {
                clause.push(if clause.len() < positive { v } else { -v });
            }
        }
        clause
    };
    (0..m).map(|_| clause(&mut random)).collect()
}

/// With every sign pattern on three variables, so that no run solves it.
fn unsolvable(mut clauses: Vec<Vec<i32>>) -> Vec<Vec<i32>> {
    clauses.extend((0..8).map(|s| (0..3).map(|i| if s >> i & 1 == 1 { i + 1 } else { -i - 1 }).collect()));
    clauses
}

fn config(max_steps: u64) -> SolverConfig {
    let mut c = SolverConfig {
        timeout_secs: 1e6,
        strategy: Strategy::Fixed(Method::Euler),
        ..Default::default()
    };
    c.max_steps = Some(max_steps);
    c.max_restarts = u32::MAX;
    c
}

type Row = (Option<Vec<bool>>, u64, u32, u64, u64, u64, usize, bool);

fn row(r: SeedResult) -> (u64, Row) {
    let bits = |x: f64| x.to_bits();
    let row = (
        r.solution,
        r.steps,
        r.restarts,
        bits(r.integration_time),
        bits(r.peak_xl_max),
        bits(r.final_dt),
        r.best_unsat,
        r.out_of_time,
    );
    (r.seed, row)
}

fn batch(kernel: Kernel, f: &Formula, p: &Params, c: &SolverConfig, seeds: &[u64]) -> BTreeMap<u64, Row> {
    let mut rows = BTreeMap::new();
    solve_seeds_with(kernel, f, p, c, seeds, |r| {
        let (seed, row) = row(r);
        assert!(rows.insert(seed, row).is_none(), "seed {seed} reported twice");
    });
    rows
}

/// Every seed alone, then all together with every kernel. Returns how many
/// seeds were solved and the most restarts any of them made.
fn same_as_alone(name: &str, f: &Formula, p: &Params, c: &SolverConfig, seeds: &[u64]) -> (usize, u32) {
    let alone: BTreeMap<u64, Row> =
        seeds.iter().flat_map(|&s| batch(Kernel::Scalar, f, p, c, &[s])).collect();
    for kernel in Kernel::available() {
        let together = batch(kernel, f, p, c, seeds);
        assert_eq!(together.len(), seeds.len(), "{name}, {}", kernel.name());
        for (seed, row) in &alone {
            assert!(together[seed] == *row, "{name}, {}, seed {seed} differs from its single run", kernel.name());
        }
    }
    (alone.values().filter(|r| r.0.is_some()).count(), alone.values().map(|r| r.2).max().unwrap())
}

#[test]
fn every_seed_runs_as_it_does_alone() {
    let f = Formula::new(120, planted(1, 120, 516, &[3], false));
    let p = Params::default().with_auto_zeta(4.3);
    let seeds: Vec<u64> = (1..=21).collect();
    let (solved, _) = same_as_alone("3-SAT", &f, &p, &config(1200), &seeds);
    // Both endings must occur, or the test says little.
    assert!((3..=18).contains(&solved), "{solved} of 21 solved");
}

#[test]
fn any_number_of_seeds_works() {
    let f = Formula::new(60, planted(2, 60, 250, &[3], false));
    let p = Params::default();
    for count in [0, 1, 2, 3, LANES as u64 - 1, LANES as u64, LANES as u64 + 1] {
        let seeds: Vec<u64> = (0..count).map(|i| u64::MAX - 7 * i).collect();
        let rows = batch(Kernel::best(), &f, &p, &config(300), &seeds);
        assert_eq!(rows.len() as u64, count);
        for (&seed, row) in &rows {
            assert!(batch(Kernel::Scalar, &f, &p, &config(300), &[seed])[&seed] == *row, "{count} seeds, {seed}");
        }
    }
}

#[test]
fn clauses_of_every_shape_run_as_they_do_alone() {
    let p = Params::default();
    let seeds: Vec<u64> = (1..=11).collect();
    for (name, widths, m, repeats) in [
        ("2-SAT", &[2][..], 90, false),
        ("4-SAT", &[4], 700, false),
        ("5-SAT", &[5], 1300, false),
        ("widths 1 to 9", &[1, 2, 2, 3, 3, 3, 4, 5, 6, 9], 260, false),
        ("repeated variables", &[1, 2, 3, 3, 4, 5, 7], 280, true),
    ] {
        let f = Formula::new(80, planted(3, 80, m, widths, repeats));
        same_as_alone(name, &f, &p, &config(700), &seeds);
    }
    // A clause of 70 literals, over the 64 that fit the kernels' fixed arrays.
    let mut wide = planted(4, 90, 300, &[3], false);
    wide.insert(100, planted(5, 90, 1, &[70], false).remove(0));
    same_as_alone("70 literals", &Formula::new(90, wide), &p, &config(500), &seeds);
}

#[test]
fn restarts_of_every_kind_run_as_they_do_alone() {
    let f = Formula::new(100, unsolvable(planted(6, 100, 420, &[3], false)));
    let p = Params::default();
    let seeds: Vec<u64> = (1..=9).collect();
    for mode in [
        RestartMode::Cold,
        RestartMode::Warm,
        RestartMode::WarmRandom,
        RestartMode::AntiPhase,
        RestartMode::Cycling,
        RestartMode::Cycling2,
    ] {
        let mut c = config(400);
        c.restart_mode = mode;
        c.stagnation_check_interval = 10;
        c.stagnation_patience = 2;
        let (_, restarts) = same_as_alone(&format!("{mode:?}"), &f, &p, &c, &seeds);
        assert!(restarts >= 4, "{mode:?}: only {restarts} restarts");
        c.max_restarts = 3;
        let (_, restarts) = same_as_alone(&format!("{mode:?}, 3 attempts"), &f, &p, &c, &seeds);
        assert_eq!(restarts, 3);
    }
}

#[test]
fn every_parameter_reaches_the_batch() {
    let f = Formula::new(100, planted(7, 100, 430, &[3], false));
    let seeds: Vec<u64> = (1..=9).collect();
    let d = Params::default;
    for (name, p) in [
        ("alpha", Params { alpha_interval: 3.0, alpha_initial: 4.0, ..d() }),
        ("alpha factors", Params { alpha_interval: 2.0, alpha_up: 1.4, alpha_down: 0.7, ..d() }),
        ("rates", Params { beta: 31.0, gamma: 0.3, delta: 0.07, epsilon: 2e-3, zeta: 0.03, ..d() }),
        ("time steps", Params { dt_min: 0.3, dt_max: 0.5, ..d() }),
        ("the paper's rigidity", Params { rigidity_linear: true, ..d() }),
    ] {
        same_as_alone(name, &f, &p, &config(800), &seeds);
        let plain = batch(Kernel::best(), &f, &d(), &config(800), &seeds);
        assert!(plain != batch(Kernel::best(), &f, &p, &config(800), &seeds), "{name} changes nothing");
    }
}

#[test]
fn the_finisher_runs_as_it_does_alone() {
    let f = Formula::new(150, planted(8, 150, 640, &[3], false));
    let p = Params::default();
    let seeds: Vec<u64> = (1..=12).collect();
    let mut c = config(1500);
    c.stagnation_check_interval = 100;
    c.stagnation_patience = 4;
    let without = batch(Kernel::best(), &f, &p, &c, &seeds);
    c.finisher = Some(FinisherConfig::default());
    same_as_alone("finisher", &f, &p, &c, &seeds);
    assert!(without != batch(Kernel::best(), &f, &p, &c, &seeds), "the finisher never ran");
}

/// `batch::Run` repeats the bookkeeping of `solver::solve`: when to restart,
/// from where, with which seed, when to call the finisher. A run that ends in
/// the same assignment after many restarts did all of that the same way.
#[test]
fn restarts_and_the_finisher_agree_with_the_solver() {
    let mut f = Formula::new(40, hard(13, 40, 172));
    let p = Params::default();
    let seeds: Vec<u64> = (1..=30).collect();
    // A finisher that mostly fails, called again and again over the restarts.
    let weak = FinisherConfig { max_unsat: 12, budget_per_var: 0.1, ..Default::default() };
    for finisher in [None, Some(FinisherConfig::default()), Some(weak)] {
        for mode in [RestartMode::Warm, RestartMode::Cycling, RestartMode::Cycling2] {
            let mut c = config(4000);
            c.restart_mode = mode;
            c.stagnation_check_interval = 20;
            c.stagnation_patience = 3;
            c.finisher = finisher.clone();
            let mut far = 0;
            for pair in seeds.chunks(2) {
                for (seed, row) in batch(Kernel::Scalar, &f, &p, &c, pair) {
                    c.initial_seed = seed;
                    let alone = match solve(&mut f, &p, &c) {
                        SolveResult::Sat(found) => Some(found),
                        _ => None,
                    };
                    assert!(alone == row.0, "{mode:?}, finisher {}, seed {seed}", finisher.is_some());
                    far += usize::from(row.0.is_some() && row.2 >= 3);
                }
            }
            // With the finisher, runs end before that.
            assert!(far >= 5 || finisher.is_some(), "{mode:?}: only {far} runs solved after 3 or more restarts");
        }
    }
}

#[test]
fn the_time_limit_ends_every_seed() {
    let f = Formula::new(100, unsolvable(planted(9, 100, 430, &[3], false)));
    let mut c = config(1);
    c.max_steps = None;
    c.timeout_secs = 0.05;
    // More seeds than lanes: those that never get a turn are reported too.
    for count in [2, 20] {
        let seeds: Vec<u64> = (1..=count).collect();
        let mut ended = Vec::new();
        solve_seeds(&f, &Params::default(), &c, &seeds, |r| {
            assert!(r.out_of_time && r.solution.is_none() && r.best_unsat > 0);
            ended.push(r.seed);
        });
        ended.sort();
        assert_eq!(ended, seeds);
    }
}

#[test]
fn what_it_cannot_run_is_named() {
    let p = Params::default();
    assert_eq!(unsupported(&p, &config(1)), None);
    let with = |change: fn(&mut SolverConfig)| {
        let mut c = config(1);
        change(&mut c);
        unsupported(&p, &c)
    };
    assert!(with(|c| c.strategy = Strategy::Fixed(Method::Rk4)).is_some());
    assert!(with(|c| c.fast_kernel = true).is_some());
    assert!(with(|c| c.use_sparse_engine = true).is_some());
    assert!(with(|c| c.enable_ser = true).is_some());
    assert!(with(|c| c.cdcl_fallback = true).is_some());
    assert!(with(|c| c.enable_unsat_detection = true).is_some());
    assert!(unsupported(&Params { activity_threshold: 0.01, ..p }, &config(1)).is_some());
    let small = Formula::new(10, vec![vec![1, 2, 3]]);
    let large = Formula::new(1000, planted(1, 1000, 4000, &[3], false));
    // 256 bytes per clause and 256 per variable, for eight runs.
    assert!(bytes(&small) < bytes(&large) && bytes(&large) >= 5000 * 256);
}

// --- the program ---

fn spinsat(path: &str, options: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_spinsat")).arg(path).args(options).output().unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (out.status.code().unwrap(), text(out.stdout), text(out.stderr))
}

fn file(name: &str, n: usize, clauses: &[Vec<i32>]) -> String {
    let path = std::env::temp_dir().join(format!("spinsat-batch-{}-{name}.cnf", std::process::id()));
    let mut text = format!("p cnf {n} {}\n", clauses.len());
    for c in clauses {
        for l in c {
            text += &format!("{l} ");
        }
        text += "0\n";
    }
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_string()
}

/// Run the seeds with `--seeds` and one by one, and compare every number.
/// Returns the statuses.
fn program_agrees(path: &str, options: &[&str], list: &str, seeds: &[u64]) -> Vec<String> {
    let (code, out, err) = spinsat(path, &[options, &["--seeds", list]].concat());
    assert_eq!(code, 0, "{err}");
    let mut lines = out.lines();
    assert_eq!(
        lines.next(),
        Some("seed,status,steps,restarts,integration_time,peak_xl_max,final_dt,best_unsat")
    );
    let rows: Vec<Vec<&str>> = lines.map(|l| l.split(',').collect()).collect();
    let mut ended: Vec<u64> = rows.iter().map(|r| r[0].parse().unwrap()).collect();
    ended.sort();
    assert_eq!(ended, seeds);
    for row in &rows {
        let (_, out, err) = spinsat(path, &[options, &["-s", row[0]]].concat());
        let said = |key: &str| {
            let start = format!("c {key}: ");
            err.lines().find_map(|l| l.strip_prefix(&start)).unwrap().to_string()
        };
        assert!(out.contains(&format!("s {}", row[1])), "{options:?}, seed {}: {out}", row[0]);
        for (key, column) in [("steps", 2), ("integration_time", 4), ("peak_xl_max", 5), ("final_dt", 6)] {
            assert_eq!(said(key), row[column], "{options:?}, seed {}: {key}", row[0]);
        }
    }
    let solved = rows.iter().filter(|r| r[1] == "SATISFIABLE").count();
    assert!(err.contains(&format!("c Seeds: {solved} of {} solved, 0 cut off", rows.len())), "{err}");
    rows.iter().map(|r| r[1].to_string()).collect()
}

#[test]
fn the_program_prints_what_single_runs_print() {
    let widths = [2, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3];
    let path = file("rows", 250, &planted(10, 250, 1090, &widths, false));
    let options = ["--max-steps", "450", "--alpha-interval", "20"];
    let seeds: Vec<u64> = [5].into_iter().chain(30..=41).collect();
    let said = program_agrees(&path, &options, "5,30-41", &seeds);
    assert!(said.iter().any(|s| s == "SATISFIABLE") && said.iter().any(|s| s == "UNKNOWN"), "{said:?}");
    std::fs::remove_file(path).unwrap();
}

/// Two seeds are run without the lanes, which
/// keeps this test short: the program restarts only after 10,000 steps.
#[test]
fn the_program_restarts_as_single_runs_do() {
    let path = file("restarts", 12, &unsolvable(planted(12, 12, 44, &[3], false)));
    let options = ["--no-preprocess", "--stagnation-patience", "1", "--max-steps", "25000"];
    program_agrees(&path, &options, "7-8", &[7, 8]);
    let (_, out, err) = spinsat(&path, &["--no-preprocess", "--seeds", "1-9", "--timeout", "0.1"]);
    assert_eq!(out.matches(",TIMEOUT,").count(), 9, "{out}");
    assert!(err.contains("c Seeds: 0 of 9 solved, 9 cut off"), "{err}");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn the_program_refuses_what_it_cannot_do() {
    let path = file("refuse", 30, &planted(11, 30, 100, &[3], false));
    for list in ["", "a", "3-", "-3", "5-2", "1,,2", "1-9999999", "0-18446744073709551615", "1.5"] {
        let (code, out, err) = spinsat(&path, &["--seeds", list]);
        assert_eq!((code, out.as_str()), (1, ""), "{list:?}");
        assert!(err.contains("--seeds needs"), "{list:?}: {err}");
    }
    for other in [
        &["-s", "3"][..],
        &["-m", "rk4"],
        &["--fast-kernel"],
        &["--ser"],
        &["--maxsat"],
        &["--proof", "/nonexistent/proof"],
        &["--activity-threshold", "0.01"],
    ] {
        let (code, out, err) = spinsat(&path, &[&["--seeds", "1-9"], other].concat());
        assert_eq!((code, out.as_str()), (1, ""), "{other:?}");
        assert!(err.contains("cannot be combined with"), "{other:?}: {err}");
    }
    std::fs::remove_file(path).unwrap();
}
