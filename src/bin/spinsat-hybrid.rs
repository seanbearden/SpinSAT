//! `spinsat-hybrid`: Kissat with a SpinSAT lane for random-like formulas.
//!
//! Usage: `spinsat-hybrid [options] <instance.cnf> [proof-file]`
//!
//! The router (`spinsat::route`) reads the formula once. A formula that is not
//! random-like goes to Satsuma first, which looks for symmetry
//! (`spinsat::symmetry`). If it finds some, Kissat solves Satsuma's formula and
//! appends to its proof. If it finds none, or fails, the original formula is
//! handed to Kissat by `exec`, so Kissat runs exactly as it would alone (same
//! process, same arguments, same proof). A random-like formula gets
//! both solvers as two child processes that never run at the same time: one
//! runs for a quantum while the other is stopped with SIGSTOP, then they swap.
//! On one core that is a 50/50 split of CPU time.
//!
//! Answers:
//! - SAT from SpinSAT is printed only after its model is checked against the
//!   formula; a model that fails the check is ignored and Kissat continues alone.
//! - UNSAT only ever comes from Kissat, with Kissat's own proof file. SpinSAT's
//!   dynamics cannot show that a formula has no solution, and the lane never
//!   says so: if SpinSAT stops without a model, Kissat gets the whole core.
//! - After symmetry breaking, SAT is printed only after the model is checked
//!   against the original formula, and UNSAT only if the proof still starts
//!   with Satsuma's steps. Otherwise Kissat starts again on the original.
//!
//! Options:
//!   --kissat <path>       Kissat binary (default: `kissat` next to this program)
//!   --spinsat <path>      SpinSAT binary (default: `spinsat` next to this program)
//!   --satsuma <path>      Satsuma binary (default: `satsuma` next to this program)
//!   --satsuma-cpu <s>     CPU time limit for Satsuma in seconds (default 300, 0 = skip it)
//!   --satsuma-mem <mb>    Memory limit for Satsuma (default 3/4 of the machine, at most 24576)
//!   --quantum-ms <n>      Time slice per turn (default 1000)
//!   --spinsat-share <f>   Fraction of each round given to SpinSAT (default 0.5)
//!   --spinsat-delay <s>   Kissat runs alone for its first s seconds (default 0)
//!   --spinsat-args <s>    Extra arguments for SpinSAT, space separated
//!   --kissat-args <s>     Extra arguments for Kissat, space separated
//!   -t <secs>             SpinSAT's own time limit (default 5000)
//!   --spinsat-cap <secs>  Stop SpinSAT after this much of its own CPU time, then Kissat
//!                         runs alone (default: no cap). Bounds the lane's cost on
//!                         unsatisfiable formulas.
//!   --bp <path>           Belief-propagation + WalkSAT stage (tools/bp/bp5), run first on
//!                         routed 3-SAT formulas; off unless given
//!   --bp-cap <secs>       Time limit of that stage (default 10)
//!   --route-only          Print the router's decision and exit

use std::env;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use spinsat::route::{model_satisfies, parse_model, route, Route};
use spinsat::symmetry::{self, break_symmetry, checked_model, Broken, Limits, Outcome};

struct Opts {
    kissat: PathBuf,
    spinsat: PathBuf,
    satsuma: PathBuf,
    satsuma_limits: Limits,
    quantum: Duration,
    share: f64,
    delay: Duration,
    spinsat_args: Vec<String>,
    kissat_args: Vec<String>,
    timeout: u64,
    cap: Option<Duration>,
    bp: Option<PathBuf>,
    bp_cap: Duration,
    route_only: bool,
    cnf: String,
    proof: Option<String>,
}

fn sibling(name: &str) -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn parse_args() -> Result<Opts, String> {
    let mut o = Opts {
        kissat: sibling("kissat"),
        spinsat: sibling("spinsat"),
        satsuma: sibling("satsuma"),
        satsuma_limits: Limits::default(),
        quantum: Duration::from_millis(1000),
        share: 0.5,
        delay: Duration::ZERO,
        spinsat_args: Vec::new(),
        kissat_args: Vec::new(),
        timeout: 5000,
        cap: None,
        bp: None,
        bp_cap: Duration::from_secs(10),
        route_only: false,
        cnf: String::new(),
        proof: None,
    };
    let args: Vec<String> = env::args().skip(1).collect();
    let mut positional = Vec::new();
    let mut i = 0;
    let val = |i: usize| {
        args.get(i + 1)
            .cloned()
            .ok_or(format!("{} needs a value", args[i]))
    };
    while i < args.len() {
        match args[i].as_str() {
            "--kissat" => {
                o.kissat = PathBuf::from(val(i)?);
                i += 1;
            }
            "--spinsat" => {
                o.spinsat = PathBuf::from(val(i)?);
                i += 1;
            }
            "--satsuma" => {
                o.satsuma = PathBuf::from(val(i)?);
                i += 1;
            }
            "--satsuma-cpu" => {
                o.satsuma_limits.cpu_s = val(i)?.parse().map_err(|_| "bad --satsuma-cpu")?;
                i += 1;
            }
            "--satsuma-mem" => {
                o.satsuma_limits.mem_mb = val(i)?.parse().map_err(|_| "bad --satsuma-mem")?;
                i += 1;
            }
            "--quantum-ms" => {
                let ms: u64 = val(i)?.parse().map_err(|_| "bad --quantum-ms")?;
                o.quantum = Duration::from_millis(ms.max(10));
                i += 1;
            }
            "--spinsat-delay" => {
                let secs: f64 = val(i)?.parse().map_err(|_| "bad --spinsat-delay")?;
                o.delay = Duration::from_secs_f64(secs.max(0.0));
                i += 1;
            }
            "--spinsat-share" => {
                o.share = val(i)?.parse().map_err(|_| "bad --spinsat-share")?;
                if !(0.0..1.0).contains(&o.share) {
                    return Err("--spinsat-share must be in [0, 1)".into());
                }
                i += 1;
            }
            "--spinsat-args" => {
                o.spinsat_args = val(i)?.split_whitespace().map(String::from).collect();
                i += 1;
            }
            "--kissat-args" => {
                o.kissat_args = val(i)?.split_whitespace().map(String::from).collect();
                i += 1;
            }
            "-t" | "--timeout" => {
                o.timeout = val(i)?.parse().map_err(|_| "bad -t")?;
                i += 1;
            }
            "--spinsat-cap" => {
                let secs: f64 = val(i)?.parse().map_err(|_| "bad --spinsat-cap")?;
                o.cap = Some(Duration::from_secs_f64(secs.max(0.0)));
                i += 1;
            }
            "--bp" => {
                o.bp = Some(PathBuf::from(val(i)?));
                i += 1;
            }
            "--bp-cap" => {
                let secs: f64 = val(i)?.parse().map_err(|_| "bad --bp-cap")?;
                o.bp_cap = Duration::from_secs_f64(secs.max(0.0));
                i += 1;
            }
            "--route-only" => o.route_only = true,
            "-h" | "--help" => {
                return Err(
                    "usage: spinsat-hybrid [--kissat P] [--spinsat P] [--satsuma P] \
                     [--satsuma-cpu SECS] [--satsuma-mem MB] [--quantum-ms N] \
                     [--spinsat-share F] [--spinsat-delay SECS] [--spinsat-cap SECS] [--bp P] [--bp-cap SECS] \
                     [--spinsat-args S] [--kissat-args S] [-t SECS] \
                     [--route-only] <instance.cnf> [proof-file]"
                        .into(),
                )
            }
            s => positional.push(s.to_string()),
        }
        i += 1;
    }
    o.cnf = positional.first().cloned().ok_or("missing instance")?;
    o.proof = positional.get(1).cloned();
    Ok(o)
}

fn kissat_command(o: &Opts) -> Command {
    kissat_on(o, Path::new(&o.cnf))
}

fn kissat_on(o: &Opts, cnf: &Path) -> Command {
    let mut c = Command::new(&o.kissat);
    c.args(&o.kissat_args).arg(cnf);
    if let Some(p) = &o.proof {
        c.arg(p);
    }
    c
}

/// Open a plain-text CNF for the router. Compressed files are not routed (they go to Kissat,
/// which reads them itself). The magic bytes are peeked, not consumed, so pipes work too.
fn open_cnf(path: &str) -> std::io::Result<BufReader<File>> {
    let mut r = BufReader::with_capacity(1 << 20, File::open(path)?);
    let magic = r.fill_buf()?;
    let compressed = magic.starts_with(&[0x1f, 0x8b])
        || magic.starts_with(b"BZh")
        || magic.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]);
    if compressed {
        return Err(std::io::Error::other("compressed"));
    }
    Ok(r)
}

fn signal(child: &Child, sig: i32) {
    // SAFETY: kill(2) on a pid we own; errors (already exited) are ignored.
    unsafe {
        libc::kill(child.id() as libc::pid_t, sig);
    }
}

/// Collect a child's stdout on a thread so a full pipe never blocks it.
fn drain(child: &mut Child) -> thread::JoinHandle<String> {
    let mut out = child.stdout.take().expect("piped stdout");
    thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        s
    })
}

fn exit_code(st: &ExitStatus) -> i32 {
    st.code().unwrap_or(1)
}

fn main() {
    let o = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let start = Instant::now();
    let r: Option<Route> = open_cnf(&o.cnf).and_then(route).ok();
    let parse_s = start.elapsed().as_secs_f64();
    let routed = r.as_ref().is_some_and(Route::random_like);
    match &r {
        Some(r) => println!(
            "c hybrid: router {:?} (n={} m={} k={}) in {:.3} s -> {}",
            r.reason,
            r.num_vars,
            r.num_clauses,
            r.width,
            parse_s,
            if routed { "kissat+spinsat" } else { "kissat" }
        ),
        None => println!("c hybrid: router could not read the file -> kissat"),
    }
    let _ = std::io::stdout().flush();
    if o.route_only {
        return;
    }
    // The bundled Kissat appends to the proof, so an old file must not be left in place.
    if let Err(e) = symmetry::empty_proof(o.proof.as_deref()) {
        eprintln!("c hybrid: cannot create the proof file: {e}");
        std::process::exit(1);
    }
    if !routed {
        if o.satsuma_limits.cpu_s > 0 && r.is_some() {
            if let Some(code) = with_symmetry(&o) {
                std::process::exit(code);
            }
        }
        let err = kissat_command(&o).exec();
        eprintln!("c hybrid: cannot exec kissat {}: {err}", o.kissat.display());
        std::process::exit(1);
    }
    let r = r.expect("routed implies parsed");
    if let (Some(bp), 3) = (&o.bp, r.width) {
        if let Some(m) = bp_stage(bp, &o.cnf, &r, o.bp_cap) {
            println!("c hybrid: answer from belief propagation (model checked)");
            println!("s SATISFIABLE");
            print_model(&m);
            std::process::exit(10);
        }
    }
    std::process::exit(portfolio(&o, &r));
}

/// Satsuma, then Kissat on Satsuma's formula. Returns the exit code, or None when Kissat
/// should solve the original formula (the proof file is then empty).
fn with_symmetry(o: &Opts) -> Option<i32> {
    let start = Instant::now();
    let outcome = break_symmetry(&o.satsuma, &o.cnf, o.proof.as_deref(), o.satsuma_limits);
    let secs = start.elapsed().as_secs_f64();
    let result = match outcome {
        Outcome::Original(why) => Err(why),
        Outcome::Broken(b) => {
            println!(
                "c hybrid: satsuma added {} symmetry clauses in {secs:.3} s -> kissat on its formula",
                b.added
            );
            let _ = std::io::stdout().flush();
            solve_broken(o, b)
        }
    };
    match result {
        Ok(code) => Some(code),
        Err(why) => {
            println!("c hybrid: {why} ({secs:.3} s of symmetry search) -> kissat");
            let _ = std::io::stdout().flush();
            None
        }
    }
}

/// Kissat on Satsuma's formula. The answer is printed only after it is checked; an `Err`
/// says why it was not, with the proof emptied again.
fn solve_broken(o: &Opts, b: Broken) -> Result<i32, String> {
    let mut cmd = kissat_on(o, b.formula.path());
    cmd.stderr(Stdio::inherit());
    symmetry::die_with_parent(&mut cmd);
    let answer = cmd
        .output()
        .map_err(|e| format!("cannot start kissat: {e}"))
        .and_then(|run| {
            let out = String::from_utf8_lossy(&run.stdout).into_owned();
            match run.status.code() {
                Some(10) => {
                    let model = File::open(&o.cnf)
                        .and_then(|f| checked_model(&out, BufReader::with_capacity(1 << 20, f)))
                        .map_err(|e| format!("cannot check the model: {e}"))?
                        .ok_or("model does not satisfy the original formula; ignored")?;
                    println!("c hybrid: answer from satsuma+kissat (model checked)");
                    println!("s SATISFIABLE");
                    print_model(&model);
                    Ok(10)
                }
                Some(20) => {
                    let kept = match (&b.proof, &o.proof) {
                        (Some(prefix), Some(path)) => prefix.still_in(Path::new(path)),
                        _ => true,
                    };
                    if !kept {
                        return Err("kissat overwrote satsuma's part of the proof; ignored".into());
                    }
                    print!("c hybrid: answer from satsuma+kissat\n{out}");
                    let _ = std::io::stdout().flush();
                    Ok(20)
                }
                _ => Err(format!(
                    "kissat stopped on satsuma's formula ({})",
                    run.status
                )),
            }
        });
    if answer.is_err() {
        symmetry::empty_proof(o.proof.as_deref())
            .map_err(|e| format!("cannot empty the proof: {e}"))?;
    }
    answer
}

/// Belief propagation with expectation-maximised clause weights, rounded and finished by
/// WalkSAT (tools/bp/bp5.cpp, "em" mode, which reads only the formula). Runs at most `cap`;
/// returns a model only if it satisfies every clause. Never claims UNSAT.
fn bp_stage(bp: &PathBuf, cnf: &str, r: &Route, cap: Duration) -> Option<Vec<bool>> {
    let dump = env::temp_dir().join(format!("spinsat-hybrid-bp-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&dump);
    let mut child = Command::new(bp)
        .args([&format!("file:{cnf}"), "em", "0", "0", "1"])
        .env("DUMP", &dump)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() >= cap => {
                let _ = child.kill();
                let _ = child.wait();
                println!(
                    "c hybrid: belief propagation used its {:.1} s; moving on",
                    cap.as_secs_f64()
                );
                let _ = std::fs::remove_file(&dump);
                return None;
            }
            Ok(None) => thread::sleep(Duration::from_millis(2)),
            Err(_) => return None,
        }
    }
    let text = std::fs::read_to_string(&dump).ok();
    let _ = std::fs::remove_file(&dump);
    // DUMP line: "<family> lit lit ... lit" (one literal per variable).
    let mut model = vec![false; r.num_vars + 1];
    let lits = text?
        .split_whitespace()
        .skip(1)
        .map(str::parse::<i64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if lits.len() != r.num_vars {
        return None;
    }
    for l in lits {
        let v = l.unsigned_abs() as usize;
        if v == 0 || v > r.num_vars {
            return None;
        }
        model[v] = l > 0;
    }
    if model_satisfies(&r.clauses, r.width, &model) {
        Some(model)
    } else {
        println!("c hybrid: belief propagation model failed the check; ignored");
        None
    }
}

/// Run both solvers in turns. Returns the exit code to use.
fn portfolio(o: &Opts, r: &Route) -> i32 {
    let mut kissat = match kissat_command(o).stdout(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("c hybrid: cannot start kissat {}: {e}", o.kissat.display());
            return 1;
        }
    };
    let k_out = drain(&mut kissat);
    signal(&kissat, libc::SIGSTOP);

    let spinsat = Command::new(&o.spinsat)
        .args(["-t", &o.timeout.to_string()])
        .args(&o.spinsat_args)
        .arg(&o.cnf)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let (mut spin, s_out) = match spinsat {
        Ok(mut c) => {
            let h = drain(&mut c);
            if !o.delay.is_zero() {
                signal(&c, libc::SIGSTOP);
            }
            (Some(c), Some(h))
        }
        Err(e) => {
            eprintln!("c hybrid: cannot start spinsat ({e}); kissat alone");
            (None, None)
        }
    };
    let spin_q = o.quantum.mul_f64(o.share * 2.0);
    let kiss_q = o.quantum.mul_f64((1.0 - o.share) * 2.0);
    // With a delay, Kissat's first turn lasts the whole delay, so formulas it solves
    // quickly (most unsatisfiable ones) never pay for the SpinSAT lane.
    let mut spinsat_turn = spin.is_some() && o.delay.is_zero();
    let mut first_kissat_turn = !o.delay.is_zero();
    let mut s_out = s_out;
    let poll = Duration::from_millis(5);
    let mut spin_used = Duration::ZERO;

    loop {
        // Start this turn's solver; the other one is stopped.
        let (turn_len, running_spin) = if spinsat_turn {
            signal(spin.as_ref().unwrap(), libc::SIGCONT);
            (spin_q, true)
        } else {
            signal(&kissat, libc::SIGCONT);
            let len = if first_kissat_turn {
                o.delay.max(kiss_q)
            } else {
                kiss_q
            };
            first_kissat_turn = false;
            (len, false)
        };
        let turn_start = Instant::now();
        while spin.is_none() || turn_start.elapsed() < turn_len {
            if let Ok(Some(st)) = kissat.try_wait() {
                if let Some(s) = spin.as_mut() {
                    signal(s, libc::SIGKILL);
                    signal(s, libc::SIGCONT);
                    let _ = s.wait();
                }
                let out = k_out.join().unwrap_or_default();
                print!("c hybrid: answer from kissat\n{out}");
                let _ = std::io::stdout().flush();
                return exit_code(&st);
            }
            if let Some(s) = spin.as_mut() {
                if let Ok(Some(_)) = s.try_wait() {
                    let out = s_out.take().unwrap().join().unwrap_or_default();
                    spin = None;
                    let sat = out.lines().any(|l| l.trim() == "s SATISFIABLE");
                    let model = if sat {
                        parse_model(&out, r.num_vars)
                    } else {
                        None
                    };
                    if let Some(m) = model.filter(|m| model_satisfies(&r.clauses, r.width, m)) {
                        signal(&kissat, libc::SIGKILL);
                        signal(&kissat, libc::SIGCONT);
                        let _ = kissat.wait();
                        println!("c hybrid: answer from spinsat (model checked)");
                        println!("s SATISFIABLE");
                        print_model(&m);
                        return 10;
                    }
                    if sat {
                        println!("c hybrid: spinsat model failed the check; ignored");
                    } else {
                        println!("c hybrid: spinsat stopped without a model; kissat alone");
                    }
                    signal(&kissat, libc::SIGCONT);
                    spinsat_turn = false;
                    continue;
                }
            }
            thread::sleep(poll);
        }
        // Turn over: stop the solver that ran, hand over.
        if running_spin {
            if let Some(s) = spin.as_mut() {
                signal(s, libc::SIGSTOP);
                spin_used += turn_start.elapsed();
                if o.cap.is_some_and(|c| spin_used >= c) {
                    println!("c hybrid: spinsat used its cap; kissat alone");
                    signal(s, libc::SIGKILL);
                    signal(s, libc::SIGCONT);
                    let _ = s.wait();
                    spin = None;
                    s_out = None;
                }
            }
        } else {
            signal(&kissat, libc::SIGSTOP);
        }
        spinsat_turn = !spinsat_turn && spin.is_some();
    }
}

fn print_model(m: &[bool]) {
    let mut line = String::from("v");
    let mut out = String::new();
    for (v, &b) in m.iter().enumerate().skip(1) {
        let lit = if b { v as i64 } else { -(v as i64) };
        let tok = format!(" {lit}");
        if line.len() + tok.len() > 78 {
            out.push_str(&line);
            out.push('\n');
            line = String::from("v");
        }
        line.push_str(&tok);
    }
    line.push_str(" 0");
    out.push_str(&line);
    out.push('\n');
    print!("{out}");
    let _ = std::io::stdout().flush();
}
