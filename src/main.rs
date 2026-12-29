use std::env;
use std::process;

use spinsat::aligned::CacheAligned;
use spinsat::batch;
use spinsat::dmm::Params;
use spinsat::parser;
use spinsat::preprocess;
use spinsat::integrator::Method;
use spinsat::solver::{solve, RestartMode, SolveResult, SolverConfig, Strategy};

/// `CacheAligned`, with a failed allocation turned into a clean `s UNKNOWN` exit.
///
/// Rust's default is to abort (SIGABRT) when memory runs out, which a
/// benchmark harness records as a crash. Running out of memory on a huge
/// instance is an ordinary "could not solve", so say that and exit normally.
/// Memory that CaDiCaL allocates in C++ does not pass through here.
struct ExitOnOom;

static OOM_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cold]
fn exit_on_oom(size: usize) -> ! {
    use std::sync::atomic::Ordering;
    if OOM_SEEN.swap(true, Ordering::SeqCst) {
        process::abort();
    }
    // Write without allocating: raw file descriptors, fixed messages.
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::mem::ManuallyDrop;
        use std::os::fd::FromRawFd;
        let mut err = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(2) });
        let _ = err.write_all(b"c Out of memory; giving up on this instance\n");
        let mut out = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(1) });
        let _ = out.write_all(b"s UNKNOWN\n");
    }
    let _ = size;
    process::exit(0);
}

unsafe impl std::alloc::GlobalAlloc for ExitOnOom {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        let p = unsafe { CacheAligned.alloc(layout) };
        if p.is_null() {
            exit_on_oom(layout.size());
        }
        p
    }
    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        let p = unsafe { CacheAligned.alloc_zeroed(layout) };
        if p.is_null() {
            exit_on_oom(layout.size());
        }
        p
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { CacheAligned.realloc(ptr, layout, new_size) };
        if p.is_null() {
            exit_on_oom(new_size);
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        unsafe { CacheAligned.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: ExitOnOom = ExitOnOom;

/// Read the value `args[i]` of the option `args[i - 1]`. A missing, unreadable or
/// refused value ends the program: running on with a default would answer a
/// different question from the one asked, and nothing in the result would show it.
fn checked<T: std::str::FromStr>(
    args: &[String],
    i: usize,
    expected: &str,
    accept: impl Fn(&T) -> bool,
) -> T {
    let value = args.get(i).and_then(|s| s.parse().ok()).filter(accept);
    value.unwrap_or_else(|| {
        let given = args.get(i).map_or("nothing".into(), |s| format!("'{s}'"));
        eprintln!("Option {} needs {expected}, got {given}", args[i - 1]);
        process::exit(1);
    })
}

fn number(args: &[String], i: usize) -> f64 {
    checked(args, i, "a finite number", |v: &f64| v.is_finite())
}

/// A time limit; `inf` means none.
fn seconds(args: &[String], i: usize) -> f64 {
    checked(args, i, "a number of seconds", |v: &f64| *v >= 0.0)
}

fn whole_number<T: std::str::FromStr>(args: &[String], i: usize) -> T {
    checked(args, i, "a whole number that is not negative", |_| true)
}

/// The most seeds `--seeds` takes: a mistyped range should not fill the memory.
const MOST_SEEDS: usize = 1_000_000;

/// The seeds in a list such as `3,7,20-29`, in its order.
fn seed_list(text: &str) -> Option<Vec<u64>> {
    let mut seeds = Vec::new();
    for part in text.split(',') {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (first, last): (u64, u64) = (first.parse().ok()?, last.parse().ok()?);
        if last < first || last - first >= (MOST_SEEDS - seeds.len()) as u64 {
            return None;
        }
        seeds.extend(first..=last);
    }
    Some(seeds)
}

fn main() {
    let args: Vec<String> = env::args().collect();

    let mut cnf_path: Option<String> = None;
    let mut timeout: f64 = 5000.0;
    let mut seed: u64 = 42;
    let mut seed_given = false;
    let mut seeds: Option<Vec<u64>> = None;
    let mut zeta: Option<f64> = None;
    let mut auto_zeta = true;
    let mut strategy = Strategy::Fixed(Method::Euler);
    let mut do_preprocess = true;
    let mut cdcl_fallback = false;
    let mut proof_path: Option<String> = None;
    let mut detect_unsat = false;
    let mut no_restart = false;
    let mut fast_kernel = false;
    let mut cli_max_steps: Option<u64> = None;
    let mut restart_mode = RestartMode::Cycling;
    let mut restart_noise: f64 = 0.05;
    let mut xl_decay: f64 = 0.5;
    let mut use_sparse_engine = false;
    let mut enable_ser = false;
    let mut finisher: Option<spinsat::finisher::FinisherConfig> = None;
    let mut cli_beta: Option<f64> = None;
    let mut cli_dt_min: Option<f64> = None;
    let mut cli_gamma: Option<f64> = None;
    let mut cli_delta: Option<f64> = None;
    let mut cli_epsilon: Option<f64> = None;
    let mut cli_alpha_initial: Option<f64> = None;
    let mut cli_alpha_up: Option<f64> = None;
    let mut cli_alpha_down: Option<f64> = None;
    let mut cli_alpha_interval: Option<f64> = None;
    let mut cli_activity_threshold: Option<f64> = None;
    let mut rigidity_linear = false;
    let mut cli_stagnation_patience: Option<u32> = None;
    let mut maxsat_mode = false;
    let mut maxsat_cap: Option<f64> = None;
    let mut maxsat_leak: f64 = 0.0;
    #[cfg(feature = "trace")]
    let mut trace_mode: Option<String> = None;
    #[cfg(feature = "trace")]
    let mut trace_interval: u64 = 1000;
    #[cfg(feature = "trace")]
    let mut trace_output = String::from("trace.bin");
    #[cfg(feature = "trace")]
    let mut trace_memory = false;

    // Parse arguments
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--timeout" | "-t" => {
                i += 1;
                timeout = seconds(&args, i);
            }
            "--seed" | "-s" => {
                i += 1;
                seed = whole_number(&args, i);
                seed_given = true;
            }
            "--seeds" => {
                i += 1;
                seeds = args.get(i).and_then(|s| seed_list(s));
                if seeds.is_none() {
                    let given = args.get(i).map_or("nothing".into(), |s| format!("'{s}'"));
                    eprintln!("Option --seeds needs whole numbers and ranges such as 1-64 or 3,7,20-29, at most {MOST_SEEDS} seeds, got {given}");
                    process::exit(1);
                }
            }
            "--zeta" | "-z" => {
                i += 1;
                zeta = Some(number(&args, i));
                auto_zeta = false;
            }
            "--method" | "-m" => {
                i += 1;
                strategy = args
                    .get(i)
                    .and_then(|s| Strategy::from_str(s))
                    .unwrap_or_else(|| {
                        eprintln!(
                            "Invalid method. Use: euler, trapezoid, rk4, alternate, probe, auto"
                        );
                        process::exit(1);
                    });
            }
            "--no-auto-zeta" => {
                auto_zeta = false;
            }
            "--version" | "-V" => {
                println!("spinsat {}", env!("CARGO_PKG_VERSION"));
                process::exit(0);
            }
            "--no-preprocess" => {
                do_preprocess = false;
            }
            "--cdcl-fallback" => {
                cdcl_fallback = true;
            }
            "--proof" => {
                i += 1;
                proof_path = Some(checked(&args, i, "a file name", |_: &String| true));
            }
            "--detect-unsat" => {
                detect_unsat = true;
            }
            "--no-restart" => {
                no_restart = true;
            }
            "--fast-kernel" => {
                fast_kernel = true;
            }
            "--max-steps" => {
                i += 1;
                cli_max_steps = Some(checked(&args, i, "a whole number above 0", |v: &u64| *v > 0));
            }
            "--rigidity" => {
                i += 1;
                rigidity_linear = match args.get(i).map(|s| s.as_str()) {
                    Some("paper") | Some("linear") => true,
                    Some("squared") => false,
                    _ => {
                        eprintln!("Invalid rigidity form. Use: paper, squared");
                        process::exit(1);
                    }
                };
            }
            "--preset" => {
                i += 1;
                match args.get(i).map(|s| s.as_str()) {
                    // The settings that won on planted 3-SAT in the 2026-12-27 lab runs
                    // (AVX-512 port study and near-miss finisher study): zeta 0.003, the
                    // paper's rigidity (Eq. 6), one continuous run, PAWS finisher.
                    // Later options on the command line still override these.
                    Some("planted") => {
                        zeta = Some(0.003);
                        auto_zeta = false;
                        rigidity_linear = true;
                        no_restart = true;
                        finisher.get_or_insert_with(Default::default);
                    }
                    // The settings tuned on Ramsey colorings (clauses of 3 to 15 literals), see
                    // docs/wide-clauses.md: zeta 1, the paper's rigidity, no preprocessing,
                    // PAWS finisher from 10 violated clauses.
                    Some("wide") => {
                        zeta = Some(1.0);
                        auto_zeta = false;
                        rigidity_linear = true;
                        do_preprocess = false;
                        finisher.get_or_insert_with(Default::default).max_unsat = 10;
                    }
                    _ => {
                        eprintln!("Invalid preset. Use: planted, wide");
                        process::exit(1);
                    }
                }
            }
            "--stagnation-patience" => {
                i += 1;
                cli_stagnation_patience = Some(whole_number(&args, i));
            }
            "--restart-mode" | "-r" => {
                i += 1;
                restart_mode = args
                    .get(i)
                    .and_then(|s| RestartMode::from_str(s))
                    .unwrap_or_else(|| {
                        eprintln!("Invalid restart mode. Use: cold, warm, warm-random, anti-phase, cycling, cycling2");
                        process::exit(1);
                    });
            }
            "--restart-noise" => {
                i += 1;
                restart_noise = number(&args, i);
            }
            "--xl-decay" => {
                i += 1;
                xl_decay = number(&args, i);
            }
            "--beta" => {
                i += 1;
                cli_beta = Some(number(&args, i));
            }
            "--dt-min" => {
                i += 1;
                cli_dt_min = Some(checked(&args, i, "a number above 0", |v: &f64| {
                    v.is_finite() && *v > 0.0
                }));
            }
            "--gamma" => {
                i += 1;
                cli_gamma = Some(number(&args, i));
            }
            "--delta" => {
                i += 1;
                cli_delta = Some(number(&args, i));
            }
            "--epsilon" => {
                i += 1;
                cli_epsilon = Some(number(&args, i));
            }
            "--alpha-initial" => {
                i += 1;
                cli_alpha_initial = Some(number(&args, i));
            }
            "--alpha-up-mult" => {
                i += 1;
                cli_alpha_up = Some(number(&args, i));
            }
            "--alpha-down-mult" => {
                i += 1;
                cli_alpha_down = Some(number(&args, i));
            }
            "--alpha-interval" => {
                i += 1;
                cli_alpha_interval = Some(number(&args, i));
            }
            "--activity-threshold" => {
                i += 1;
                cli_activity_threshold = Some(number(&args, i));
            }
            "--ser" => {
                enable_ser = true;
            }
            "--maxsat" => {
                maxsat_mode = true;
            }
            "--maxsat-cap" => {
                i += 1;
                maxsat_cap = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v >= 1.0);
                if maxsat_cap.is_none() {
                    eprintln!("--maxsat-cap needs a number of at least 1");
                    process::exit(1);
                }
            }
            "--maxsat-leak" => {
                i += 1;
                maxsat_leak = match args.get(i).and_then(|s| s.parse::<f64>().ok()) {
                    Some(v) if v.is_finite() && v >= 0.0 => v,
                    _ => {
                        eprintln!("--maxsat-leak needs a number of at least 0");
                        process::exit(1);
                    }
                };
            }
            "--finisher" => {
                finisher.get_or_insert_with(Default::default);
            }
            "--finisher-k" => {
                i += 1;
                let k = args.get(i).and_then(|s| s.parse::<usize>().ok()).filter(|&k| k >= 1).unwrap_or_else(|| {
                    eprintln!("--finisher-k needs a whole number of at least 1");
                    process::exit(1);
                });
                finisher.get_or_insert_with(Default::default).max_unsat = k;
            }
            "--finisher-budget" => {
                i += 1;
                let b = args.get(i).and_then(|s| s.parse::<f64>().ok()).filter(|&b| b > 0.0).unwrap_or_else(|| {
                    eprintln!("--finisher-budget needs a positive number (iterations per variable)");
                    process::exit(1);
                });
                finisher.get_or_insert_with(Default::default).budget_per_var = b;
            }
            "--sparse-engine" => {
                use_sparse_engine = true;
            }
            #[cfg(feature = "trace")]
            "--trace" => {
                i += 1;
                trace_mode = args.get(i).cloned();
            }
            #[cfg(feature = "trace")]
            "--trace-interval" => {
                i += 1;
                trace_interval =
                    checked(&args, i, "a whole number above 0", |v: &u64| *v > 0);
            }
            #[cfg(feature = "trace")]
            "--trace-output" => {
                i += 1;
                trace_output = checked(&args, i, "a file name", |_: &String| true);
            }
            #[cfg(feature = "trace")]
            "--trace-memory" => {
                trace_memory = true;
            }
            "--help" | "-h" => {
                eprintln!("Usage: spinsat [OPTIONS] <instance.cnf>");
                eprintln!();
                eprintln!("Options:");
                eprintln!("  -t, --timeout <secs>   Timeout in seconds (default: 5000)");
                eprintln!("  -s, --seed <n>         Initial random seed (default: 42)");
                eprintln!("  -m, --method <name>    Strategy: euler, trapezoid, rk4, bs3, strang, alternate, probe, auto (default: euler)");
                eprintln!("  -z, --zeta <val>       Learning rate (default: auto by ratio)");
                eprintln!("      --no-auto-zeta     Disable auto zeta selection");
                eprintln!("      --no-preprocess    Skip CNF preprocessing");
                eprintln!("      --cdcl-fallback    Enable CaDiCaL CDCL fallback for UNSAT detection");
                eprintln!("      --proof <path>     Write DRAT proof to file (requires --cdcl-fallback; turns preprocessing off)");
                eprintln!("      --detect-unsat     Enable UNSAT signal detection with CaDiCaL handoff");
                #[cfg(feature = "trace")]
                {
                    eprintln!("      --trace <mode>     Trace solution path: full or snapshot");
                    eprintln!("      --trace-interval N Steps between snapshots (default: 1000)");
                    eprintln!("      --trace-output <p> Trace output file (default: trace.bin)");
                    eprintln!("      --trace-memory     Also trace x_s and x_l memory variables");
                }
                eprintln!("      --rigidity <form>  Rigidity term: squared (default, C_m^2) or paper (Eq. 6, C_m)");
                eprintln!("      --stagnation-patience <n>  Restart after n checks (5000 steps each) with no new best (default: ceil(0.08 x vars), at least 20)");
                eprintln!("  -r, --restart-mode <m>  Restart mode: cold, warm, warm-random, anti-phase, cycling, cycling2 (default: cycling)");
                eprintln!("      --restart-noise <v> Noise scale for warm/anti-phase restarts (default: 0.05)");
                eprintln!("      --xl-decay <v>      x_l decay factor for warm restarts (default: 0.5)");
                eprintln!("      --no-restart       Disable restarts (single continuous integration run; overrides --stagnation-patience)");
                eprintln!("      --fast-kernel      32-bit Euler kernel, 16 clauses at a time. Changes rounding: step counts differ (default: off)");
                eprintln!("      --seeds <list>     Run many seeds, such as 1-64 or 3,7,20-29, eight at a time on one core; prints a CSV line for each instead of an answer (plain Euler; --timeout is for all together, --max-steps for each)");
                eprintln!("      --max-steps <n>    Stop with no answer after n integration steps in total (default: no limit)");
                eprintln!("      --beta <val>       Short-term memory growth rate (default: 20)");
                eprintln!("      --dt-min <val>     Smallest adaptive time step (default: 2^-7 = 0.0078125)");
                eprintln!("      --gamma <val>      Short-term memory threshold (default: 0.25)");
                eprintln!("      --delta <val>      Long-term memory threshold (default: 0.05)");
                eprintln!("      --epsilon <val>    Trapping rate (default: 1e-3)");
                eprintln!("      --alpha-initial <v> Initial per-clause alpha_m (default: 5)");
                eprintln!("      --alpha-up-mult <v> Alpha increase multiplier (default: 1.1)");
                eprintln!("      --alpha-down-mult <v> Alpha decrease multiplier (default: 0.9)");
                eprintln!("      --alpha-interval <v> Time between alpha adjustments (default: 1e4)");
                eprintln!("      --activity-threshold <v> Skip voltage derivs for satisfied clauses (0=off, try 0.01)");
                eprintln!("      --ser              Enable SER convergence acceleration (grows dt near solution)");
                eprintln!("      --preset planted   zeta 0.003, paper rigidity, no restarts, finisher (for planted 3-SAT)");
                eprintln!("      --preset wide      zeta 1, paper rigidity, no preprocessing, finisher from 10 violated clauses (for long clauses, see docs/wide-clauses.md)");
                eprintln!("      --finisher         Hand near-solutions (at most 3 violated clauses) to a short PAWS local search");
                eprintln!("      --finisher-k <n>   Violated-clause limit for a handoff (default: 3; implies --finisher)");
                eprintln!("      --finisher-budget <v> Local-search iterations per variable per handoff (default: 100; implies --finisher)");
                eprintln!("      --sparse-engine    Use sparse matrix derivative engine (challenger)");
                eprintln!("      --maxsat           MaxSAT mode: run to the time limit and report the assignment with the lowest cost (reads cnf and wcnf; see docs/maxsat.md)");
                eprintln!("      --maxsat-cap <v>   MaxSAT mode: upper bound on soft clauses' long-term memory (default: none)");
                eprintln!("      --maxsat-leak <v>  MaxSAT mode: leak rate of soft clauses' long-term memory (default: 0)");
                eprintln!("  -V, --version          Print version");
                eprintln!("  -h, --help             Show this help");
                process::exit(0);
            }
            arg if !arg.starts_with('-') => {
                if let Some(first) = &cnf_path {
                    eprintln!("Two input files given: {first} and {arg}");
                    process::exit(1);
                }
                cnf_path = Some(arg.to_string());
            }
            _ => {
                eprintln!("Unknown option: {}", args[i]);
                process::exit(1);
            }
        }
        i += 1;
    }

    let cnf_path = match cnf_path {
        Some(p) => p,
        None => {
            eprintln!("Usage: spinsat [OPTIONS] <instance.cnf>");
            process::exit(1);
        }
    };

    if seeds.is_some() {
        let clash = if seed_given {
            Some("--seed")
        } else if maxsat_mode {
            Some("--maxsat")
        } else if proof_path.is_some() {
            Some("--proof")
        } else {
            None
        };
        if let Some(other) = clash {
            eprintln!("--seeds cannot be combined with {other}");
            process::exit(1);
        }
    }

    if proof_path.is_some() && do_preprocess {
        // Preprocessing renumbers variables and drops clauses, and its own steps are
        // not in the proof, so the proof would not be about the input file.
        eprintln!("c Preprocessing is off: a proof has to refute the input itself");
        do_preprocess = false;
    }

    // The time limit covers the whole run: parsing, preprocessing and solving.
    let run_start = std::time::Instant::now();

    if maxsat_mode {
        if fast_kernel || cli_max_steps.is_some() {
            eprintln!("c --fast-kernel and --max-steps do not apply in MaxSAT mode and are ignored");
        }
        let mut params = Params::default();
        if let Some(v) = cli_beta { params.beta = v; }
        if let Some(v) = cli_dt_min { params.dt_min = v.min(params.dt_max); }
        if let Some(v) = cli_gamma { params.gamma = v; }
        if let Some(v) = cli_delta { params.delta = v; }
        if let Some(v) = cli_epsilon { params.epsilon = v; }
        if let Some(v) = cli_alpha_initial { params.alpha_initial = v; }
        if let Some(v) = cli_alpha_up { params.alpha_up = v; }
        if let Some(v) = cli_alpha_down { params.alpha_down = v; }
        if let Some(v) = cli_alpha_interval { params.alpha_interval = v; }
        params.rigidity_linear = rigidity_linear;
        run_maxsat(
            &cnf_path, params, zeta, auto_zeta, timeout, seed, maxsat_cap, maxsat_leak, run_start,
        );
        return;
    }

    // Parse DIMACS CNF
    let raw_formula = match parser::parse_dimacs(&cnf_path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("c Error parsing {}: {}", cnf_path, e);
            println!("s UNKNOWN");
            process::exit(1);
        }
    };

    let original_num_vars = raw_formula.num_vars;
    let original_num_clauses = raw_formula.num_clauses();

    eprintln!("c SpinSAT v{} — DMM-based SAT solver", env!("CARGO_PKG_VERSION"));
    eprintln!(
        "c Instance: {} variables, {} clauses (ratio {:.2})",
        original_num_vars,
        original_num_clauses,
        original_num_clauses as f64 / original_num_vars as f64,
    );

    // Preprocess and build formula
    use spinsat::formula::Formula;
    let raw_clauses = raw_formula.into_raw_clauses();
    if raw_clauses.iter().any(Vec::is_empty) {
        println!("s UNSATISFIABLE");
        return;
    }

    let (formula, preprocess_result) = if do_preprocess {
        // Preprocessing may use at most a tenth of the time limit.
        let preprocess_deadline = std::time::Duration::try_from_secs_f64(timeout * 0.1)
            .ok()
            .and_then(|d| run_start.checked_add(d));
        let result = preprocess::preprocess_with_deadline(
            original_num_vars,
            raw_clauses,
            preprocess_deadline,
        );
        if result.stats.stopped_at_deadline {
            eprintln!("c Preprocessing stopped at its time budget ({:.1}s)", timeout * 0.1);
        }

        eprintln!(
            "c Preprocessing: {} vars → {}, {} clauses → {} (eliminated {} vars, {} clauses)",
            original_num_vars,
            result.num_vars,
            original_num_clauses,
            result.clauses.len(),
            result.stats.vars_eliminated,
            result.stats.clauses_eliminated,
        );
        eprintln!(
            "c   unit_prop={}, pure_lit={}, subsump={}, self_sub={}, bve={}, probe={}",
            result.stats.unit_props,
            result.stats.pure_literals,
            result.stats.subsumptions,
            result.stats.self_subsumptions,
            result.stats.bve_eliminations,
            result.stats.failed_literals,
        );

        if result.clauses.iter().any(|c| c.is_empty()) {
            // Unsatisfiable if preprocessing is right. It writes no proof and a
            // wrong UNSATISFIABLE disqualifies a solver, so say UNKNOWN; only an
            // empty clause in the input itself is reported as UNSATISFIABLE.
            eprintln!("c Preprocessing derived an empty clause");
            println!("s UNKNOWN");
            process::exit(0);
        }

        if result.num_vars == 0 {
            // Fully solved by preprocessing
            eprintln!("c Solved by preprocessing alone!");
            let full_assignment = result.reconstruct_assignment(&[], original_num_vars);
            println!("s SATISFIABLE");
            print_assignment(&full_assignment);
            process::exit(0);
        }

        let formula = Formula::new(result.num_vars, result.clauses.clone());
        (formula, Some(result))
    } else {
        (Formula::new(original_num_vars, raw_clauses), None)
    };
    let mut formula = formula;

    let ratio = formula.num_clauses() as f64 / formula.num_vars as f64;

    // Set parameters
    let mut params = Params::default();
    if let Some(v) = cli_beta { params.beta = v; }
    if let Some(v) = cli_dt_min { params.dt_min = v.min(params.dt_max); }
    if let Some(v) = cli_gamma { params.gamma = v; }
    if let Some(v) = cli_delta { params.delta = v; }
    if let Some(v) = cli_epsilon { params.epsilon = v; }
    if let Some(v) = cli_alpha_initial { params.alpha_initial = v; }
    if let Some(v) = cli_alpha_up { params.alpha_up = v; }
    if let Some(v) = cli_alpha_down { params.alpha_down = v; }
    if let Some(v) = cli_alpha_interval { params.alpha_interval = v; }
    if let Some(v) = cli_activity_threshold { params.activity_threshold = v; }
    params.rigidity_linear = rigidity_linear;
    if auto_zeta {
        params = params.with_auto_zeta(ratio);
    }
    if let Some(z) = zeta {
        params.zeta = z;
    }

    eprintln!(
        "c Parameters: strategy={:?}, restart_mode={:?}, zeta={:.0e}, seed={}",
        strategy,
        restart_mode,
        params.zeta,
        seeds.as_ref().map_or(seed.to_string(), |s| format!("{} seeds", s.len())),
    );
    eprintln!(
        "c ODE params: beta={}, gamma={}, delta={}, epsilon={:.0e}, dt_min={:e}",
        params.beta, params.gamma, params.delta, params.epsilon, params.dt_min
    );
    eprintln!(
        "c Alpha params: initial={}, up_mult={}, down_mult={}, interval={}",
        params.alpha_initial, params.alpha_up, params.alpha_down, params.alpha_interval
    );

    // Configure solver
    #[cfg(feature = "trace")]
    if trace_mode.is_some() && do_preprocess {
        eprintln!("c Trace: variables are numbered as in the simplified formula; use --no-preprocess to keep the file's numbers");
    }

    let mut config = SolverConfig {
        timeout_secs: timeout,
        initial_seed: seed,
        strategy,
        restart_mode,
        restart_noise,
        xl_decay,
        cdcl_fallback,
        proof_path,
        enable_unsat_detection: detect_unsat,
        #[cfg(feature = "trace")]
        trace_config: trace_mode.map(|mode| {
            use spinsat::trace::{TraceConfig, TraceMode};
            let mode = match mode.as_str() {
                "full" => TraceMode::Full,
                "snapshot" => TraceMode::Snapshot { interval_steps: trace_interval },
                _ => {
                    eprintln!("Invalid trace mode '{}'. Use: full, snapshot", mode);
                    process::exit(1);
                }
            };
            TraceConfig {
                mode,
                output_path: trace_output.clone(),
                trace_memory,
            }
        }),
        ..Default::default()
    };

    config.use_sparse_engine = use_sparse_engine;
    config.time_already_used_secs = run_start.elapsed().as_secs_f64();
    config.enable_ser = enable_ser;
    config.finisher = finisher;
    config.fast_kernel = fast_kernel;
    config.max_steps = cli_max_steps;

    config.stagnation_patience = match cli_stagnation_patience {
        Some(p) => p.max(1),
        None => spinsat::solver::default_stagnation_patience(formula.num_vars),
    };
    // The time limit ends the run, not a number of restarts: small formulas reach
    // the library's default of 1000 within minutes of a 5000 s limit.
    config.max_restarts = u32::MAX;
    if no_restart {
        config.stagnation_patience = u32::MAX; // Never stagnate — run continuously
    }
    if config.stagnation_patience == u32::MAX {
        eprintln!("c Restarts: off (one continuous run)");
    } else {
        eprintln!("c Restarts: after {} stagnant checks of {} steps", config.stagnation_patience, config.stagnation_check_interval);
    }

    if let Some(what) = seeds.as_ref().and_then(|_| batch::unsupported(&params, &config)) {
        eprintln!("--seeds runs plain Euler only and cannot be combined with {what}");
        process::exit(1);
    }

    // Memory guard: estimate allocation before committing to solve.
    // Prevents OOM abort on huge structured instances (no output = silent crash).
    {
        let n = formula.num_vars as u64;
        let m = formula.num_clauses() as u64;
        let k = formula.max_clause_width() as u64;
        let is_euler_only = matches!(strategy, Strategy::Fixed(Method::Euler));

        // DmmState: v(N) + x_s(M) + x_l(M) + alpha_m(M) = N + 3M f64s
        // Derivatives: dv(N) + dx_s(M) + dx_l(M) + c_m(M) = N + 3M f64s
        // ScratchBuffers (non-Euler): tmp_state(N+3M) + 3×Derivatives(3×(N+3M)) = 4N+12M f64s
        // best_voltages: N f64s
        // Formula: one flat list, 20 bytes per literal and 8 per clause, plus
        // its list of clause runs (`Formula::heap_bytes`). Sized by the
        // literals present, not by the widest clause: one 888-literal clause
        // among millions of short ones used to inflate this estimate from
        // under 1 GB to 99 GB. The kernel's buffer for sums by variable is
        // used only below 32,768 literals (under 1 MB) and is not counted;
        // nor are its two bits per clause that mark blocks of clauses.
        // `block_bytes`: its blocks of eight clauses taken apart.
        let solver_floats = if is_euler_only {
            3 * n + 7 * m // DmmState + Derivs + best_voltages
        } else {
            7 * n + 19 * m // + ScratchBuffers
        };
        let batch_bytes = if seeds.is_some() { batch::bytes(&formula) } else { 0 };
        let solver_bytes = solver_floats * 8 + formula.block_bytes() as u64 + batch_bytes;
        let formula_bytes = formula.heap_bytes() as u64;
        let estimated_bytes = solver_bytes + formula_bytes;
        let estimated_mb = estimated_bytes / (1024 * 1024);

        eprintln!("c Memory estimate: ~{} MB (n={}, m={}, k={})", estimated_mb, n, m, k);
        let kernel = spinsat::kernel::Kernel::best();
        let reads = spinsat::kernel::Reads::best(kernel);
        let sums = match spinsat::kernel::Sums::best(kernel, reads, &params, &formula) {
            spinsat::kernel::Sums::ByClause => "by clause",
            spinsat::kernel::Sums::ByVariable => "by variable",
        };
        let reads = match (kernel, reads) {
            (spinsat::kernel::Kernel::Scalar | spinsat::kernel::Kernel::Neon, _) => "",
            (_, spinsat::kernel::Reads::Gather) => ", gathers",
            (_, spinsat::kernel::Reads::Loads) => ", plain loads",
        };
        eprintln!("c Kernel: {} (sums {}{})", kernel.name(), sums, reads);
        if config.fast_kernel {
            // Mirrors the conditions in `solver::run_attempt`.
            let usable = matches!(strategy, Strategy::Fixed(Method::Euler))
                && !config.enable_ser
                && !config.use_sparse_engine
                && spinsat::fast::FastEuler::supports(&params);
            match (usable, formula.fast_layout()) {
                (true, Some(lay)) => {
                    let (blocked, single) = lay.counts();
                    eprintln!(
                        "c Fast kernel: on, 32-bit, {} ({} clauses in blocks of 16, {:.0}% of lanes used, {} one at a time). Step counts differ from the default kernel",
                        match kernel {
                            spinsat::kernel::Kernel::Avx512 => "AVX-512",
                            spinsat::kernel::Kernel::Avx2 => "AVX2",
                            spinsat::kernel::Kernel::Scalar | spinsat::kernel::Kernel::Neon => {
                                "portable code (slow without AVX2 or AVX-512)"
                            }
                        },
                        blocked,
                        100.0 * lay.fill(),
                        single
                    );
                }
                _ => eprintln!("c Fast kernel: asked for, but only plain Euler without --ser, --sparse-engine or --activity-threshold can use it; the default kernel runs"),
            }
        }

        // Conservative limit: 28 GB (competition machines have 30 GB)
        let max_bytes: u64 = 28 * 1024 * 1024 * 1024;
        if estimated_bytes > max_bytes {
            eprintln!(
                "c Instance too large: estimated {} MB exceeds {} MB limit",
                estimated_mb,
                max_bytes / (1024 * 1024)
            );
            println!("s UNKNOWN");
            process::exit(0);
        }
    }

    if let Some(seeds) = seeds {
        run_seeds(&formula, &params, &config, &seeds);
        return;
    }

    // Solve
    match solve(&mut formula, &params, &config) {
        SolveResult::Sat(reduced_assignment) => {
            let full_assignment = if let Some(ref pp) = preprocess_result {
                pp.reconstruct_assignment(&reduced_assignment, original_num_vars)
            } else {
                reduced_assignment
            };
            println!("s SATISFIABLE");
            print_assignment(&full_assignment);
        }
        SolveResult::Unsat => {
            println!("s UNSATISFIABLE");
        }
        SolveResult::Unknown | _ => {
            println!("s UNKNOWN");
        }
    }
}

/// `--seeds`: run every seed and print one line for each, as it ends.
fn run_seeds(
    formula: &spinsat::formula::Formula,
    params: &Params,
    config: &SolverConfig,
    seeds: &[u64],
) {
    use std::io::Write;
    let start = std::time::Instant::now();
    let (mut solved, mut late, mut steps) = (0usize, 0usize, 0u64);
    let mut out = std::io::stdout().lock();
    // A closed pipe (`| head`) ends the program: nobody reads the rest.
    let mut print = |line: String| {
        if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
            process::exit(1);
        }
    };
    print("seed,status,steps,restarts,integration_time,peak_xl_max,final_dt,best_unsat".into());
    batch::solve_seeds(formula, params, config, seeds, |r| {
        let status = match (&r.solution, r.out_of_time) {
            (Some(_), _) => "SATISFIABLE",
            (None, true) => "TIMEOUT",
            (None, false) => "UNKNOWN",
        };
        solved += usize::from(r.solution.is_some());
        late += usize::from(r.out_of_time);
        steps += r.steps;
        print(format!(
            "{},{status},{},{},{:.6e},{:.6e},{:.6e},{}",
            r.seed, r.steps, r.restarts, r.integration_time, r.peak_xl_max, r.final_dt, r.best_unsat
        ));
    });
    let seconds = start.elapsed().as_secs_f64();
    eprintln!(
        "c Seeds: {solved} of {} solved, {late} cut off by the time limit, {steps} steps in {seconds:.3}s ({:.0} steps/s)",
        seeds.len(),
        steps as f64 / seconds.max(1e-9),
    );
}

/// MaxSAT mode: integrate to the time limit and print the best assignment in
/// the MaxSAT Evaluation's output format (`o` cost lines, `s` status, `v` bits).
#[allow(clippy::too_many_arguments)]
fn run_maxsat(
    path: &str,
    mut params: Params,
    zeta: Option<f64>,
    auto_zeta: bool,
    timeout: f64,
    seed: u64,
    soft_cap: Option<f64>,
    leak: f64,
    run_start: std::time::Instant,
) {
    use spinsat::maxsat::{parse_maxsat, solve_maxsat, MaxSatConfig};

    let instance = match parse_maxsat(path) {
        Ok(instance) => instance,
        Err(e) => {
            eprintln!("c Error parsing {}: {}", path, e);
            println!("s UNKNOWN");
            process::exit(1);
        }
    };
    let ratio = instance.clauses.len() as f64 / instance.num_vars.max(1) as f64;
    if auto_zeta {
        params = params.with_auto_zeta(ratio);
    }
    if let Some(z) = zeta {
        params.zeta = z;
    }
    eprintln!("c SpinSAT v{} — MaxSAT mode", env!("CARGO_PKG_VERSION"));
    eprintln!(
        "c Instance: {} variables, {} clauses ({} hard, ratio {:.2})",
        instance.num_vars,
        instance.clauses.len(),
        instance.num_hard(),
        ratio
    );
    eprintln!(
        "c Parameters: zeta={:.0e}, seed={}, soft cap={}, leak={}",
        params.zeta,
        seed,
        soft_cap.map_or("none".to_string(), |c| c.to_string()),
        leak
    );

    let config = MaxSatConfig {
        timeout_secs: timeout,
        time_already_used_secs: run_start.elapsed().as_secs_f64(),
        seed,
        soft_cap,
        leak,
        max_steps: None,
        print_progress: true,
    };
    let result = solve_maxsat(&instance, &params, &config);
    eprintln!(
        "c steps: {}, time to best: {:.3}s, hard clauses false: {}",
        result.steps, result.time_to_best, result.hard_false
    );
    if result.hard_false > 0 {
        println!("s UNKNOWN");
        return;
    }
    if result.soft_cost == 0 {
        println!("s OPTIMUM FOUND");
    } else {
        println!("s SATISFIABLE");
    }
    let bits: String = result
        .assignment
        .iter()
        .map(|&value| if value { '1' } else { '0' })
        .collect();
    println!("v {}", bits);
}

/// Print assignment in SAT competition format.
fn print_assignment(assignment: &[bool]) {
    let mut line = String::from("v ");
    for (i, &val) in assignment.iter().enumerate() {
        let var_num = (i + 1) as i32;
        let lit = if val { var_num } else { -var_num };

        let token = format!("{}", lit);
        if line.len() + token.len() + 2 > 4090 {
            line.push('0');
            println!("{}", line);
            line = String::from("v ");
        }
        line.push_str(&token);
        line.push(' ');
    }
    line.push('0');
    println!("{}", line);
}
