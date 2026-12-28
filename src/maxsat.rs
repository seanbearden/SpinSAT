//! MaxSAT mode (`--maxsat`): the same equations of motion, run as an anytime
//! optimizer.
//!
//! On a formula that cannot be satisfied the SAT solver never stops, but its
//! trajectory still passes through assignments that leave few clauses false.
//! This mode integrates the dynamics for the whole time limit, counts the cost
//! of the thresholded voltages at every step, and keeps the best assignment.
//!
//! Three things differ from the SAT path, all of them off unless `--maxsat` is
//! given:
//!
//! * **Input.** Plain `p cnf` (every clause soft, weight 1), the pre-2022
//!   `p wcnf` format and the 2022 format (`h` lines are hard clauses).
//! * **No preprocessing.** The SAT pipeline keeps satisfiability, not the
//!   number of false clauses, so none of it runs.
//! * **Bounded long-term memory on soft clauses.** With no satisfying
//!   assignment `x_l` grows on every clause for ever. The rigidity term grows
//!   with it, the adaptive step falls to its floor, and old history outweighs
//!   new. Two optional limits keep the memory responsive: a cap
//!   (`--maxsat-cap`), and a leak `ẋ_l = α(C − δ) − λ(x_l − 1)`
//!   (`--maxsat-leak`), which settles at `1 + α(C − δ)/λ`. Hard clauses keep
//!   the SAT solver's unbounded memory, so they win in the long run.
//!
//! A clause's weight multiplies its pull on the voltages (soft weights are
//! divided by their mean first). docs/maxsat.md has the measurements: in that
//! test neither limit helped, and the mode did not compete with a local-search
//! MaxSAT solver at equal time. It is kept as a measuring tool.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use crate::dmm::Params;

/// A MaxSAT instance: hard clauses must hold, each false soft clause costs its weight.
#[derive(Debug, Clone, PartialEq)]
pub struct MaxSatInstance {
    pub num_vars: usize,
    /// Clauses as 1-based signed literals.
    pub clauses: Vec<Vec<i32>>,
    /// Weight of each clause; meaningless for hard clauses.
    pub weights: Vec<u64>,
    pub hard: Vec<bool>,
}

impl MaxSatInstance {
    pub fn num_hard(&self) -> usize {
        self.hard.iter().filter(|&&h| h).count()
    }

    /// (false hard clauses, total weight of false soft clauses) under `assignment`.
    pub fn cost(&self, assignment: &[bool]) -> (usize, u64) {
        let mut hard_false = 0usize;
        let mut soft_cost = 0u64;
        for (m, clause) in self.clauses.iter().enumerate() {
            let satisfied = clause.iter().any(|&lit| {
                let value = assignment[lit.unsigned_abs() as usize - 1];
                (lit > 0) == value
            });
            if !satisfied {
                if self.hard[m] {
                    hard_false += 1;
                } else {
                    soft_cost += self.weights[m];
                }
            }
        }
        (hard_false, soft_cost)
    }
}

/// Parse a MaxSAT file: `p cnf`, `p wcnf` (old format, optional top weight) or
/// the 2022 format without a header.
pub fn parse_maxsat<P: AsRef<Path>>(path: P) -> Result<MaxSatInstance, String> {
    let content = fs::read_to_string(path).map_err(|e| format!("Failed to read file: {}", e))?;
    parse_maxsat_str(&content)
}

#[derive(PartialEq)]
enum Format {
    Cnf,
    OldWcnf,
    NewWcnf,
}

pub fn parse_maxsat_str(content: &str) -> Result<MaxSatInstance, String> {
    let mut format = Format::NewWcnf;
    let mut header_vars = 0usize;
    let mut top: Option<u64> = None;
    let mut max_var = 0usize;
    let mut clauses: Vec<Vec<i32>> = Vec::new();
    let mut weights: Vec<u64> = Vec::new();
    let mut hard: Vec<bool> = Vec::new();

    for (index, line) in content.lines().enumerate() {
        let line_no = index + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('c') {
            continue;
        }
        if line == "%" {
            break;
        }
        let mut tokens = line.split_whitespace();
        if line.starts_with('p') {
            tokens.next();
            match tokens.next() {
                Some("cnf") => format = Format::Cnf,
                Some("wcnf") => format = Format::OldWcnf,
                _ => return Err(format!("Unknown header on line {line_no}")),
            }
            header_vars = tokens
                .next()
                .and_then(|t| t.parse().ok())
                .ok_or_else(|| format!("Invalid variable count on line {line_no}"))?;
            tokens.next(); // clause count: not relied on
            top = tokens.next().and_then(|t| t.parse().ok());
            continue;
        }

        let (is_hard, weight) = match format {
            Format::Cnf => (false, 1),
            Format::OldWcnf => {
                let w: u64 = tokens
                    .next()
                    .and_then(|t| t.parse().ok())
                    .ok_or_else(|| format!("Invalid weight on line {line_no}"))?;
                (top.is_some_and(|t| w >= t), w)
            }
            Format::NewWcnf => {
                let first = tokens.next().unwrap_or("");
                if first == "h" {
                    (true, 0)
                } else {
                    let w: u64 = first
                        .parse()
                        .map_err(|_| format!("Invalid weight '{first}' on line {line_no}"))?;
                    (false, w)
                }
            }
        };

        let mut clause = Vec::new();
        for token in tokens {
            let lit: i32 = token
                .parse()
                .map_err(|_| format!("Invalid literal '{token}' on line {line_no}"))?;
            if lit == 0 {
                break;
            }
            max_var = max_var.max(lit.unsigned_abs() as usize);
            clause.push(lit);
        }
        clauses.push(clause);
        weights.push(weight);
        hard.push(is_hard);
    }

    if format != Format::NewWcnf && max_var > header_vars {
        return Err(format!(
            "Literal uses variable {max_var} but the header declares {header_vars}"
        ));
    }
    if header_vars > i32::MAX as usize {
        return Err(format!("Variable count {header_vars} is too large"));
    }
    Ok(MaxSatInstance {
        num_vars: header_vars.max(max_var),
        clauses,
        weights,
        hard,
    })
}

/// Settings of a MaxSAT run.
#[derive(Debug, Clone)]
pub struct MaxSatConfig {
    pub timeout_secs: f64,
    /// Seconds of the limit already used (parsing).
    pub time_already_used_secs: f64,
    pub seed: u64,
    /// Upper bound on `x_l` of soft clauses. `None`: the SAT solver's bound, 10⁴·M.
    pub soft_cap: Option<f64>,
    /// Leak rate λ of the soft clauses' long-term memory. 0: none.
    pub leak: f64,
    /// Stop after this many steps (tests); `None`: run to the time limit.
    pub max_steps: Option<u64>,
    /// Print an `o <cost>` line for every improvement.
    pub print_progress: bool,
}

impl Default for MaxSatConfig {
    fn default() -> Self {
        MaxSatConfig {
            timeout_secs: 300.0,
            time_already_used_secs: 0.0,
            seed: 42,
            soft_cap: None,
            leak: 0.0,
            max_steps: None,
            print_progress: false,
        }
    }
}

/// What a MaxSAT run found.
#[derive(Debug, Clone)]
pub struct MaxSatResult {
    /// Best assignment seen: fewest false hard clauses, then lowest soft cost.
    pub assignment: Vec<bool>,
    pub hard_false: usize,
    pub soft_cost: u64,
    pub steps: u64,
    /// Seconds from program start to the best assignment.
    pub time_to_best: f64,
}

struct Clause {
    lits: Vec<(u32, f64)>,
    /// Pull on the voltages: 1 for hard clauses, weight / mean weight for soft.
    pull: f64,
    cap: f64,
    leak: f64,
    hard: bool,
    weight: u64,
}

fn random_voltages(n: usize, seed: u64) -> Vec<f64> {
    // Same generator as `DmmState::random_voltages`.
    let mut s = seed;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            1.0 - 2.0 * (s as f64) / (u64::MAX as f64)
        })
        .collect()
}

/// Integrate the dynamics until the time limit and return the best assignment.
pub fn solve_maxsat(
    instance: &MaxSatInstance,
    params: &Params,
    config: &MaxSatConfig,
) -> MaxSatResult {
    let run_start = Instant::now();
    let elapsed = |t: &Instant| t.elapsed().as_secs_f64() + config.time_already_used_secs;
    let n = instance.num_vars;

    let soft_weights: Vec<u64> = (0..instance.clauses.len())
        .filter(|&m| !instance.hard[m] && !instance.clauses[m].is_empty())
        .map(|m| instance.weights[m])
        .collect();
    let mean_weight = if soft_weights.is_empty() {
        1.0
    } else {
        soft_weights.iter().map(|&w| w as f64).sum::<f64>() / soft_weights.len() as f64
    }
    .max(f64::MIN_POSITIVE);

    // Empty clauses are false under every assignment: they add a constant.
    let clauses: Vec<Clause> = (0..instance.clauses.len())
        .filter(|&m| !instance.clauses[m].is_empty())
        .map(|m| Clause {
            lits: instance.clauses[m]
                .iter()
                .map(|&lit| (lit.unsigned_abs() - 1, if lit > 0 { 1.0 } else { -1.0 }))
                .collect(),
            pull: if instance.hard[m] {
                1.0
            } else {
                instance.weights[m] as f64 / mean_weight
            },
            cap: 0.0,
            leak: if instance.hard[m] { 0.0 } else { config.leak },
            hard: instance.hard[m],
            weight: instance.weights[m],
        })
        .collect();
    let m_count = clauses.len();
    let max_xl = 1e4 * m_count as f64;
    let clauses: Vec<Clause> = clauses
        .into_iter()
        .map(|mut c| {
            c.cap = match (c.hard, config.soft_cap) {
                (false, Some(cap)) => cap.clamp(1.0, max_xl.max(1.0)),
                _ => max_xl.max(1.0),
            };
            c
        })
        .collect();
    let (empty_hard, empty_soft) = (0..instance.clauses.len())
        .filter(|&m| instance.clauses[m].is_empty())
        .fold((0usize, 0u64), |(h, s), m| {
            if instance.hard[m] {
                (h + 1, s)
            } else {
                (h, s + instance.weights[m])
            }
        });

    let mut v = random_voltages(n, config.seed);
    let mut x_l = vec![1.0f64; m_count];
    let mut alpha = vec![params.alpha_initial; m_count];
    let mut x_s: Vec<f64> = clauses
        .iter()
        .map(|c| {
            0.5 * c
                .lits
                .iter()
                .map(|&(var, q)| 1.0 - q * v[var as usize])
                .fold(2.0, f64::min)
        })
        .collect();
    let mut dv = vec![0.0f64; n];
    let mut c_m = vec![0.0f64; m_count];

    let mut best = MaxSatResult {
        assignment: v.iter().map(|&x| x > 0.0).collect(),
        hard_false: usize::MAX,
        soft_cost: u64::MAX,
        steps: 0,
        time_to_best: 0.0,
    };

    let total_literals: usize = clauses.iter().map(|c| c.lits.len()).sum();
    let clock_interval = (2_000_000 / total_literals.max(1) as u64).max(1);
    let mut step: u64 = 0;
    let mut t = 0.0f64;
    let mut last_alpha_adjust = 0.0f64;
    let stdout = std::io::stdout();

    loop {
        // Right-hand side at the current state, and the cost of sign(v).
        dv.iter_mut().for_each(|d| *d = 0.0);
        let mut hard_false = empty_hard;
        let mut soft_cost = empty_soft;
        for (m, clause) in clauses.iter().enumerate() {
            let mut min_val = 1.0;
            let mut min_idx = 0;
            let mut second = 1.0;
            for (i, &(var, q)) in clause.lits.iter().enumerate() {
                let l = 0.5 * (1.0 - q * v[var as usize]);
                if l < min_val {
                    second = min_val;
                    min_val = l;
                    min_idx = i;
                } else if l < second {
                    second = l;
                }
            }
            c_m[m] = min_val;
            if min_val >= 0.5 {
                if clause.hard {
                    hard_false += 1;
                } else {
                    soft_cost += clause.weight;
                }
            }
            let xl = x_l[m];
            let xs = x_s[m];
            let gradient = clause.pull * xl * xs;
            for (i, &(var, q)) in clause.lits.iter().enumerate() {
                let others = if i == min_idx { second } else { min_val };
                dv[var as usize] += gradient * q * others;
            }
            let (var, q) = clause.lits[min_idx];
            let c_factor = if params.rigidity_linear { 1.0 } else { min_val };
            dv[var as usize] += clause.pull
                * (1.0 + params.zeta * xl)
                * c_factor
                * (1.0 - xs)
                * 0.5
                * (q - v[var as usize]);
        }

        if (hard_false, soft_cost) < (best.hard_false, best.soft_cost) {
            // A voltage of exactly 0 reads as false here and as "not yet
            // satisfied" in C_m, so recount before trusting the number.
            let assignment: Vec<bool> = v.iter().map(|&x| x > 0.0).collect();
            let exact = instance.cost(&assignment);
            if exact < (best.hard_false, best.soft_cost) {
                best.assignment = assignment;
                best.hard_false = exact.0;
                best.soft_cost = exact.1;
                best.time_to_best = elapsed(&run_start);
                if config.print_progress && exact.0 == 0 {
                    let mut out = stdout.lock();
                    let _ = writeln!(out, "o {}", exact.1);
                    let _ = out.flush();
                    eprintln!(
                        "c best {} at {:.3}s, step {}",
                        exact.1, best.time_to_best, step
                    );
                }
            }
        }
        if best.hard_false == 0 && best.soft_cost == 0 {
            break;
        }

        // Forward Euler with the SAT solver's step rule.
        let max_dv = dv.iter().fold(0.0f64, |a, &d| a.max(d.abs()));
        let dt = if max_dv > 0.0 {
            params.dt_max.min(1.0 / max_dv).max(params.dt_min)
        } else {
            params.dt_max
        };
        for (m, clause) in clauses.iter().enumerate() {
            let c = c_m[m];
            let dxl = alpha[m] * (c - params.delta) - clause.leak * (x_l[m] - 1.0);
            x_l[m] = (x_l[m] + dxl * dt).clamp(1.0, clause.cap);
            let dxs = params.beta * (x_s[m] + params.epsilon) * (c - params.gamma);
            x_s[m] = (x_s[m] + dxs * dt).clamp(0.0, 1.0);
        }
        for (x, &d) in v.iter_mut().zip(dv.iter()) {
            *x = (*x + d * dt).clamp(-1.0, 1.0);
        }
        t += dt;
        step += 1;

        // The paper's per-clause α_m rule. A soft clause held at its cap is not
        // reset: the cap is its resting place.
        if t - last_alpha_adjust >= params.alpha_interval && m_count > 0 {
            let mut sorted = x_l.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let median = sorted[m_count / 2];
            for m in 0..m_count {
                alpha[m] *= if x_l[m] > median {
                    params.alpha_up
                } else {
                    params.alpha_down
                };
                alpha[m] = alpha[m].max(1.0);
                if x_l[m] >= max_xl {
                    x_l[m] = 1.0;
                    alpha[m] = 1.0;
                }
            }
            last_alpha_adjust = t;
        }

        if config.max_steps.is_some_and(|limit| step >= limit) {
            break;
        }
        if step.is_multiple_of(clock_interval) && elapsed(&run_start) >= config.timeout_secs {
            break;
        }
    }

    best.steps = step;
    if best.hard_false == usize::MAX {
        let exact = instance.cost(&best.assignment);
        best.hard_false = exact.0;
        best.soft_cost = exact.1;
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(max_steps: u64) -> MaxSatConfig {
        MaxSatConfig {
            max_steps: Some(max_steps),
            timeout_secs: 60.0,
            ..MaxSatConfig::default()
        }
    }

    #[test]
    fn parses_plain_cnf_as_unit_weight_soft_clauses() {
        let inst = parse_maxsat_str("c x\np cnf 3 2\n1 -2 0\n2 3 0\n").unwrap();
        assert_eq!(inst.num_vars, 3);
        assert_eq!(inst.clauses, vec![vec![1, -2], vec![2, 3]]);
        assert_eq!(inst.weights, vec![1, 1]);
        assert_eq!(inst.num_hard(), 0);
    }

    #[test]
    fn parses_old_wcnf_with_top_weight() {
        let inst = parse_maxsat_str("p wcnf 2 3 10\n10 1 2 0\n3 -1 0\n4 -2 0\n").unwrap();
        assert_eq!(inst.hard, vec![true, false, false]);
        assert_eq!(inst.weights, vec![10, 3, 4]);
        // Without a top weight every clause is soft.
        let inst = parse_maxsat_str("p wcnf 2 2\n10 1 2 0\n3 -1 0\n").unwrap();
        assert_eq!(inst.num_hard(), 0);
    }

    #[test]
    fn parses_2022_wcnf_without_header() {
        let inst = parse_maxsat_str("c new\nh 1 2 0\n3 -1 0\n4 -2 0\n").unwrap();
        assert_eq!(inst.num_vars, 2);
        assert_eq!(inst.hard, vec![true, false, false]);
        assert_eq!(inst.weights, vec![0, 3, 4]);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_maxsat_str("p cnf 1 1\n2 0\n").is_err());
        assert!(parse_maxsat_str("p wcnf 1 1\nx 1 0\n").is_err());
        assert!(parse_maxsat_str("q 1 0\n").is_err());
    }

    #[test]
    fn cost_counts_hard_and_soft_separately() {
        let inst = parse_maxsat_str("h 1 2 0\n3 -1 0\n4 -2 0\n").unwrap();
        assert_eq!(inst.cost(&[false, false]), (1, 0));
        assert_eq!(inst.cost(&[true, false]), (0, 3));
        assert_eq!(inst.cost(&[true, true]), (0, 7));
    }

    #[test]
    fn finds_the_optimum_of_a_small_unsatisfiable_formula() {
        // All eight sign patterns over three variables: exactly one is false
        // under any assignment, so the optimum is 1.
        let mut text = String::from("p cnf 3 8\n");
        for mask in 0..8 {
            for var in 1..=3 {
                let sign = if mask >> (var - 1) & 1 == 1 { 1 } else { -1 };
                text.push_str(&format!("{} ", sign * var));
            }
            text.push_str("0\n");
        }
        let inst = parse_maxsat_str(&text).unwrap();
        let result = solve_maxsat(&inst, &Params::default(), &config(200));
        assert_eq!((result.hard_false, result.soft_cost), (0, 1));
        assert_eq!(inst.cost(&result.assignment), (0, 1));
    }

    #[test]
    fn stops_at_cost_zero_on_a_satisfiable_formula() {
        let inst = parse_maxsat_str("p cnf 3 3\n1 2 0\n-1 3 0\n-2 -3 0\n").unwrap();
        let result = solve_maxsat(&inst, &Params::default(), &config(100_000));
        assert_eq!((result.hard_false, result.soft_cost), (0, 0));
        assert!(result.steps < 100_000);
    }

    #[test]
    fn prefers_the_heavier_soft_clause_and_respects_hard_clauses() {
        // x1 must be true (hard). Soft: ¬x1 (weight 5) is lost; of x2 (weight 1)
        // and ¬x2 (weight 9) the cheaper one to lose is x2. Optimum 6.
        let inst = parse_maxsat_str("h 1 0\n5 -1 0\n1 2 0\n9 -2 0\n").unwrap();
        for (cap, leak) in [(None, 0.0), (Some(10.0), 0.0), (None, 0.1)] {
            let cfg = MaxSatConfig {
                soft_cap: cap,
                leak,
                ..config(20_000)
            };
            let result = solve_maxsat(&inst, &Params::default(), &cfg);
            assert_eq!((result.hard_false, result.soft_cost), (0, 6));
            assert_eq!(result.assignment, vec![true, false]);
        }
    }

    #[test]
    fn empty_clauses_add_a_constant_cost() {
        let inst = parse_maxsat_str("p wcnf 1 2\n7 0\n1 1 0\n").unwrap();
        let result = solve_maxsat(&inst, &Params::default(), &config(1_000));
        assert_eq!((result.hard_false, result.soft_cost), (0, 7));
    }

    #[test]
    fn reported_cost_matches_the_assignment_on_random_formulas() {
        // Random 3-SAT at ratio 8: unsatisfiable, cost must match a recount.
        let mut s = 7u64;
        let mut next = |bound: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % bound
        };
        let n = 60;
        let mut text = format!("p cnf {} {}\n", n, 8 * n);
        for _ in 0..8 * n {
            for _ in 0..3 {
                let var = next(n as u64) as i32 + 1;
                text.push_str(&format!("{} ", if next(2) == 0 { var } else { -var }));
            }
            text.push_str("0\n");
        }
        let inst = parse_maxsat_str(&text).unwrap();
        for leak in [0.0, 0.1] {
            let cfg = MaxSatConfig {
                leak,
                ..config(3_000)
            };
            let result = solve_maxsat(&inst, &Params::default(), &cfg);
            assert_eq!(
                inst.cost(&result.assignment),
                (result.hard_false, result.soft_cost)
            );
            // A random assignment leaves 1/8 of the clauses false (60 here).
            assert!(result.soft_cost < 40, "cost {}", result.soft_cost);
        }
    }
}
