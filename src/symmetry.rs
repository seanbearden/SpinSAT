//! Symmetry breaking in front of Kissat for the Kissat + SpinSAT portfolio.
//!
//! Satsuma (satsuma-iter, the preprocessor of the SAT Competition 2026 winner)
//! reads the original formula, adds clauses that rule out mirror images of the
//! same case, and writes the first part of the proof (SR steps). Kissat then
//! solves Satsuma's formula and appends its own steps to that proof.
//!
//! This module runs Satsuma under a limit on CPU time and memory and says what
//! Kissat should read next. Anything unexpected (Satsuma missing, killed, out of
//! memory, no output) means "solve the original formula", never an error.

use std::fs::{self, File};
use std::io::{self, BufRead, Read, Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Satsuma's flags as its authors entered it in SAT Competition 2026.
const SATSUMA_FLAGS: [&str; 3] = ["--full-skip-limit", "100000000", "--add-reduced-as-unit"];

/// Bytes compared at each end of Satsuma's part of the proof.
const EDGE: u64 = 4096;

/// Resource limits for one Satsuma run.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub cpu_s: u64,
    pub mem_mb: u64,
}

impl Default for Limits {
    /// 300 s of CPU and three quarters of the machine's memory, at most 24 GB.
    fn default() -> Self {
        Limits {
            cpu_s: 300,
            mem_mb: (physical_mem_mb() / 4 * 3).clamp(1024, 24 * 1024),
        }
    }
}

fn physical_mem_mb() -> u64 {
    // SAFETY: sysconf has no preconditions; it returns -1 on error.
    let (pages, size) = unsafe {
        (
            libc::sysconf(libc::_SC_PHYS_PAGES),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    if pages <= 0 || size <= 0 {
        return 8 * 1024;
    }
    (pages as u64).saturating_mul(size as u64) >> 20
}

/// What Kissat should read next.
pub enum Outcome {
    /// Satsuma used symmetry: solve `formula`, append to the proof.
    Broken(Broken),
    /// Solve the original formula with an empty proof. Holds the reason.
    Original(String),
}

/// Satsuma's result.
pub struct Broken {
    /// Satsuma's formula. The file is deleted when this value is dropped.
    pub formula: Scratch,
    /// Fingerprint of Satsuma's part of the proof, when a proof was asked for.
    pub proof: Option<ProofPrefix>,
    /// Symmetry clauses added.
    pub added: u64,
}

/// A file that is deleted when the value is dropped.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Length and both ends of Satsuma's part of the proof.
///
/// Kissat has to append to the proof. A Kissat without that patch would overwrite
/// it, and a wrong certificate disqualifies a solver, so this is checked before
/// UNSATISFIABLE is printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofPrefix {
    len: u64,
    head: Vec<u8>,
    tail: Vec<u8>,
}

impl ProofPrefix {
    pub fn of(path: &Path) -> io::Result<Self> {
        let len = fs::metadata(path)?.len();
        Self::read(path, len)
    }

    fn read(path: &Path, len: u64) -> io::Result<Self> {
        let mut f = File::open(path)?;
        let n = len.min(EDGE) as usize;
        let (mut head, mut tail) = (vec![0; n], vec![0; n]);
        f.read_exact(&mut head)?;
        f.seek(SeekFrom::Start(len - n as u64))?;
        f.read_exact(&mut tail)?;
        Ok(ProofPrefix { len, head, tail })
    }

    /// Does the file still start with this prefix?
    pub fn still_in(&self, path: &Path) -> bool {
        Self::read(path, self.len).is_ok_and(|now| now == *self)
    }
}

/// Create the proof file or empty it. The patched Kissat appends, so a stale file must not survive.
pub fn empty_proof(proof: Option<&str>) -> io::Result<()> {
    proof.map_or(Ok(()), |p| File::create(p).map(drop))
}

/// Symmetry clauses Satsuma reports in its summary, or None when there is no summary.
fn symmetry_clauses(log: &str) -> Option<u64> {
    let mut total = None;
    for line in log.lines() {
        // "c symmetry_units      = 435         	(orbitopal_units = 435)"
        let Some(at) = line.find("symmetry_") else {
            continue;
        };
        let Some((_, value)) = line[at..].split_once('=') else {
            continue;
        };
        let digits: String = value
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(n) = digits.parse::<u64>() {
            total = Some(total.unwrap_or(0) + n);
        }
    }
    total
}

/// Where Satsuma writes its formula: next to the proof, else in the temporary directory.
fn scratch_path(proof: Option<&str>) -> PathBuf {
    let name = format!("symmetry-{}.cnf", std::process::id());
    match proof.map(Path::new).and_then(Path::parent) {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(name),
        Some(_) => PathBuf::from(name),
        None => std::env::temp_dir().join(name),
    }
}

/// Make a child die with this process, so that nothing keeps running after a kill.
pub fn die_with_parent(cmd: &mut Command) {
    #[cfg(target_os = "linux")]
    // SAFETY: prctl is async-signal-safe and touches only the child.
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = cmd;
}

/// Run Satsuma on `cnf`. With a proof path, its steps are left in that file when the
/// outcome is `Broken`; otherwise the file is empty.
pub fn break_symmetry(satsuma: &Path, cnf: &str, proof: Option<&str>, limits: Limits) -> Outcome {
    match run_satsuma(satsuma, cnf, proof, Scratch(scratch_path(proof)), limits) {
        Ok(b) if b.added > 0 => Outcome::Broken(b),
        other => {
            let why = match other {
                Ok(_) => "no symmetry to use".to_string(),
                Err(e) => e,
            };
            match empty_proof(proof) {
                Ok(()) => Outcome::Original(why),
                Err(e) => Outcome::Original(format!("{why}; cannot empty the proof: {e}")),
            }
        }
    }
}

fn run_satsuma(
    satsuma: &Path,
    cnf: &str,
    proof: Option<&str>,
    formula: Scratch,
    limits: Limits,
) -> Result<Broken, String> {
    let mut cmd = Command::new(satsuma);
    cmd.arg("fix").arg(cnf).args(SATSUMA_FLAGS);
    if let Some(p) = proof {
        cmd.args(["--bsr", "--proof-file", p]); // binary SR proof
    }
    cmd.arg("--out-file")
        .arg(formula.path())
        .stdin(Stdio::null());
    die_with_parent(&mut cmd);
    // SAFETY: setrlimit is async-signal-safe and touches only the child.
    unsafe {
        cmd.pre_exec(move || {
            let cpu = libc::rlimit {
                rlim_cur: limits.cpu_s as libc::rlim_t,
                rlim_max: limits.cpu_s as libc::rlim_t + 1,
            };
            let mem = libc::rlimit {
                rlim_cur: (limits.mem_mb << 20) as libc::rlim_t,
                rlim_max: (limits.mem_mb << 20) as libc::rlim_t,
            };
            // A limit that cannot be set is not a reason to give up on the run.
            libc::setrlimit(libc::RLIMIT_CPU, &cpu);
            libc::setrlimit(libc::RLIMIT_AS, &mem);
            Ok(())
        });
    }
    let out = cmd
        .output()
        .map_err(|e| format!("cannot start satsuma {}: {e}", satsuma.display()))?;
    if !out.status.success() {
        return Err(format!("satsuma stopped ({})", out.status));
    }
    // Satsuma prints its log on stderr.
    let log = String::from_utf8_lossy(&out.stderr);
    let added = symmetry_clauses(&log).ok_or("satsuma printed no summary")?;
    if fs::metadata(formula.path()).map_or(0, |m| m.len()) == 0 {
        return Err("satsuma wrote no formula".into());
    }
    let proof = proof
        .map(|p| ProofPrefix::of(Path::new(p)))
        .transpose()
        .map_err(|e| format!("satsuma wrote no proof: {e}"))?;
    Ok(Broken {
        formula,
        proof,
        added,
    })
}

/// Read a model from `v` lines and check it against a DIMACS formula, clause by clause.
///
/// Satsuma can drop the highest variables from its formula, so Kissat's model may not
/// name them. They are set to false here. Returns the full model (index 0 unused) when
/// every clause of `cnf` is satisfied.
pub fn checked_model<R: BufRead>(output: &str, cnf: R) -> io::Result<Option<Vec<bool>>> {
    let mut model = vec![false];
    for tok in output
        .lines()
        .filter_map(|l| l.strip_prefix('v'))
        .flat_map(str::split_whitespace)
    {
        let Ok(lit) = tok.parse::<i32>() else {
            return Ok(None);
        };
        let v = lit.unsigned_abs() as usize;
        if v >= model.len() {
            model.resize(v + 1, false);
        }
        model[v] = lit > 0;
    }
    let (mut satisfied, mut open) = (false, false);
    for line in cnf.lines() {
        let line = line?;
        let line = line.trim_start();
        if line.starts_with('p') {
            let vars = line.split_whitespace().nth(2).and_then(|n| n.parse().ok());
            let vars: usize = vars.ok_or_else(|| io::Error::other("bad header"))?;
            model.resize(model.len().max(vars + 1), false);
            continue;
        }
        if line.starts_with('c') {
            continue;
        }
        if line.starts_with('%') {
            break;
        }
        for tok in line.split_ascii_whitespace() {
            let lit: i32 = tok.parse().map_err(|_| io::Error::other("bad literal"))?;
            if lit != 0 {
                open = true;
                let v = lit.unsigned_abs() as usize;
                satisfied |= model.get(v).is_some_and(|&b| b == (lit > 0));
            } else if satisfied {
                (satisfied, open) = (false, false);
            } else {
                return Ok(None);
            }
        }
    }
    Ok((!open || satisfied).then_some(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "c wrote 0.00MB to a.sb\n\
        c dejavu_gens         = 0           \t(average_support = 0.00)\n\
        c symmetry_units      = 435         \t(orbitopal_units = 435)\n\
        c symmetry_binary     = 12          \t(amo_binary = 75255)\n\
        c symmetry_lex        = 0           \t(average_depth = 0.00)\n";

    #[test]
    fn summary_is_added_up() {
        assert_eq!(symmetry_clauses(LOG), Some(447));
        assert_eq!(symmetry_clauses("c symmetry_units = 0\n"), Some(0));
        assert_eq!(symmetry_clauses("c nothing here\n"), None);
    }

    #[test]
    fn model_is_checked_against_every_clause() {
        let cnf = "c x\np cnf 3 2\n1 -2 0\n2\n3 0\n";
        let ok = checked_model("s SATISFIABLE\nv 1 2 0\n", cnf.as_bytes()).unwrap();
        assert_eq!(ok, Some(vec![false, true, true, false])); // 3 was not named
        assert_eq!(checked_model("v -1 2 3 0\n", cnf.as_bytes()).unwrap(), None);
        assert_eq!(checked_model("v 1 x 0\n", cnf.as_bytes()).unwrap(), None);
        // The empty clause has no satisfying model.
        assert_eq!(
            checked_model("v 1 0\n", "p cnf 1 1\n0\n".as_bytes()).unwrap(),
            None
        );
    }

    #[test]
    fn overwritten_proof_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("proof.out");
        fs::write(&p, vec![7u8; 10_000]).unwrap();
        let prefix = ProofPrefix::of(&p).unwrap();
        assert!(prefix.still_in(&p));
        let mut longer = vec![7u8; 10_000];
        longer.extend([1, 2, 3]);
        fs::write(&p, &longer).unwrap();
        assert!(prefix.still_in(&p));
        fs::write(&p, [1, 2, 3]).unwrap();
        assert!(!prefix.still_in(&p));
        longer[9_999] = 0;
        fs::write(&p, &longer).unwrap();
        assert!(!prefix.still_in(&p));
    }

    #[test]
    fn missing_satsuma_means_original() {
        let dir = tempfile::tempdir().unwrap();
        let proof = dir.path().join("proof.out");
        fs::write(&proof, "stale").unwrap();
        let out = break_symmetry(
            Path::new("/nonexistent/satsuma"),
            "x.cnf",
            proof.to_str(),
            Limits::default(),
        );
        assert!(matches!(out, Outcome::Original(_)));
        assert_eq!(fs::read(&proof).unwrap(), b"");
    }
}
