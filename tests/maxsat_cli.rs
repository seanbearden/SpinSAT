use std::io::Write;
use std::process::{Command, Output};

use spinsat::maxsat::parse_maxsat_str;
use tempfile::NamedTempFile;

fn run(text: &str, args: &[&str]) -> Output {
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(text.as_bytes()).unwrap();
    Command::new(env!("CARGO_BIN_EXE_spinsat"))
        .args(args)
        .arg(file.path())
        .output()
        .unwrap()
}

fn lines(output: &Output, prefix: &str) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.starts_with(prefix))
        .map(|line| line[prefix.len()..].to_string())
        .collect()
}

/// x and not-x: one clause is always false.
const CONTRADICTION: &str = "p cnf 2 3\n1 0\n-1 0\n1 2 0\n";

#[test]
fn maxsat_mode_reports_the_best_cost_and_a_matching_assignment() {
    let output = run(CONTRADICTION, &["--maxsat", "-t", "1"]);
    assert!(output.status.success());
    assert_eq!(lines(&output, "s "), ["SATISFIABLE"]);
    let costs = lines(&output, "o ");
    assert_eq!(costs.last().map(String::as_str), Some("1"));
    // Costs only go down.
    let numbers: Vec<u64> = costs.iter().map(|c| c.parse().unwrap()).collect();
    assert!(numbers.windows(2).all(|pair| pair[1] < pair[0]));

    let bits = lines(&output, "v ");
    assert_eq!(bits.len(), 1);
    let assignment: Vec<bool> = bits[0].chars().map(|c| c == '1').collect();
    let instance = parse_maxsat_str(CONTRADICTION).unwrap();
    assert_eq!(instance.cost(&assignment), (0, 1));
}

#[test]
fn without_the_flag_the_sat_solver_is_unchanged() {
    let output = run(CONTRADICTION, &["-t", "1"]);
    assert!(lines(&output, "o ").is_empty());
    assert!(lines(&output, "v ").is_empty());
    let status = lines(&output, "s ");
    assert_eq!(status.len(), 1);
    assert_ne!(status[0], "SATISFIABLE");
}

#[test]
fn maxsat_mode_reads_wcnf_and_keeps_hard_clauses() {
    // 2022 format: x1 is forced, so the weight-5 clause is lost and x2 goes
    // with the weight-9 clause. Optimum 6.
    let text = "h 1 0\n5 -1 0\n1 2 0\n9 -2 0\n";
    for args in [
        vec!["--maxsat", "-t", "2"],
        vec!["--maxsat", "-t", "2", "--maxsat-leak", "0.1"],
        vec!["--maxsat", "-t", "2", "--maxsat-cap", "10"],
    ] {
        let output = run(text, &args);
        assert_eq!(lines(&output, "o ").last().map(String::as_str), Some("6"));
        assert_eq!(lines(&output, "v "), ["10"]);
    }
    // The same instance in the old format with a top weight.
    let old = "p wcnf 2 4 16\n16 1 0\n5 -1 0\n1 2 0\n9 -2 0\n";
    let output = run(old, &["--maxsat", "-t", "2"]);
    assert_eq!(lines(&output, "o ").last().map(String::as_str), Some("6"));
}

#[test]
fn a_satisfiable_formula_ends_at_cost_zero_before_the_time_limit() {
    let output = run("p cnf 3 3\n1 2 0\n-1 3 0\n-2 -3 0\n", &["--maxsat", "-t", "30"]);
    assert_eq!(lines(&output, "s "), ["OPTIMUM FOUND"]);
    assert_eq!(lines(&output, "o ").last().map(String::as_str), Some("0"));
}

#[test]
fn bad_maxsat_options_and_files_are_rejected() {
    assert!(!run(CONTRADICTION, &["--maxsat", "--maxsat-cap", "0.5"]).status.success());
    assert!(!run(CONTRADICTION, &["--maxsat", "--maxsat-leak", "-1"]).status.success());
    let output = run("p wcnf 1 1\nx 1 0\n", &["--maxsat"]);
    assert!(!output.status.success());
    assert_eq!(lines(&output, "s "), ["UNKNOWN"]);
}
