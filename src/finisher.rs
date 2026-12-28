//! Near-miss finisher: a short local search started from the dynamics' own
//! near-solutions.
//!
//! While the voltages evolve, the thresholded assignment sometimes leaves only a
//! handful of clauses violated and then drifts away again without closing. A
//! weighted local search started from such a state often finds a solution within
//! a few thousand flips. The finisher watches the violated-clause count U of the
//! thresholded assignment and, at every *event* (the first step of an episode with
//! 1 <= U <= k, or a new low of U inside that episode; the episode ends when U > k),
//! runs one bounded PAWS search (Thornton et al., J. Autom. Reasoning 2006,
//! doi:10.1007/s10817-005-9010-1) from a copy of that assignment. The dynamics are
//! left untouched, so a failed search costs only its own time.
//!
//! Measured on a C++ port of the Euler dynamics (thread "Finish SpinSAT's near-misses
//! with local search", 2026-12-27): see `docs/finisher.md`.

use std::time::Instant;

use crate::formula::Formula;

/// Settings of the finisher.
#[derive(Debug, Clone)]
pub struct FinisherConfig {
    /// Hand off when at most this many clauses are violated.
    pub max_unsat: usize,
    /// Iterations of local search per handoff, per variable.
    pub budget_per_var: f64,
    /// PAWS: decrease the raised weights after this many weight increases.
    pub max_inc: u32,
    /// PAWS: probability of a sideways (zero-score) flip when no flip improves.
    pub flat_prob: f64,
}

impl Default for FinisherConfig {
    fn default() -> Self {
        FinisherConfig {
            max_unsat: 3,
            budget_per_var: 100.0,
            max_inc: 10,
            flat_prob: 0.15,
        }
    }
}

/// Count violated clauses (C_m >= 1/2), stopping once more than `limit` are found.
/// In the dynamics' usual state a few percent of clauses are violated, so this
/// stops after a few hundred clauses; it reads all of `c_m` only near a solution.
#[inline]
pub fn count_unsat_upto(c_m: &[f64], limit: usize) -> usize {
    let mut n = 0;
    for &c in c_m {
        if c >= 0.5 {
            n += 1;
            if n > limit {
                break;
            }
        }
    }
    n
}

/// Decides when the dynamics hand their assignment to the local search.
#[derive(Debug, Clone)]
pub struct NearMissTracker {
    k: usize,
    in_episode: bool,
    low: usize,
}

impl NearMissTracker {
    pub fn new(k: usize) -> Self {
        NearMissTracker {
            k,
            in_episode: false,
            low: usize::MAX,
        }
    }

    /// Forget the current episode (a new trajectory starts).
    pub fn reset(&mut self) {
        self.in_episode = false;
        self.low = usize::MAX;
    }

    /// Feed the violated-clause count of this step; true means "hand off now".
    pub fn observe(&mut self, u: usize) -> bool {
        if u == 0 || u > self.k {
            if u > self.k {
                self.in_episode = false;
            }
            return false;
        }
        if !self.in_episode {
            self.in_episode = true;
            self.low = u;
            return true;
        }
        if u < self.low {
            self.low = u;
            return true;
        }
        false
    }
}

struct SplitMix(u64);

impl SplitMix {
    #[inline]
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    #[inline]
    fn below(&mut self, n: usize) -> usize {
        (((self.next() >> 32) * n as u64) >> 32) as usize
    }
    #[inline]
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }
}

/// PAWS local search over the formula's clauses, built once and reused for
/// every handoff.
pub struct Finisher {
    cfg: FinisherConfig,
    num_vars: usize,
    /// Clause literals, flattened: variable and sign (true = positive).
    lit_var: Vec<usize>,
    lit_pos: Vec<bool>,
    clause_start: Vec<usize>,
    /// Occurrences per variable: (clause, sign).
    occ_start: Vec<usize>,
    occ: Vec<(usize, bool)>,
    /// Clauses dropped because they hold a variable both ways (always true).
    tautology: Vec<bool>,
    // search state
    value: Vec<bool>,
    true_count: Vec<u32>,
    /// XOR of the true variables of a clause: the critical variable when exactly one is true.
    true_xor: Vec<usize>,
    weight: Vec<i64>,
    score: Vec<i64>,
    unsat: Vec<usize>,
    unsat_pos: Vec<usize>,
    good: Vec<usize>,
    good_pos: Vec<usize>,
    heavy: Vec<usize>,
    heavy_pos: Vec<usize>,
    /// Handoffs run and how many found a solution.
    pub runs: u64,
    pub solved: u64,
}

const NONE: usize = usize::MAX;

impl Finisher {
    pub fn new(formula: &Formula, cfg: FinisherConfig) -> Self {
        let n = formula.num_vars;
        let m = formula.num_clauses();
        let mut lit_var = Vec::with_capacity(formula.total_literals());
        let mut lit_pos = Vec::with_capacity(formula.total_literals());
        let mut clause_start = Vec::with_capacity(m + 1);
        let mut tautology = vec![false; m];
        let mut occ_count = vec![0usize; n + 1];
        for (c, taut) in tautology.iter_mut().enumerate() {
            clause_start.push(lit_var.len());
            let begin = lit_var.len();
            for &(v, p) in formula.clause(c) {
                let pos = p > 0.0;
                // Repeated literals are kept once; a variable seen both ways makes the clause always true.
                if let Some(j) = (begin..lit_var.len()).find(|&j| lit_var[j] == v) {
                    if lit_pos[j] != pos {
                        *taut = true;
                    }
                    continue;
                }
                lit_var.push(v);
                lit_pos.push(pos);
            }
            if *taut {
                lit_var.truncate(begin);
                lit_pos.truncate(begin);
            } else {
                for &v in &lit_var[begin..] {
                    occ_count[v + 1] += 1;
                }
            }
        }
        clause_start.push(lit_var.len());
        for i in 0..n {
            occ_count[i + 1] += occ_count[i];
        }
        let occ_start = occ_count.clone();
        let mut fill = occ_count;
        let mut occ = vec![(0usize, false); lit_var.len()];
        for c in 0..m {
            for j in clause_start[c]..clause_start[c + 1] {
                let v = lit_var[j];
                occ[fill[v]] = (c, lit_pos[j]);
                fill[v] += 1;
            }
        }
        Finisher {
            cfg,
            num_vars: n,
            lit_var,
            lit_pos,
            clause_start,
            occ_start,
            occ,
            tautology,
            value: vec![false; n],
            true_count: vec![0; m],
            true_xor: vec![0; m],
            weight: vec![1; m],
            score: vec![0; n],
            unsat: Vec::new(),
            unsat_pos: vec![NONE; m],
            good: Vec::new(),
            good_pos: vec![NONE; n],
            heavy: Vec::new(),
            heavy_pos: vec![NONE; m],
            runs: 0,
            solved: 0,
        }
    }

    pub fn config(&self) -> &FinisherConfig {
        &self.cfg
    }

    /// Number of clauses the finisher was built for (rebuild when the formula grows).
    pub fn num_clauses(&self) -> usize {
        self.true_count.len()
    }

    #[inline]
    fn clause_vars(&self, c: usize) -> std::ops::Range<usize> {
        self.clause_start[c]..self.clause_start[c + 1]
    }

    #[inline]
    fn fix_good(&mut self, x: usize) {
        if self.score[x] > 0 {
            if self.good_pos[x] == NONE {
                self.good_pos[x] = self.good.len();
                self.good.push(x);
            }
        } else if self.good_pos[x] != NONE {
            let i = self.good_pos[x];
            let y = *self.good.last().unwrap();
            self.good[i] = y;
            self.good_pos[y] = i;
            self.good.pop();
            self.good_pos[x] = NONE;
        }
    }

    #[inline]
    fn add_score(&mut self, x: usize, d: i64) {
        self.score[x] += d;
        self.fix_good(x);
    }

    fn push_unsat(&mut self, c: usize) {
        self.unsat_pos[c] = self.unsat.len();
        self.unsat.push(c);
    }

    fn remove_unsat(&mut self, c: usize) {
        let i = self.unsat_pos[c];
        let d = *self.unsat.last().unwrap();
        self.unsat[i] = d;
        self.unsat_pos[d] = i;
        self.unsat.pop();
        self.unsat_pos[c] = NONE;
    }

    fn init(&mut self, start: &[bool]) {
        self.value.copy_from_slice(start);
        self.unsat.clear();
        self.good.clear();
        self.heavy.clear();
        self.unsat_pos.fill(NONE);
        self.good_pos.fill(NONE);
        self.heavy_pos.fill(NONE);
        self.weight.fill(1);
        self.score.fill(0);
        for c in 0..self.true_count.len() {
            if self.tautology[c] {
                self.true_count[c] = 1;
                self.true_xor[c] = NONE;
                continue;
            }
            let mut cnt = 0;
            let mut xr = 0usize;
            for j in self.clause_vars(c) {
                let v = self.lit_var[j];
                if self.value[v] == self.lit_pos[j] {
                    cnt += 1;
                    xr ^= v;
                }
            }
            self.true_count[c] = cnt;
            self.true_xor[c] = xr;
            if cnt == 0 {
                self.push_unsat(c);
                for j in self.clause_vars(c) {
                    self.score[self.lit_var[j]] += 1;
                }
            } else if cnt == 1 {
                self.score[xr] -= 1;
            }
        }
        for x in 0..self.num_vars {
            self.fix_good(x);
        }
    }

    fn flip(&mut self, x: usize) {
        self.value[x] = !self.value[x];
        let now = self.value[x];
        let old = self.score[x];
        for k in self.occ_start[x]..self.occ_start[x + 1] {
            let (c, pos) = self.occ[k];
            let w = self.weight[c];
            if pos == now {
                // this literal became true
                if self.true_count[c] == 0 {
                    for j in self.clause_vars(c) {
                        let y = self.lit_var[j];
                        if y != x {
                            self.add_score(y, -w);
                        }
                    }
                    self.remove_unsat(c);
                } else if self.true_count[c] == 1 {
                    let y = self.true_xor[c];
                    self.add_score(y, w);
                }
                self.true_count[c] += 1;
                self.true_xor[c] ^= x;
            } else {
                self.true_count[c] -= 1;
                self.true_xor[c] ^= x;
                if self.true_count[c] == 0 {
                    for j in self.clause_vars(c) {
                        let y = self.lit_var[j];
                        if y != x {
                            self.add_score(y, w);
                        }
                    }
                    self.push_unsat(c);
                } else if self.true_count[c] == 1 {
                    let y = self.true_xor[c];
                    self.add_score(y, -w);
                }
            }
        }
        self.score[x] = -old;
        self.fix_good(x);
    }

    fn best_good(&self, rng: &mut SplitMix) -> Option<usize> {
        let mut best = NONE;
        let mut best_score = 0i64;
        let mut ties = 1usize;
        for &x in &self.good {
            let s = self.score[x];
            if best == NONE || s > best_score {
                best = x;
                best_score = s;
                ties = 1;
            } else if s == best_score {
                ties += 1;
                if rng.below(ties) == 0 {
                    best = x;
                }
            }
        }
        if best == NONE {
            None
        } else {
            Some(best)
        }
    }

    /// Search from `start` for at most `max_iters` iterations (or until `deadline`).
    /// Returns a satisfying assignment if one is found.
    pub fn run(
        &mut self,
        start: &[bool],
        max_iters: u64,
        seed: u64,
        deadline: Option<Instant>,
    ) -> Option<Vec<bool>> {
        self.runs += 1;
        let mut rng = SplitMix(seed);
        self.init(start);
        let mut incs = 0u32;
        let mut it = 0u64;
        while !self.unsat.is_empty() {
            if it >= max_iters {
                return None;
            }
            it += 1;
            if it & 1023 == 0 {
                if let Some(d) = deadline {
                    if Instant::now() >= d {
                        return None;
                    }
                }
            }
            if let Some(x) = self.best_good(&mut rng) {
                self.flip(x);
                continue;
            }
            if rng.unit() < self.cfg.flat_prob {
                // a sideways move: a zero-score variable of a violated clause, chosen at random
                let mut pick = NONE;
                let mut seen = 0usize;
                for i in 0..self.unsat.len() {
                    let c = self.unsat[i];
                    for j in self.clause_vars(c) {
                        let y = self.lit_var[j];
                        if self.score[y] == 0 {
                            seen += 1;
                            if rng.below(seen) == 0 {
                                pick = y;
                            }
                        }
                    }
                }
                if pick != NONE {
                    self.flip(pick);
                    continue;
                }
            }
            // raise the weight of every violated clause
            for i in 0..self.unsat.len() {
                let c = self.unsat[i];
                self.weight[c] += 1;
                for j in self.clause_vars(c) {
                    let y = self.lit_var[j];
                    self.add_score(y, 1);
                }
                if self.heavy_pos[c] == NONE {
                    self.heavy_pos[c] = self.heavy.len();
                    self.heavy.push(c);
                }
            }
            incs += 1;
            if incs >= self.cfg.max_inc {
                incs = 0;
                let mut i = 0;
                while i < self.heavy.len() {
                    let c = self.heavy[i];
                    self.weight[c] -= 1;
                    if self.true_count[c] == 0 {
                        for j in self.clause_vars(c) {
                            let y = self.lit_var[j];
                            self.add_score(y, -1);
                        }
                    } else if self.true_count[c] == 1 {
                        let y = self.true_xor[c];
                        self.add_score(y, 1);
                    }
                    if self.weight[c] <= 1 {
                        self.weight[c] = 1;
                        self.heavy_pos[c] = NONE;
                        let last = self.heavy.pop().unwrap();
                        if last != c {
                            self.heavy[i] = last;
                            self.heavy_pos[last] = i;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
        }
        self.solved += 1;
        Some(self.value.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng_formula(n: usize, m: usize, k: usize, seed: u64) -> (Formula, Vec<bool>) {
        // planted random k-SAT: every clause is satisfied by `hidden`
        let mut r = SplitMix(seed);
        let hidden: Vec<bool> = (0..n).map(|_| r.next() & 1 == 1).collect();
        let mut clauses = Vec::with_capacity(m);
        while clauses.len() < m {
            let mut vars: Vec<usize> = Vec::new();
            while vars.len() < k {
                let v = r.below(n);
                if !vars.contains(&v) {
                    vars.push(v);
                }
            }
            let lits: Vec<i32> = vars
                .iter()
                .map(|&v| {
                    if r.next() & 1 == 1 {
                        v as i32 + 1
                    } else {
                        -(v as i32 + 1)
                    }
                })
                .collect();
            let sat = lits
                .iter()
                .any(|&l| (l > 0) == hidden[l.unsigned_abs() as usize - 1]);
            if sat {
                clauses.push(lits);
            }
        }
        (Formula::new(n, clauses), hidden)
    }

    fn violated(f: &Formula, a: &[bool]) -> usize {
        (0..f.num_clauses())
            .filter(|&c| !f.clause(c).iter().any(|&(v, p)| (p > 0.0) == a[v]))
            .count()
    }

    #[test]
    fn tracker_fires_on_entry_and_new_lows_only() {
        let mut t = NearMissTracker::new(3);
        let seq = [10, 3, 3, 2, 3, 2, 1, 5, 2, 0, 4];
        let fired: Vec<bool> = seq.iter().map(|&u| t.observe(u)).collect();
        assert_eq!(
            fired,
            vec![false, true, false, true, false, false, true, false, true, false, false]
        );
    }

    #[test]
    fn count_unsat_upto_stops_early() {
        let c = [0.7, 0.1, 0.6, 0.9, 0.2, 0.5];
        assert_eq!(count_unsat_upto(&c, 10), 4);
        assert_eq!(count_unsat_upto(&c, 1), 2);
    }

    #[test]
    fn scores_match_a_recount_after_flips() {
        let (f, _) = rng_formula(60, 250, 3, 7);
        let mut fin = Finisher::new(&f, FinisherConfig::default());
        let start: Vec<bool> = (0..60).map(|i| i % 3 == 0).collect();
        fin.init(&start);
        let mut r = SplitMix(3);
        for _ in 0..500 {
            let x = r.below(60);
            fin.flip(x);
        }
        // recount from scratch with the current weights (all 1 here)
        let mut want = vec![0i64; 60];
        for c in 0..f.num_clauses() {
            let trues: Vec<usize> = f
                .clause(c)
                .iter()
                .filter(|&&(v, p)| (p > 0.0) == fin.value[v])
                .map(|&(v, _)| v)
                .collect();
            if trues.is_empty() {
                for &(v, _) in f.clause(c) {
                    want[v] += 1;
                }
            } else if trues.len() == 1 {
                want[trues[0]] -= 1;
            }
        }
        assert_eq!(fin.score, want);
        assert_eq!(fin.unsat.len(), violated(&f, &fin.value));
    }

    #[test]
    fn finishes_a_near_solution() {
        let (f, hidden) = rng_formula(300, 1200, 3, 11);
        let mut fin = Finisher::new(&f, FinisherConfig::default());
        let mut start = hidden.clone();
        for &v in &[5usize, 77, 150, 299] {
            start[v] = !start[v];
        }
        let sol = fin.run(&start, 100 * 300, 1, None).expect("should finish");
        assert!(f.verify(&sol));
        assert_eq!(fin.solved, 1);
    }

    #[test]
    fn solves_small_planted_formulas_from_random_starts() {
        for (k, ratio) in [(3usize, 4.0f64), (4, 8.0), (5, 15.0)] {
            let n = 120;
            let (f, _) = rng_formula(n, (ratio * n as f64) as usize, k, 100 + k as u64);
            let mut fin = Finisher::new(&f, FinisherConfig::default());
            let start = vec![false; n];
            let sol = fin
                .run(&start, 2_000_000, 9, None)
                .expect("planted formula should be solved");
            assert!(f.verify(&sol), "k = {}", k);
        }
    }

    #[test]
    fn respects_the_iteration_budget() {
        // x1 and not x1: unsatisfiable, so the search must stop at the budget
        let f = Formula::new(2, vec![vec![1], vec![-1], vec![1, 2]]);
        let mut fin = Finisher::new(&f, FinisherConfig::default());
        assert!(fin.run(&[false, false], 5000, 1, None).is_none());
        assert_eq!(fin.solved, 0);
    }

    #[test]
    fn tautologies_and_repeated_literals_are_handled() {
        let f = Formula::new(
            3,
            vec![vec![1, -1, 2], vec![2, 2, -3], vec![-2, 3], vec![1, 1]],
        );
        let mut fin = Finisher::new(&f, FinisherConfig::default());
        let sol = fin
            .run(&[false, false, false], 10_000, 5, None)
            .expect("satisfiable");
        assert!(f.verify(&sol));
    }
}
