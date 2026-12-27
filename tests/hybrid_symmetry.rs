//! The symmetry stage of `spinsat-hybrid`, with small shell scripts in place of Satsuma and Kissat.
//! What matters here is what the program does when one of them misbehaves.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

/// Mixed clause widths, so the router does not pick it. Satisfied by 1, 2 true and 3 false.
const CNF: &str = "p cnf 3 3\n1 2 0\n1 -3 2 0\n-3 0\n";

/// Satsuma: writes "SR" as the proof and the unit clause 1 as the formula.
const SATSUMA: &str = r#"
while [ $# -gt 0 ]; do
  case $1 in --proof-file) printf SR > "$2" ;; --out-file) printf 'p cnf 1 1\n1 0\n' > "$2" ;; esac
  shift
done
echo "c symmetry_units = 3 (x)" >&2; echo "c symmetry_binary = 0" >&2
"#;

struct Run {
    dir: tempfile::TempDir,
}

impl Run {
    fn new(satsuma: &str, kissat: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("f.cnf"), CNF).unwrap();
        fs::write(dir.path().join("proof.out"), "stale").unwrap();
        for (name, body) in [("satsuma", satsuma), ("kissat", kissat)] {
            let p = dir.path().join(name);
            fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        Run { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn go(&self, extra: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_spinsat-hybrid"))
            .args(extra)
            .arg("--satsuma")
            .arg(self.path("satsuma"))
            .arg("--kissat")
            .arg(self.path("kissat"))
            .arg(self.path("f.cnf"))
            .arg(self.path("proof.out"))
            .output()
            .unwrap()
    }

    fn proof(&self) -> String {
        fs::read_to_string(self.path("proof.out")).unwrap()
    }

    /// Satsuma's formula must not be left behind.
    fn assert_clean(&self) {
        let left: Vec<_> = fs::read_dir(self.dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with("symmetry-"))
            .collect();
        assert!(left.is_empty(), "left behind: {left:?}");
    }
}

fn text(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// Kissat that answers `broken` on Satsuma's formula and UNSAT, with its own proof, on the original.
fn kissat(broken: &str) -> String {
    format!(
        "if [ \"${{1##*/}}\" != f.cnf ]; then\n{broken}\nfi\n\
         printf ORIG >> \"$2\"; echo 's UNSATISFIABLE'; exit 20\n"
    )
}

#[test]
fn unsat_keeps_satsumas_steps_in_front() {
    let k =
        kissat("grep -q '^1 0$' $1 || exit 9; printf K >> \"$2\"; echo 's UNSATISFIABLE'; exit 20");
    let r = Run::new(SATSUMA, &k);
    let o = r.go(&[]);
    assert_eq!(o.status.code(), Some(20), "{}", text(&o));
    assert_eq!(text(&o).matches("s UNSATISFIABLE").count(), 1);
    assert_eq!(r.proof(), "SRK");
    r.assert_clean();
}

#[test]
fn sat_model_is_completed_and_checked() {
    let r = Run::new(
        SATSUMA,
        &kissat("echo 's SATISFIABLE'; echo 'v 1 0'; exit 10"),
    );
    let o = r.go(&[]);
    assert_eq!(o.status.code(), Some(10), "{}", text(&o));
    assert!(text(&o).contains("v 1 -2 -3 0"), "{}", text(&o));
    r.assert_clean();
}

/// Every failure ends in the same place: Kissat on the original formula with a fresh proof.
fn assert_falls_back(satsuma: &str, broken: &str, extra: &[&str]) {
    let r = Run::new(satsuma, &kissat(broken));
    let o = r.go(extra);
    assert_eq!(o.status.code(), Some(20), "{}", text(&o));
    assert_eq!(text(&o).matches("\ns ").count(), 1, "{}", text(&o));
    assert_eq!(r.proof(), "ORIG");
    r.assert_clean();
}

#[test]
fn wrong_model_falls_back() {
    let wrong = "echo 's SATISFIABLE'; echo 'v -1 0'; exit 10";
    assert_falls_back(SATSUMA, wrong, &[]);
}

#[test]
fn overwritten_proof_falls_back() {
    let overwrite = "printf KISSAT > \"$2\"; echo 's UNSATISFIABLE'; exit 20";
    assert_falls_back(SATSUMA, overwrite, &[]);
}

#[test]
fn kissat_crash_falls_back() {
    assert_falls_back(SATSUMA, "kill -SEGV $$", &[]);
}

#[test]
fn satsuma_crash_falls_back() {
    assert_falls_back(&format!("{SATSUMA}\nkill -ABRT $$\n"), "exit 9", &[]);
}

#[test]
fn satsuma_over_its_time_limit_falls_back() {
    let endless = format!("{SATSUMA}\nwhile :; do :; done\n");
    assert_falls_back(&endless, "exit 9", &["--satsuma-cpu", "1"]);
}

#[test]
fn satsuma_without_a_summary_falls_back() {
    assert_falls_back(&SATSUMA.replace("symmetry_", "x_"), "exit 9", &[]);
}

#[test]
fn no_symmetry_means_the_original_formula() {
    let none = SATSUMA.replace("= 3", "= 0");
    assert_falls_back(&none, "exit 9", &[]);
}

#[test]
fn symmetry_search_can_be_switched_off() {
    assert_falls_back("exit 9", "exit 9", &["--satsuma-cpu", "0"]);
}
