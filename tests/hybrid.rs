//! End-to-end checks of `spinsat-hybrid` with stand-in solvers (shell scripts),
//! so the routing and answer rules are tested without Kissat installed.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const HYBRID: &str = env!("CARGO_BIN_EXE_spinsat-hybrid");

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    p
}

/// A random-looking 3-SAT formula on 60 variables (degrees near Poisson).
fn random_cnf(dir: &Path) -> PathBuf {
    let (n, m) = (60usize, 258usize);
    let mut s: u64 = 0x2545f4914f6cdd1d;
    let mut out = format!("p cnf {n} {m}\n");
    for _ in 0..m {
        let mut vs = Vec::new();
        while vs.len() < 3 {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let v = (s % n as u64) as usize + 1;
            if !vs.contains(&v) {
                vs.push(v);
            }
        }
        for v in vs {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            out.push_str(&format!(
                "{}{v} ",
                if s.is_multiple_of(2) { "" } else { "-" }
            ));
        }
        out.push_str("0\n");
    }
    let p = dir.join("random.cnf");
    fs::write(&p, out).unwrap();
    p
}

fn run(args: &[&str]) -> (String, i32) {
    let o = Command::new(HYBRID).args(args).output().unwrap();
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        o.status.code().unwrap_or(-1),
    )
}

#[test]
fn structured_formula_goes_to_kissat_with_its_proof_path() {
    let d = tempfile::tempdir().unwrap();
    let cnf = d.path().join("s.cnf");
    fs::write(&cnf, "p cnf 3 3\n1 2 0\n-1 2 3 0\n-2 0\n").unwrap();
    // The stand-in Kissat echoes its arguments, so the test sees the proof path arrive.
    let kissat = script(
        d.path(),
        "kissat",
        "echo \"c args $*\"; echo 's UNSATISFIABLE'; exit 20",
    );
    let spinsat = script(d.path(), "spinsat", "echo 's SATISFIABLE'; exit 0");
    let (out, code) = run(&[
        "--kissat",
        kissat.to_str().unwrap(),
        "--spinsat",
        spinsat.to_str().unwrap(),
        cnf.to_str().unwrap(),
        "/tmp/proof.out",
    ]);
    assert_eq!(code, 20, "{out}");
    assert!(out.contains("-> kissat"), "{out}");
    assert!(out.contains("/tmp/proof.out"), "{out}");
    assert!(!out.contains("s SATISFIABLE"), "{out}");
}

#[test]
fn routed_formula_ignores_a_wrong_spinsat_model() {
    let d = tempfile::tempdir().unwrap();
    let cnf = random_cnf(d.path());
    // SpinSAT stand-in claims SAT with all variables false: fails the check for this formula.
    let all_false: String = (1..=60).map(|v| format!(" -{v}")).collect();
    let spinsat = script(
        d.path(),
        "spinsat",
        &format!("echo 's SATISFIABLE'; echo 'v{all_false} 0'; exit 0"),
    );
    let kissat = script(
        d.path(),
        "kissat",
        "sleep 1; echo 's UNSATISFIABLE'; exit 20",
    );
    let (out, code) = run(&[
        "--quantum-ms",
        "50",
        "--kissat",
        kissat.to_str().unwrap(),
        "--spinsat",
        spinsat.to_str().unwrap(),
        cnf.to_str().unwrap(),
    ]);
    assert!(out.contains("kissat+spinsat"), "{out}");
    assert!(out.contains("failed the check"), "{out}");
    assert!(out.contains("answer from kissat"), "{out}");
    assert_eq!(code, 20, "{out}");
}

#[test]
fn spinsat_never_answers_unsat() {
    let d = tempfile::tempdir().unwrap();
    let cnf = random_cnf(d.path());
    // A SpinSAT stand-in that (wrongly) says UNSAT must be ignored; Kissat answers.
    let spinsat = script(d.path(), "spinsat", "echo 's UNSATISFIABLE'; exit 20");
    let kissat = script(d.path(), "kissat", "sleep 1; echo 's UNKNOWN'; exit 0");
    let (out, code) = run(&[
        "--quantum-ms",
        "50",
        "--kissat",
        kissat.to_str().unwrap(),
        "--spinsat",
        spinsat.to_str().unwrap(),
        cnf.to_str().unwrap(),
    ]);
    assert!(out.contains("spinsat stopped without a model"), "{out}");
    assert!(out.contains("answer from kissat"), "{out}");
    assert!(!out.contains("s UNSATISFIABLE"), "{out}");
    assert_eq!(code, 0, "{out}");
}

#[test]
fn route_only_reports_without_running() {
    let d = tempfile::tempdir().unwrap();
    let cnf = random_cnf(d.path());
    let (out, code) = run(&["--route-only", cnf.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(out.contains("RandomLike"), "{out}");
}

#[test]
fn spinsat_cap_hands_the_core_to_kissat() {
    let d = tempfile::tempdir().unwrap();
    let cnf = random_cnf(d.path());
    let spinsat = script(d.path(), "spinsat", "sleep 30");
    let kissat = script(
        d.path(),
        "kissat",
        "sleep 1; echo 's UNSATISFIABLE'; exit 20",
    );
    let (out, code) = run(&[
        "--quantum-ms",
        "50",
        "--spinsat-cap",
        "0.1",
        "--kissat",
        kissat.to_str().unwrap(),
        "--spinsat",
        spinsat.to_str().unwrap(),
        cnf.to_str().unwrap(),
    ]);
    assert!(out.contains("spinsat used its cap"), "{out}");
    assert!(out.contains("answer from kissat"), "{out}");
    assert_eq!(code, 20, "{out}");
}
