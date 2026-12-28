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

/// What the search keeps per clause, in one 16-byte record so that a flip
/// touches one cache line per clause.
#[derive(Clone, Copy)]
struct ClauseState {
    weight: i64,
    /// XOR of the true variables of the clause: the critical variable when exactly one is true.
    true_xor: u32,
    true_count: u32,
}

/// A score change that a flip has noted for its second pass.
#[derive(Clone, Copy)]
struct ScoreMove {
    /// The clause's weight, positive if the flipped literal became true.
    signed: i64,
    /// The one other true variable of the clause, when there is exactly one.
    var: u32,
    /// clause << 1 | 1 if there is exactly one other true variable, 0 if none.
    clause_and_kind: u32,
}

/// PAWS local search over the formula's clauses, built once and reused for
/// every handoff.
///
/// The search is a fixed function of formula, start, budget and seed (the
/// test `the_search_is_the_recorded_function_of_its_inputs` holds it to
/// recorded results), so changes here may only make it faster.
pub struct Finisher {
    cfg: FinisherConfig,
    num_vars: usize,
    /// Clause literals, flattened: variable and sign (true = positive).
    lit_var: Vec<u32>,
    lit_pos: Vec<bool>,
    clause_start: Vec<u32>,
    /// Occurrences per variable: clause << 1 | sign (1 = positive).
    occ_start: Vec<u32>,
    occ: Vec<u32>,
    /// Clauses dropped because they hold a variable both ways (always true).
    tautology: Vec<bool>,
    // search state
    value: Vec<bool>,
    clause: Vec<ClauseState>,
    score: Vec<i64>,
    unsat: Vec<u32>,
    unsat_pos: Vec<u32>,
    good: Vec<u32>,
    good_pos: Vec<u32>,
    heavy: Vec<u32>,
    heavy_pos: Vec<u32>,
    /// Room for one flip's score changes: one entry per clause of the variable flipped.
    moves: Vec<ScoreMove>,
    /// Handoffs run and how many found a solution.
    pub runs: u64,
    pub solved: u64,
    /// Local-search iterations over all handoffs, and the time they took.
    pub iters: u64,
    pub seconds: f64,
}

const NONE: u32 = u32::MAX;

impl Finisher {
    pub fn new(formula: &Formula, cfg: FinisherConfig) -> Self {
        let n = formula.num_vars;
        let m = formula.num_clauses();
        // Indices are kept in 32 bits (clause << 1 | sign for occurrences).
        assert!(
            n < (1 << 31) && m < (1 << 31) && formula.total_literals() < (1 << 31),
            "formula too large for the finisher"
        );
        let mut lit_var: Vec<u32> = Vec::with_capacity(formula.total_literals());
        let mut lit_pos = Vec::with_capacity(formula.total_literals());
        let mut clause_start: Vec<u32> = Vec::with_capacity(m + 1);
        let mut tautology = vec![false; m];
        let mut occ_count = vec![0u32; n + 1];
        for (c, taut) in tautology.iter_mut().enumerate() {
            clause_start.push(lit_var.len() as u32);
            let begin = lit_var.len();
            for &(v, p) in formula.clause(c) {
                let pos = p > 0.0;
                // Repeated literals are kept once; a variable seen both ways makes the clause always true.
                if let Some(j) = (begin..lit_var.len()).find(|&j| lit_var[j] as usize == v) {
                    if lit_pos[j] != pos {
                        *taut = true;
                    }
                    continue;
                }
                lit_var.push(v as u32);
                lit_pos.push(pos);
            }
            if *taut {
                lit_var.truncate(begin);
                lit_pos.truncate(begin);
            } else {
                for &v in &lit_var[begin..] {
                    occ_count[v as usize + 1] += 1;
                }
            }
        }
        clause_start.push(lit_var.len() as u32);
        for i in 0..n {
            occ_count[i + 1] += occ_count[i];
        }
        let occ_start = occ_count.clone();
        let max_occ = (0..n).map(|v| (occ_start[v + 1] - occ_start[v]) as usize).max().unwrap_or(0);
        let mut fill = occ_count;
        let mut occ = vec![0u32; lit_var.len()];
        for c in 0..m {
            for j in clause_start[c] as usize..clause_start[c + 1] as usize {
                let v = lit_var[j] as usize;
                occ[fill[v] as usize] = (c as u32) << 1 | lit_pos[j] as u32;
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
            clause: vec![ClauseState { weight: 1, true_xor: 0, true_count: 0 }; m],
            score: vec![0; n],
            unsat: Vec::new(),
            unsat_pos: vec![NONE; m],
            good: Vec::new(),
            good_pos: vec![NONE; n],
            heavy: Vec::new(),
            heavy_pos: vec![NONE; m],
            moves: vec![ScoreMove { signed: 0, var: 0, clause_and_kind: 0 }; max_occ],
            runs: 0,
            solved: 0,
            iters: 0,
            seconds: 0.0,
        }
    }

    /// One line of the run's diagnostics: what the handoffs cost and found.
    pub fn report(&self) {
        eprintln!(
            "c finisher: {} handoffs, {} solved, {} iterations, {:.3} s",
            self.runs, self.solved, self.iters, self.seconds
        );
    }

    /// Per variable: its value, and per clause its weight; then every score.
    /// For tests that compare whole search states.
    #[cfg(test)]
    fn snapshot(&self) -> Vec<(u64, i64, i64)> {
        let n = self.num_vars.max(self.clause.len());
        (0..n)
            .map(|i| {
                let value = self.value.get(i).map_or(2, |&b| b as u64)
                    | (self.clause.get(i).map_or(9, |c| c.true_count as u64) << 8);
                (value, self.clause.get(i).map_or(-1, |c| c.weight), self.score.get(i).copied().unwrap_or(i64::MIN))
            })
            .chain(self.unsat.iter().map(|&c| (c as u64, 0, 0)))
            .chain(self.good.iter().map(|&x| (x as u64, 1, 1)))
            .collect()
    }

    pub fn config(&self) -> &FinisherConfig {
        &self.cfg
    }

    /// Number of clauses the finisher was built for (rebuild when the formula grows).
    pub fn num_clauses(&self) -> usize {
        self.clause.len()
    }

    #[inline]
    fn clause_vars(&self, c: usize) -> std::ops::Range<usize> {
        self.clause_start[c] as usize..self.clause_start[c + 1] as usize
    }

    #[inline]
    fn fix_good(&mut self, x: usize) {
        if self.score[x] > 0 {
            if self.good_pos[x] == NONE {
                self.good_pos[x] = self.good.len() as u32;
                self.good.push(x as u32);
            }
        } else if self.good_pos[x] != NONE {
            let i = self.good_pos[x] as usize;
            let y = *self.good.last().unwrap();
            self.good[i] = y;
            self.good_pos[y as usize] = i as u32;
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
        self.unsat_pos[c] = self.unsat.len() as u32;
        self.unsat.push(c as u32);
    }

    fn remove_unsat(&mut self, c: usize) {
        let i = self.unsat_pos[c] as usize;
        let d = *self.unsat.last().unwrap();
        self.unsat[i] = d;
        self.unsat_pos[d as usize] = i as u32;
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
        self.score.fill(0);
        for c in 0..self.clause.len() {
            if self.tautology[c] {
                self.clause[c] = ClauseState { weight: 1, true_xor: NONE, true_count: 1 };
                continue;
            }
            let mut cnt = 0;
            let mut xr = 0u32;
            for j in self.clause_vars(c) {
                let v = self.lit_var[j];
                if self.value[v as usize] == self.lit_pos[j] {
                    cnt += 1;
                    xr ^= v;
                }
            }
            self.clause[c] = ClauseState { weight: 1, true_xor: xr, true_count: cnt };
            if cnt == 0 {
                self.push_unsat(c);
                for j in self.clause_vars(c) {
                    self.score[self.lit_var[j] as usize] += 1;
                }
            } else if cnt == 1 {
                self.score[xr as usize] -= 1;
            }
        }
        for x in 0..self.num_vars {
            self.fix_good(x);
        }
    }

    /// Flip variable x and bring clause counts, scores and lists up to date.
    ///
    /// Two passes. The first updates every clause of x and notes, in order,
    /// the clauses whose change moves a score; it has no branch that depends
    /// on the clause, which is where the old single loop lost its time (one
    /// mispredicted branch per clause). The second applies the noted score
    /// changes in the same order as the single loop did, so `good` and
    /// `unsat` end up identical, entry for entry.
    fn flip(&mut self, x: usize) {
        let now = !self.value[x];
        self.value[x] = now;
        let old = self.score[x];
        let xu = x as u32;
        let now_bit = now as u32;
        let (begin, end) = (self.occ_start[x] as usize, self.occ_start[x + 1] as usize);
        let mut noted = 0usize;
        {
            let occ = &self.occ[begin..end];
            let moves = &mut self.moves[..occ.len()];
            for &o in occ {
                let c = (o >> 1) as usize;
                // 1 if this literal became true, 0 if it became false.
                let up = (o & 1) ^ now_bit ^ 1;
                let down_mask = up.wrapping_sub(1); // all ones if it became false
                let state = &mut self.clause[c];
                let before = state.true_count;
                // The clause's true variables other than x: their number and their XOR.
                let others = before - (1 - up);
                let others_xor = state.true_xor ^ (xu & down_mask);
                state.true_count = before + up + up - 1;
                state.true_xor ^= xu;
                // +weight if the literal became true, -weight if false.
                let minus_one_if_down = down_mask as i32 as i64;
                let signed = (state.weight ^ minus_one_if_down) - minus_one_if_down;
                moves[noted] = ScoreMove { signed, var: others_xor, clause_and_kind: o & !1 | (others == 1) as u32 };
                // Only clauses with no or one other true variable move a score.
                noted += (others <= 1) as usize;
            }
        }
        for i in 0..noted {
            let ScoreMove { signed, var, clause_and_kind } = self.moves[i];
            if clause_and_kind & 1 == 1 {
                // One other true variable: it stops or starts being the only one.
                self.add_score(var as usize, signed);
            } else {
                // x alone decides the clause: every other variable gains or loses the chance to satisfy it.
                let c = (clause_and_kind >> 1) as usize;
                for j in self.clause_vars(c) {
                    let y = self.lit_var[j] as usize;
                    if y != x {
                        self.add_score(y, -signed);
                    }
                }
                if signed > 0 {
                    self.remove_unsat(c);
                } else {
                    self.push_unsat(c);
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
            let s = self.score[x as usize];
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
            Some(best as usize)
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
        let began = Instant::now();
        let (found, iters) = self.search(start, max_iters, seed, deadline);
        self.iters += iters;
        self.seconds += began.elapsed().as_secs_f64();
        found
    }

    /// The search itself: the model if one was found, and the iterations used.
    fn search(
        &mut self,
        start: &[bool],
        max_iters: u64,
        seed: u64,
        deadline: Option<Instant>,
    ) -> (Option<Vec<bool>>, u64) {
        self.runs += 1;
        let mut rng = SplitMix(seed);
        self.init(start);
        let mut incs = 0u32;
        let mut it = 0u64;
        while !self.unsat.is_empty() {
            if it >= max_iters {
                return (None, it);
            }
            it += 1;
            if it & 1023 == 0 {
                if let Some(d) = deadline {
                    if Instant::now() >= d {
                        return (None, it);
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
                    let c = self.unsat[i] as usize;
                    for j in self.clause_vars(c) {
                        let y = self.lit_var[j];
                        if self.score[y as usize] == 0 {
                            seen += 1;
                            if rng.below(seen) == 0 {
                                pick = y;
                            }
                        }
                    }
                }
                if pick != NONE {
                    self.flip(pick as usize);
                    continue;
                }
            }
            // raise the weight of every violated clause
            for i in 0..self.unsat.len() {
                let c = self.unsat[i] as usize;
                self.clause[c].weight += 1;
                for j in self.clause_vars(c) {
                    let y = self.lit_var[j] as usize;
                    self.add_score(y, 1);
                }
                if self.heavy_pos[c] == NONE {
                    self.heavy_pos[c] = self.heavy.len() as u32;
                    self.heavy.push(c as u32);
                }
            }
            incs += 1;
            if incs >= self.cfg.max_inc {
                incs = 0;
                let mut i = 0;
                while i < self.heavy.len() {
                    let c = self.heavy[i] as usize;
                    self.clause[c].weight -= 1;
                    let state = self.clause[c];
                    if state.true_count == 0 {
                        for j in self.clause_vars(c) {
                            let y = self.lit_var[j] as usize;
                            self.add_score(y, -1);
                        }
                    } else if state.true_count == 1 {
                        self.add_score(state.true_xor as usize, 1);
                    }
                    if state.weight <= 1 {
                        self.clause[c].weight = 1;
                        self.heavy_pos[c] = NONE;
                        let last = self.heavy.pop().unwrap();
                        if last as usize != c {
                            self.heavy[i] = last;
                            self.heavy_pos[last as usize] = i as u32;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
        }
        self.solved += 1;
        (Some(self.value.clone()), it)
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

    /// Everything a search leaves behind, as one number (FNV-1a over 64-bit words).
    fn fingerprint(fin: &Finisher, found: &Option<Vec<bool>>, iters: u64) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |x: u64| {
            for b in x.to_le_bytes() {
                h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        eat(iters);
        eat(found.is_some() as u64);
        for &v in found.iter().flatten() {
            eat(v as u64);
        }
        for (v, w, s) in fin.snapshot() {
            eat(v);
            eat(w as u64);
            eat(s as u64);
        }
        h
    }

    /// Uniform random k-SAT far above the threshold: never solved, so a search runs its whole budget.
    fn dense_formula(n: usize, m: usize, k: usize, seed: u64) -> Formula {
        let mut r = SplitMix(seed);
        let clauses = (0..m)
            .map(|_| {
                (0..k)
                    .map(|_| {
                        let v = r.below(n) as i32 + 1;
                        if r.next() & 1 == 1 { v } else { -v }
                    })
                    .collect()
            })
            .collect();
        Formula::new(n, clauses)
    }

    /// The local search is a fixed function of formula, start, budget and seed:
    /// the dynamics' results depend on it, so a faster version must make the
    /// same flips in the same order. These numbers were recorded from the
    /// search as it was first merged (v0.5.19); a change that alters any flip,
    /// any tie-break or any weight fails here.
    #[test]
    fn the_search_is_the_recorded_function_of_its_inputs() {
        let mut got = Vec::new();
        // Planted 3-SAT, 4-SAT and 5-SAT from random starts: budgets that end unsolved and solved.
        for (n, m, k, seed) in [(300usize, 1290usize, 3usize, 21u64), (1000, 4300, 3, 22), (200, 1800, 4, 23), (150, 2700, 5, 24)] {
            let (f, hidden) = rng_formula(n, m, k, seed);
            let mut fin = Finisher::new(&f, FinisherConfig::default());
            let mut r = SplitMix(seed ^ 0xabc);
            let random: Vec<bool> = (0..n).map(|_| r.next() & 1 == 1).collect();
            let mut near = hidden.clone();
            for _ in 0..n / 20 {
                let v = r.below(n);
                near[v] = !near[v];
            }
            for (start, budget, s) in [(&random, 500u64, 1u64), (&random, 100 * n as u64, 2), (&near, 100 * n as u64, 3), (&random, 20_000, 4)] {
                let (found, iters) = fin.search(start, budget, s, None);
                if let Some(model) = &found {
                    assert!(f.verify(model));
                }
                got.push(fingerprint(&fin, &found, iters));
            }
        }
        // Never solved: the whole budget, with many weight increases and decreases.
        for (n, m, k, seed) in [(60usize, 600usize, 3usize, 31u64), (40, 900, 5, 32)] {
            let f = dense_formula(n, m, k, seed);
            let mut fin = Finisher::new(&f, FinisherConfig::default());
            for s in 1..=2u64 {
                let (found, iters) = fin.search(&vec![s == 1; n], 60_000, s, None);
                assert!(found.is_none());
                got.push(fingerprint(&fin, &found, iters));
            }
        }
        // Other PAWS settings, and clauses of one and two literals, repeated literals and tautologies.
        let mut r = SplitMix(41);
        let mut clauses: Vec<Vec<i32>> = (0..400)
            .map(|_| {
                (0..1 + r.below(4))
                    .map(|_| {
                        let v = r.below(90) as i32 + 1;
                        if r.next() & 1 == 1 { v } else { -v }
                    })
                    .collect()
            })
            .collect();
        clauses.push(vec![7, -7, 12]);
        clauses.push(vec![5, 5, -9]);
        let f = Formula::new(90, clauses);
        let cfg = FinisherConfig { max_inc: 3, flat_prob: 0.5, ..FinisherConfig::default() };
        let mut fin = Finisher::new(&f, cfg);
        let (found, iters) = fin.search(&[true; 90], 30_000, 9, None);
        got.push(fingerprint(&fin, &found, iters));
        let recorded: [u64; 21] = [
            0x05cc_6717_98ea_4867,
            0x78ac_2eb3_a4bf_03b6,
            0xd08a_1b02_394d_8d93,
            0x1977_a898_b3d7_7413,
            0xb7c6_db21_b552_63a5,
            0x8a3b_9e22_d46e_8a65,
            0xb62f_a2fb_a786_5c80,
            0x9ab9_d9b3_7681_b170,
            0xe3d2_f0bb_0339_12ea,
            0x0ee1_7903_36a7_3f72,
            0xadb5_bb72_2733_d20b,
            0x483a_1990_5035_04df,
            0x151b_0127_d3bf_de11,
            0x5009_e8ba_1157_781a,
            0x3e88_1ce8_c56d_9c60,
            0x63d5_02a6_ef40_a827,
            0xfcf2_9eed_6899_d480,
            0xe1a2_6e38_ac4d_a2a8,
            0x6864_bf45_bd29_7a4a,
            0x132a_e834_6159_b4de,
            0xd11c_a05a_92a1_cce8,
        ];
        assert_eq!(got, recorded, "the local search changed its flips: got {got:#x?}");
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
