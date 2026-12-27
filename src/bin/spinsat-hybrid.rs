//! `spinsat-hybrid`: Kissat with a SpinSAT lane for random-like formulas.
//!
//! Usage: `spinsat-hybrid [options] <instance.cnf> [proof-file]`
//!
//! The router (`spinsat::route`) reads the formula once. A formula that is not
//! random-like is handed to Kissat by `exec`, so Kissat runs exactly as it would
//! alone (same process, same arguments, same proof). A random-like formula gets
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
//!
//! Options:
//!   --kissat <path>       Kissat binary (default: `kissat` next to this program)
//!   --spinsat <path>      SpinSAT binary (default: `spinsat` next to this program)
//!   --quantum-ms <n>      Time slice per turn (default 1000)
//!   --spinsat-share <f>   Fraction of each round given to SpinSAT (default 0.5)
//!   --spinsat-args <s>    Extra arguments for SpinSAT, space separated
//!   --kissat-args <s>     Extra arguments for Kissat, space separated
//!   -t <secs>             SpinSAT's own time limit (default 5000)
//!   --spinsat-cap <secs>  Stop SpinSAT after this much of its own CPU time, then Kissat
//!                         runs alone (default: no cap). Bounds the lane's cost on
//!                         unsatisfiable formulas.
//!   --route-only          Print the router's decision and exit

use std::env;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use spinsat::route::{model_satisfies, parse_model, route, Route};

struct Opts {
    kissat: PathBuf,
    spinsat: PathBuf,
    quantum: Duration,
    share: f64,
    spinsat_args: Vec<String>,
    kissat_args: Vec<String>,
    timeout: u64,
    cap: Option<Duration>,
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
        quantum: Duration::from_millis(1000),
        share: 0.5,
        spinsat_args: Vec::new(),
        kissat_args: Vec::new(),
        timeout: 5000,
        cap: None,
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
            "--quantum-ms" => {
                let ms: u64 = val(i)?.parse().map_err(|_| "bad --quantum-ms")?;
                o.quantum = Duration::from_millis(ms.max(10));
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
            "--route-only" => o.route_only = true,
            "-h" | "--help" => {
                return Err(
                    "usage: spinsat-hybrid [--kissat P] [--spinsat P] [--quantum-ms N] \
                     [--spinsat-share F] [--spinsat-cap SECS] [--spinsat-args S] [--kissat-args S] [-t SECS] \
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
    let mut c = Command::new(&o.kissat);
    c.args(&o.kissat_args).arg(&o.cnf);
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
    if !routed {
        let err = kissat_command(&o).exec();
        eprintln!("c hybrid: cannot exec kissat {}: {err}", o.kissat.display());
        std::process::exit(1);
    }
    let r = r.expect("routed implies parsed");
    std::process::exit(portfolio(&o, &r));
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
            (Some(c), Some(h))
        }
        Err(e) => {
            eprintln!("c hybrid: cannot start spinsat ({e}); kissat alone");
            (None, None)
        }
    };
    let spin_q = o.quantum.mul_f64(o.share * 2.0);
    let kiss_q = o.quantum.mul_f64((1.0 - o.share) * 2.0);
    let mut spinsat_turn = spin.is_some();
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
            (kiss_q, false)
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
