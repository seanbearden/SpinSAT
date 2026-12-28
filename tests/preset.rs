//! `--preset planted`: the settings that won on planted 3-SAT, as one option.
//! (`--no-preprocess` keeps the tiny formula from being solved before the dynamics start.)

use std::io::Write;
use std::process::{Command, Output};

use tempfile::NamedTempFile;

fn run(args: &[&str]) -> Output {
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(b"p cnf 3 3\n1 2 3 0\n-1 2 0\n-2 3 0\n")
        .unwrap();
    Command::new(env!("CARGO_BIN_EXE_spinsat"))
        .arg(file.path())
        .arg("--no-preprocess")
        .args(args)
        .output()
        .unwrap()
}

fn all_output(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn planted_preset_sets_zeta_restarts_and_finisher() {
    let o = run(&["--preset", "planted", "-t", "5"]);
    let out = all_output(&o);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("zeta=3e-3"), "{out}");
    assert!(out.contains("Restarts: off"), "{out}");
    assert!(out.contains("Finisher: PAWS"), "{out}");
    assert!(out.contains("s SATISFIABLE"), "{out}");
}

#[test]
fn a_later_option_overrides_the_preset() {
    let out = all_output(&run(&["--preset", "planted", "-z", "0.01", "-t", "5"]));
    assert!(out.contains("zeta=1e-2"), "{out}");
}

#[test]
fn an_unknown_preset_is_an_error() {
    let o = run(&["--preset", "fast", "-t", "5"]);
    assert!(!o.status.success());
    assert!(all_output(&o).contains("Invalid preset"));
}

#[test]
fn wide_preset_sets_zeta_rigidity_and_finisher_but_keeps_restarts() {
    let o = run(&["--preset", "wide", "-t", "5"]);
    let out = all_output(&o);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("zeta=1e0"), "{out}");
    assert!(!out.contains("Restarts: off"), "{out}");
    assert!(out.contains("Finisher: PAWS"), "{out}");
    assert!(out.contains("s SATISFIABLE"), "{out}");
}
