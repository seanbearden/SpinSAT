//! CNF preprocessing pipeline to reduce formula size before ODE integration.
//!
//! Each eliminated variable and clause saves continuous integration cost across
//! all timesteps, so preprocessing provides outsized benefit for DMM solvers.
//!
//! Every pass finds the clauses it may touch through occurrence lists (the
//! clauses each literal is in) and not by walking all clauses, so the time
//! grows with the formula and not with its square. The result is exactly that
//! of the walk-everything passes of v0.5.20, which the tests keep as
//! `preprocess_reference.rs` and compare against: the same clauses in the same
//! order, the same eliminations and the same counts. The integration starts
//! from this formula, so a different order here would change every step count.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Instant;

#[cfg(test)]
#[path = "preprocess_reference.rs"]
mod reference;

/// Result of preprocessing: a reduced formula plus the mapping to recover
/// the full assignment from the reduced solution.
pub struct PreprocessResult {
    /// Reduced clauses (1-based signed literals, original variable numbering replaced).
    pub clauses: Vec<Vec<i32>>,
    /// Number of variables in the reduced formula.
    pub num_vars: usize,
    /// Maps reduced variable index (1-based) → original variable index (1-based).
    pub var_map: Vec<usize>,
    /// Variables fixed during preprocessing: (original_var_1based, value).
    pub fixed_vars: Vec<(usize, bool)>,
    /// BVE elimination stack: (eliminated_var_1based, original_clauses_containing_var).
    /// Processed in reverse order during reconstruction.
    pub bve_stack: Vec<BveElimination>,
    /// Statistics from preprocessing.
    pub stats: PreprocessStats,
}

/// Records a BVE elimination for correct variable reconstruction.
pub struct BveElimination {
    /// The eliminated variable (1-based).
    pub var: usize,
    /// The original clauses that contained this variable (before resolution).
    /// Used to find a satisfying value during reconstruction.
    pub original_clauses: Vec<Vec<i32>>,
}

impl PreprocessResult {
    /// Reconstruct full assignment from the reduced solution.
    /// `reduced_assignment` is indexed by reduced variable (0-based).
    ///
    /// BVE-eliminated variables are reconstructed by trying to satisfy their
    /// original clauses, processed in reverse elimination order.
    pub fn reconstruct_assignment(&self, reduced_assignment: &[bool], original_num_vars: usize) -> Vec<bool> {
        let mut full = vec![false; original_num_vars];

        // Apply fixed variables (unit prop, pure literal, failed literal)
        for &(orig_var, val) in &self.fixed_vars {
            full[orig_var - 1] = val;
        }

        // Map reduced solution back to original variables
        for (reduced_idx, &val) in reduced_assignment.iter().enumerate() {
            let orig_var = self.var_map[reduced_idx];
            full[orig_var - 1] = val;
        }

        // Reconstruct BVE-eliminated variables in reverse order.
        // For each eliminated var, find a value that satisfies all its original clauses
        // given the current assignment of other variables.
        for elim in self.bve_stack.iter().rev() {
            let var_idx = elim.var - 1; // 0-based
            // Try true first, then false
            full[var_idx] = true;
            if self.all_clauses_satisfied(&elim.original_clauses, &full) {
                continue;
            }
            full[var_idx] = false;
            // If false doesn't work either, one of {true, false} must work since
            // BVE preserves equisatisfiability. If neither works, the reduced formula
            // was UNSAT (shouldn't happen if solver returned SAT). Leave as false.
        }

        full
    }

    /// Check if all clauses are satisfied by the given assignment.
    fn all_clauses_satisfied(&self, clauses: &[Vec<i32>], assignment: &[bool]) -> bool {
        clauses.iter().all(|clause| {
            clause.iter().any(|&lit| {
                let var_idx = (lit.unsigned_abs() as usize) - 1;
                let val = assignment[var_idx];
                (lit > 0 && val) || (lit < 0 && !val)
            })
        })
    }
}

#[derive(Default, Debug)]
pub struct PreprocessStats {
    pub vars_eliminated: usize,
    pub clauses_eliminated: usize,
    pub unit_props: usize,
    pub pure_literals: usize,
    pub subsumptions: usize,
    pub self_subsumptions: usize,
    pub bve_eliminations: usize,
    pub failed_literals: usize,
    /// True when the deadline passed and the remaining passes were skipped.
    pub stopped_at_deadline: bool,
}

/// Run the full preprocessing pipeline on raw DIMACS clauses.
/// `num_vars` is from the DIMACS header; `clauses` are signed literal vectors.
///
/// Instances with more than 100K clauses bypass preprocessing entirely.
pub fn preprocess(num_vars: usize, clauses: Vec<Vec<i32>>) -> PreprocessResult {
    preprocess_with_deadline(num_vars, clauses, None)
}

/// Like [`preprocess`], but stops at `deadline`. Every pass leaves the formula
/// equisatisfiable after each whole step, so stopping between steps is sound:
/// the result is simply less reduced.
pub fn preprocess_with_deadline(
    num_vars: usize,
    clauses: Vec<Vec<i32>>,
    deadline: Option<Instant>,
) -> PreprocessResult {
    /// Instances above 100K clauses are not preprocessed at all. The limit
    /// dates from passes that walked every clause for each assignment. They
    /// no longer do, but the limit stays: lifting it would change the formula,
    /// and with it every step count, for the instances above it. The same
    /// holds for the 50K limits in `run_passes`.
    const MAX_CLAUSES_FOR_PREPROCESS: usize = 100_000;

    preprocess_limited(num_vars, clauses, deadline, MAX_CLAUSES_FOR_PREPROCESS)
}

fn preprocess_limited(
    num_vars: usize,
    clauses: Vec<Vec<i32>>,
    deadline: Option<Instant>,
    max_clauses: usize,
) -> PreprocessResult {
    if clauses.len() > max_clauses {
        // Above the limit: return the formula as it is.
        let var_map: Vec<usize> = (1..=num_vars).collect();
        return PreprocessResult {
            clauses,
            num_vars,
            var_map,
            fixed_vars: Vec::new(),
            bve_stack: Vec::new(),
            stats: PreprocessStats::default(),
        };
    }

    let mut state = PreprocessState::new(num_vars, clauses);
    state.deadline = deadline;
    run_passes(&mut state);
    state.finalize()
}

fn run_passes(state: &mut PreprocessState) {
    if !state.core_reductions() {
        return;
    }

    state.subsumption_eliminate(50_000);
    if state.stats.stopped_at_deadline {
        return;
    }
    state.self_subsuming_resolve(50_000);
    if !state.core_reductions() {
        return;
    }

    state.bounded_variable_eliminate(1000);
    if !state.core_reductions() {
        return;
    }

    state.failed_literal_probe(50_000);
    state.core_reductions();
}

/// Internal mutable state for preprocessing.
struct PreprocessState {
    num_vars: usize,
    /// Active clauses (None = deleted).
    clauses: Vec<Option<Vec<i32>>>,
    /// Variables assigned during preprocessing: var (1-based) → value.
    assigned: HashMap<usize, bool>,
    /// BVE elimination stack for correct variable reconstruction.
    bve_stack: Vec<BveElimination>,
    stats: PreprocessStats,
    /// Stop starting new work after this instant.
    deadline: Option<Instant>,
    /// For each literal (see `slot`), the clauses it is in, in rising order.
    /// A clause that has since been deleted or has lost the literal stays
    /// listed, so every use checks the clause itself.
    occ: Vec<Vec<usize>>,
    /// Every active clause with at most one literal, and possibly some that
    /// have been deleted since.
    short: BTreeSet<usize>,
    #[cfg(test)]
    operations: usize,
    #[cfg(test)]
    expire_after: usize,
}

/// Index of a literal in `PreprocessState::occ`.
#[inline]
fn slot(lit: i32) -> usize {
    2 * lit.unsigned_abs() as usize + usize::from(lit < 0)
}

impl PreprocessState {
    fn new(num_vars: usize, clauses: Vec<Vec<i32>>) -> Self {
        // Drop tautologies: they are always true, and neither self-subsuming
        // resolution nor variable elimination is sound on them.
        let mut stats = PreprocessStats::default();
        let clauses = clauses
            .into_iter()
            .filter(|lits| {
                let mut seen = HashSet::with_capacity(lits.len());
                let tautology = lits.iter().any(|&l| {
                    seen.insert(l);
                    seen.contains(&-l)
                });
                stats.clauses_eliminated += usize::from(tautology);
                !tautology
            })
            .map(Some)
            .collect();
        let mut state = PreprocessState {
            num_vars,
            clauses,
            assigned: HashMap::new(),
            bve_stack: Vec::new(),
            stats,
            deadline: None,
            occ: Vec::new(),
            short: BTreeSet::new(),
            #[cfg(test)]
            operations: 0,
            #[cfg(test)]
            expire_after: usize::MAX,
        };
        for i in 0..state.clauses.len() {
            state.list_clause(i);
        }
        state
    }

    /// Enter clause `i`, the newest, in the occurrence lists and in `short`.
    fn list_clause(&mut self, i: usize) {
        let Some(lits) = &self.clauses[i] else { return };
        for &lit in lits {
            let s = slot(lit);
            if s >= self.occ.len() {
                self.occ.resize_with(s + 1, Vec::new);
            }
            // A literal written twice in the clause is listed once.
            if self.occ[s].last() != Some(&i) {
                self.occ[s].push(i);
            }
        }
        if lits.len() <= 1 {
            self.short.insert(i);
        }
    }

    /// The clauses that may hold `lit`, in rising order.
    fn listed(&self, lit: i32) -> &[usize] {
        self.occ.get(slot(lit)).map_or(&[], Vec::as_slice)
    }

    /// True once the deadline has passed. Records that work was skipped.
    fn expired(&mut self) -> bool {
        #[cfg(test)]
        {
            self.operations += 1;
            if self.operations > self.expire_after {
                self.stats.stopped_at_deadline = true;
                return true;
            }
        }
        match self.deadline {
            Some(d) if Instant::now() >= d => {
                self.stats.stopped_at_deadline = true;
                true
            }
            _ => false,
        }
    }

    /// Return true at a fixpoint, false if interrupted during or before this phase.
    fn core_reductions(&mut self) -> bool {
        while !self.stats.stopped_at_deadline {
            let units = self.unit_propagate();
            if self.stats.stopped_at_deadline {
                return false;
            }
            let pure = self.pure_literal_eliminate();
            if !units && !pure {
                return !self.stats.stopped_at_deadline;
            }
        }
        false
    }

    /// Assign a variable and propagate: remove satisfied clauses, shorten others.
    fn assign_var(&mut self, var: usize, value: bool) {
        self.assigned.insert(var, value);
        let true_lit = if value { var as i32 } else { -(var as i32) };
        let false_lit = -true_lit;

        // Clause satisfied — remove it
        for k in 0..self.listed(true_lit).len() {
            let i = self.listed(true_lit)[k];
            if self.clauses[i].as_ref().is_some_and(|lits| lits.contains(&true_lit)) {
                self.clauses[i] = None;
                self.stats.clauses_eliminated += 1;
            }
        }
        // Remove the false literal from the clauses that are left
        for k in 0..self.listed(false_lit).len() {
            let i = self.listed(false_lit)[k];
            if let Some(lits) = &mut self.clauses[i] {
                let before = lits.len();
                lits.retain(|&l| l != false_lit);
                if lits.len() < before && lits.len() <= 1 {
                    self.short.insert(i);
                }
            }
        }
        self.stats.vars_eliminated += 1;
    }

    /// Unit propagation: find single-literal clauses, assign them, cascade.
    /// Returns true if any assignment was made.
    fn unit_propagate(&mut self) -> bool {
        let mut changed = false;
        loop {
            if self.expired() {
                return changed;
            }
            // The first clause, in clause order, that is a unit on an
            // unassigned variable or is empty. Only clauses in `short` can be.
            let mut unit = None;
            let mut deleted = Vec::new();
            let mut empty = false;
            for &i in &self.short {
                match self.clauses[i].as_deref() {
                    None => deleted.push(i),
                    Some(&[lit]) => {
                        let var = lit.unsigned_abs() as usize;
                        if !self.assigned.contains_key(&var) {
                            unit = Some((var, lit > 0));
                            break;
                        }
                    }
                    Some([]) => {
                        // Empty clause = UNSAT. We can't handle this in DMM preprocessing,
                        // so just stop propagating.
                        empty = true;
                        break;
                    }
                    Some(_) => {}
                }
            }
            for i in deleted {
                self.short.remove(&i);
            }
            if empty {
                return changed;
            }

            match unit {
                Some((var, val)) => {
                    self.assign_var(var, val);
                    self.stats.unit_props += 1;
                    changed = true;
                }
                None => break,
            }
        }
        changed
    }

    /// Pure literal elimination: if a variable appears in only one polarity,
    /// assign it to satisfy all those clauses.
    /// Returns true if any assignment was made.
    fn pure_literal_eliminate(&mut self) -> bool {
        // The variables found here are all assigned, in rising order. Any
        // order gives the same formula: assigning one of them only deletes
        // clauses, which cannot give another of them its other sign back.
        let mut pos = BTreeSet::new();
        let mut neg = BTreeSet::new();

        for clause in self.clauses.iter() {
            if let Some(lits) = clause {
                for &lit in lits {
                    let var = lit.unsigned_abs() as usize;
                    if self.assigned.contains_key(&var) {
                        continue;
                    }
                    if lit > 0 {
                        pos.insert(var);
                    } else {
                        neg.insert(var);
                    }
                }
            }
        }

        let mut changed = false;

        // Variables in pos but not neg → assign true
        for &var in pos.iter() {
            if self.expired() {
                return changed;
            }
            if !neg.contains(&var) && !self.assigned.contains_key(&var) {
                self.assign_var(var, true);
                self.stats.pure_literals += 1;
                changed = true;
            }
        }

        // Variables in neg but not pos → assign false
        for &var in neg.iter() {
            if self.expired() {
                return changed;
            }
            if !pos.contains(&var) && !self.assigned.contains_key(&var) {
                self.assign_var(var, false);
                self.stats.pure_literals += 1;
                changed = true;
            }
        }

        changed
    }

    /// Subsumption elimination: if clause A is a subset of clause B, remove B.
    /// Skipped when the active clause count exceeds `max_clauses`.
    fn subsumption_eliminate(&mut self, max_clauses: usize) {
        let n = self.clauses.len();

        // Collect active clauses sorted by length (shorter first = more likely to subsume)
        let mut indices: Vec<usize> = (0..n)
            .filter(|&i| self.clauses[i].is_some())
            .collect();

        if indices.len() > max_clauses {
            return; // Skip: over the limit
        }

        indices.sort_by_key(|&i| self.clauses[i].as_ref().unwrap().len());

        // Where each clause stands in that order: A may remove only clauses after it.
        let mut place = vec![usize::MAX; n];
        for (at, &i) in indices.iter().enumerate() {
            place[i] = at;
        }

        // For each clause A, remove the later clauses it subsumes. This pass
        // deletes clauses and changes none, so a clause is deleted exactly
        // when this pass removed it.
        for i in 0..indices.len() {
            if self.expired() {
                return;
            }
            let idx_a = indices[i];
            let Some(clause_a) = self.clauses[idx_a].clone() else {
                continue;
            };

            // A clause that A subsumes holds every literal of A, so it is
            // listed under A's rarest literal. The empty clause subsumes all.
            let rarest = clause_a.iter().copied().min_by_key(|&lit| self.listed(lit).len());
            let candidates: Vec<usize> = match rarest {
                Some(lit) => self.listed(lit).to_vec(),
                None => indices[i + 1..].to_vec(),
            };
            for idx_b in candidates {
                if place[idx_b] == usize::MAX || place[idx_b] <= i {
                    continue;
                }
                let Some(clause_b) = &self.clauses[idx_b] else {
                    continue;
                };
                if clause_a.iter().all(|lit| clause_b.contains(lit)) {
                    self.clauses[idx_b] = None;
                    self.stats.subsumptions += 1;
                    self.stats.clauses_eliminated += 1;
                }
            }
        }
    }

    /// Self-subsuming resolution: if resolving clause A with clause B produces
    /// a clause that subsumes B, strengthen B by removing the resolved literal.
    /// Skipped when the active clause count exceeds `max_clauses`.
    fn self_subsuming_resolve(&mut self, max_clauses: usize) {
        let n = self.clauses.len();
        let active = self.clauses.iter().filter(|c| c.is_some()).count();
        if active > max_clauses {
            return;
        }

        let mut changed = true;
        let mut candidates: Vec<usize> = Vec::new();

        while changed {
            changed = false;
            for i in 0..n {
                if self.expired() {
                    return;
                }
                let clause_a = match &self.clauses[i] {
                    Some(c) => c.clone(),
                    None => continue,
                };

                // A clause B that A strengthens holds every literal of A, one
                // of them negated. So B is listed under one sign or the other
                // of whichever literal of A has the fewest such clauses.
                let Some(rarest) = clause_a
                    .iter()
                    .copied()
                    .min_by_key(|&lit| self.listed(lit).len() + self.listed(-lit).len())
                else {
                    continue; // the empty clause strengthens nothing
                };
                candidates.clear();
                candidates.extend_from_slice(self.listed(rarest));
                candidates.extend_from_slice(self.listed(-rarest));
                candidates.sort_unstable();
                candidates.dedup();

                for &j in &candidates {
                    if i == j {
                        continue;
                    }
                    let Some(clause_b) = &self.clauses[j] else {
                        continue;
                    };

                    // Find if there's exactly one literal l in A where -l is in B,
                    // and all other literals of A are in B.
                    if let Some(resolved_lit) = self.find_self_subsumption(&clause_a, clause_b) {
                        // Strengthen B by removing -resolved_lit
                        if let Some(ref mut lits) = self.clauses[j] {
                            lits.retain(|&l| l != -resolved_lit);
                            if lits.len() <= 1 {
                                self.short.insert(j);
                            }
                            self.stats.self_subsumptions += 1;
                            changed = true;
                        }
                    }
                }
            }
        }
    }

    /// Check if resolving A with B on some literal produces a resolvent that subsumes B.
    /// Returns the literal from A to resolve on, if self-subsumption applies.
    fn find_self_subsumption(&self, clause_a: &[i32], clause_b: &[i32]) -> Option<i32> {
        // For self-subsuming resolution: all lits of A must appear in B except exactly one,
        // and that one's negation must appear in B.
        let mut mismatches = 0;
        let mut resolved_lit = 0;

        for &lit_a in clause_a {
            if clause_b.contains(&lit_a) {
                // Good, literal matches
            } else if clause_b.contains(&(-lit_a)) {
                // This literal resolves
                mismatches += 1;
                resolved_lit = lit_a;
                if mismatches > 1 {
                    return None;
                }
            } else {
                // Literal not in B at all
                return None;
            }
        }

        // A tautological parent cannot justify deleting the opposite literal.
        if mismatches == 1 && !clause_a.contains(&-resolved_lit) {
            Some(resolved_lit)
        } else {
            None
        }
    }

    /// Bounded Variable Elimination (BVE): resolve out variables where the
    /// number of resolvents doesn't exceed the number of removed clauses.
    ///
    /// Skips variables where `pos_count * neg_count > resolvent_cap` to
    /// avoid O(n²) blowup on high-occurrence variables (e.g., in structured
    /// instances with 500K+ clauses).
    fn bounded_variable_eliminate(&mut self, resolvent_cap: usize) {
        // Build occurrence counts in one pass instead of per-variable scans
        let mut pos_count: Vec<usize> = vec![0; self.num_vars + 1];
        let mut neg_count: Vec<usize> = vec![0; self.num_vars + 1];
        for clause in &self.clauses {
            if let Some(lits) = clause {
                for &lit in lits {
                    let var = lit.unsigned_abs() as usize;
                    if lit > 0 {
                        pos_count[var] += 1;
                    } else {
                        neg_count[var] += 1;
                    }
                }
            }
        }

        let mut candidates: Vec<usize> = (1..=self.num_vars)
            .filter(|&v| !self.assigned.contains_key(&v))
            .filter(|&v| {
                let product = pos_count[v].saturating_mul(neg_count[v]);
                product > 0 && product <= resolvent_cap
            })
            .collect();

        // Sort by occurrence count (least-occurring first = most likely to reduce)
        candidates.sort_by_key(|&var| pos_count[var] + neg_count[var]);

        for var in candidates {
            if self.expired() {
                return;
            }
            if self.assigned.contains_key(&var) {
                continue;
            }

            let pos_lit = var as i32;
            let neg_lit = -(var as i32);

            // Collect clause indices containing this variable, in clause order
            let holding = |lit: i32| -> Vec<usize> {
                self.listed(lit)
                    .iter()
                    .copied()
                    .filter(|&i| self.clauses[i].as_ref().is_some_and(|lits| lits.contains(&lit)))
                    .collect()
            };
            let pos_clauses = holding(pos_lit);
            let neg_clauses = holding(neg_lit);

            if pos_clauses.is_empty() || neg_clauses.is_empty() {
                // Pure literal — should have been caught already, but handle anyway
                continue;
            }
            // Earlier eliminations can increase a later candidate's occurrence counts.
            if pos_clauses.len().saturating_mul(neg_clauses.len()) > resolvent_cap {
                continue;
            }

            // A clause containing both polarities would resolve with itself.
            if pos_clauses.iter().any(|&i| self.clauses[i].as_ref().unwrap().contains(&neg_lit)) {
                continue;
            }

            // Generate all resolvents
            let mut resolvents: Vec<Vec<i32>> = Vec::new();
            let mut _tautology_count = 0;

            for &pi in &pos_clauses {
                let pc = self.clauses[pi].as_ref().unwrap();
                for &ni in &neg_clauses {
                    let nc = self.clauses[ni].as_ref().unwrap();

                    // Resolve: combine both clauses, remove var and -var
                    let mut resolvent: Vec<i32> = Vec::new();
                    let mut is_tautology = false;

                    for &lit in pc.iter().chain(nc.iter()) {
                        let v = lit.unsigned_abs() as usize;
                        if v == var {
                            continue;
                        }
                        if resolvent.contains(&(-lit)) {
                            is_tautology = true;
                            break;
                        }
                        if !resolvent.contains(&lit) {
                            resolvent.push(lit);
                        }
                    }

                    if is_tautology {
                        _tautology_count += 1;
                    } else {
                        resolvents.push(resolvent);
                    }
                }
            }

            let removed = pos_clauses.len() + neg_clauses.len();
            let added = resolvents.len();

            // Only eliminate if we don't increase clause count
            if added <= removed {
                // Save original clauses for reconstruction before removing them
                let mut original_clauses = Vec::new();
                for &idx in pos_clauses.iter().chain(neg_clauses.iter()) {
                    original_clauses.push(self.clauses[idx].as_ref().unwrap().clone());
                }
                self.bve_stack.push(BveElimination {
                    var,
                    original_clauses,
                });

                // Remove original clauses
                for &idx in pos_clauses.iter().chain(neg_clauses.iter()) {
                    self.clauses[idx] = None;
                    self.stats.clauses_eliminated += 1;
                    // Advance the test clock inside the atomic commit, without polling it.
                    #[cfg(test)]
                    {
                        self.operations += 1;
                        assert_eq!(self.bve_stack.last().unwrap().var, var);
                    }
                }

                // Add resolvents
                for r in resolvents {
                    self.clauses.push(Some(r));
                    self.list_clause(self.clauses.len() - 1);
                }

                self.stats.bve_eliminations += 1;
                self.stats.vars_eliminated += 1;
                // Mark as eliminated (actual value determined during reconstruction)
                self.assigned.insert(var, false);
            }
        }
    }

    #[allow(dead_code)]
    fn count_occurrences(&self, var: usize) -> usize {
        let lit_pos = var as i32;
        let lit_neg = -(var as i32);
        self.clauses.iter()
            .filter_map(|c| c.as_ref())
            .filter(|lits| lits.contains(&lit_pos) || lits.contains(&lit_neg))
            .count()
    }

    /// Failed literal probing: for each unassigned variable, tentatively assign
    /// it and run unit propagation. If both polarities lead to the same forced
    /// assignment of another variable, that assignment is implied.
    /// If one polarity leads to a conflict, the other polarity is forced.
    ///
    /// Skipped when the active clause count exceeds `max_clauses`. A probe
    /// costs what its propagation touches, so a formula in which every
    /// assignment forces many others can still take long; the deadline covers that.
    fn failed_literal_probe(&mut self, max_clauses: usize) {
        let active_clauses = self.clauses.iter().filter(|c| c.is_some()).count();
        if active_clauses > max_clauses {
            return;
        }

        let unassigned: Vec<usize> = (1..=self.num_vars)
            .filter(|v| !self.assigned.contains_key(v))
            .collect();

        for var in unassigned {
            if self.expired() {
                return;
            }
            if self.assigned.contains_key(&var) {
                continue; // May have been assigned by a previous probe
            }

            // Try positive assignment
            let pos_result = self.probe_assignment(var, true);
            // Try negative assignment
            let neg_result = self.probe_assignment(var, false);

            match (pos_result, neg_result) {
                (ProbeResult::Conflict, ProbeResult::Conflict) => {
                    // Both polarities conflict — formula is UNSAT.
                    // Can't do anything useful here for DMM, skip.
                }
                (ProbeResult::Conflict, _) => {
                    // Positive assignment fails → variable must be false
                    self.assign_var(var, false);
                    self.stats.failed_literals += 1;
                }
                (_, ProbeResult::Conflict) => {
                    // Negative assignment fails → variable must be true
                    self.assign_var(var, true);
                    self.stats.failed_literals += 1;
                }
                (ProbeResult::Forced(pos_implied), ProbeResult::Forced(neg_implied)) => {
                    // Find common forced assignments
                    let mut pos_implied: Vec<(usize, bool)> = pos_implied.into_iter().collect();
                    pos_implied.sort_unstable();
                    for (ivar, ival) in pos_implied {
                        if neg_implied.get(&ivar) == Some(&ival) {
                            if !self.assigned.contains_key(&ivar) {
                                self.assign_var(ivar, ival);
                                self.stats.failed_literals += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    /// What unit propagation gives after assigning a variable, on the formula
    /// as it stands and without changing it: a conflict, or every assignment
    /// that follows (the variable's own included).
    ///
    /// The clauses that an assignment can make unit or empty are the ones
    /// holding its false literal. The order in which the forced assignments
    /// are taken differs from a walk over all clauses, and the result does
    /// not: propagation reaches the same set, or a conflict, in any order.
    fn probe_assignment(&self, var: usize, value: bool) -> ProbeResult {
        let mut sim_assigned: HashMap<usize, bool> = HashMap::new();
        let mut queue: Vec<(usize, bool)> = vec![(var, value)];

        while let Some((v, val)) = queue.pop() {
            if let Some(&existing) = sim_assigned.get(&v) {
                if existing != val {
                    return ProbeResult::Conflict;
                }
                continue;
            }
            // Clauses that were unit or empty before the probe take part from
            // the first assignment on.
            let first = sim_assigned.is_empty();
            sim_assigned.insert(v, val);

            let true_lit = if val { v as i32 } else { -(v as i32) };
            let false_lit = -true_lit;

            let before = if first { Some(self.short.iter()) } else { None };
            for &i in before.into_iter().flatten().chain(self.listed(false_lit)) {
                let Some(lits) = &self.clauses[i] else {
                    continue;
                };
                // What is left of the clause under the assignments so far.
                let mut satisfied = false;
                let mut open = 0;
                let mut last_open = 0;
                for &lit in lits {
                    match sim_assigned.get(&(lit.unsigned_abs() as usize)) {
                        Some(&is_true) if is_true == (lit > 0) => {
                            satisfied = true;
                            break;
                        }
                        Some(_) => {}
                        None => {
                            open += 1;
                            last_open = lit;
                        }
                    }
                }
                if satisfied {
                    continue;
                }
                if open == 0 {
                    return ProbeResult::Conflict;
                }
                if open == 1 {
                    queue.push((last_open.unsigned_abs() as usize, last_open > 0));
                }
            }
        }

        ProbeResult::Forced(sim_assigned)
    }

    /// Build the final PreprocessResult with compacted variable numbering.
    fn finalize(self) -> PreprocessResult {
        // Collect remaining active clauses
        let active_clauses: Vec<Vec<i32>> = self.clauses.into_iter()
            .filter_map(|c| c)
            .collect();

        // Find all variables still in the formula
        let mut active_vars: HashSet<usize> = HashSet::new();
        for clause in &active_clauses {
            for &lit in clause {
                active_vars.insert(lit.unsigned_abs() as usize);
            }
        }

        // Create compact variable mapping: old (1-based) → new (1-based)
        let mut sorted_vars: Vec<usize> = active_vars.into_iter().collect();
        sorted_vars.sort();

        let mut old_to_new: HashMap<usize, usize> = HashMap::new();
        let mut var_map: Vec<usize> = Vec::new(); // new_idx (0-based) → old_var (1-based)
        for (new_idx, &old_var) in sorted_vars.iter().enumerate() {
            old_to_new.insert(old_var, new_idx + 1);
            var_map.push(old_var);
        }

        // Remap clauses to new variable numbering
        let remapped_clauses: Vec<Vec<i32>> = active_clauses.iter()
            .map(|clause| {
                clause.iter().map(|&lit| {
                    let var = lit.unsigned_abs() as usize;
                    let new_var = old_to_new[&var] as i32;
                    if lit > 0 { new_var } else { -new_var }
                }).collect()
            })
            .collect();

        let new_num_vars = sorted_vars.len();

        // BVE-eliminated vars are reconstructed via bve_stack, not fixed_vars
        let bve_vars: HashSet<usize> = self.bve_stack.iter().map(|e| e.var).collect();
        let fixed_vars: Vec<(usize, bool)> = self.assigned.into_iter()
            .filter(|(var, _)| !bve_vars.contains(var))
            .collect();

        let mut stats = self.stats;
        stats.vars_eliminated = self.num_vars - new_num_vars;
        // clauses_eliminated already tracked incrementally

        PreprocessResult {
            clauses: remapped_clauses,
            num_vars: new_num_vars,
            var_map,
            fixed_vars,
            bve_stack: self.bve_stack,
            stats,
        }
    }
}

enum ProbeResult {
    Conflict,
    Forced(HashMap<usize, bool>),
}

#[cfg(test)]
mod tests {
    use super::*;

    // ========================================================================
    // Helper: verify that a formula is satisfiable by the given assignment.
    // ========================================================================
    fn verify_assignment(clauses: &[Vec<i32>], assignment: &[bool]) -> bool {
        clauses.iter().all(|clause| {
            clause.iter().any(|&lit| {
                let var_idx = (lit.unsigned_abs() as usize) - 1;
                let val = assignment[var_idx];
                (lit > 0 && val) || (lit < 0 && !val)
            })
        })
    }

    fn check_reduction(n: usize, original: &[Vec<i32>], result: &PreprocessResult) {
        fn assignments(n: usize) -> impl Iterator<Item = Vec<bool>> {
            (0..1usize << n).map(move |bits| (0..n).map(|i| bits & (1 << i) != 0).collect())
        }

        assert_eq!(result.num_vars, result.var_map.len());
        assert_eq!(result.stats.bve_eliminations, result.bve_stack.len());
        let mut seen = HashSet::new();
        for &v in result.var_map.iter()
            .chain(result.fixed_vars.iter().map(|(v, _)| v))
            .chain(result.bve_stack.iter().map(|e| &e.var))
        {
            assert!((1..=n).contains(&v) && seen.insert(v), "invalid variable {v}");
        }
        for elim in &result.bve_stack {
            for pivot in [elim.var as i32, -(elim.var as i32)] {
                assert!(elim.original_clauses.iter().any(|c| c.contains(&pivot)));
            }
        }

        let mut reduced_sat = false;
        for model in assignments(result.num_vars) {
            if verify_assignment(&result.clauses, &model) {
                reduced_sat = true;
                let full = result.reconstruct_assignment(&model, n);
                assert!(verify_assignment(original, &full), "{original:?}: {model:?} -> {full:?}");
            }
        }
        assert_eq!(reduced_sat, assignments(n).any(|m| verify_assignment(original, &m)),
            "{original:?} -> {:?}", result.clauses);
    }

    #[test]
    fn expired_pipeline_starts_no_more_passes() {
        let clauses = vec![vec![1]];
        let mut state = PreprocessState::new(1, clauses.clone());
        state.expire_after = 0;
        run_passes(&mut state);
        assert_eq!(state.operations, 1);
        check_reduction(1, &clauses, &state.finalize());
    }

    fn sweep_deadlines(
        n: usize,
        clauses: Vec<Vec<i32>>,
        pass: impl Fn(&mut PreprocessState),
    ) -> Vec<PreprocessResult> {
        let mut baseline = PreprocessState::new(n, clauses.clone());
        pass(&mut baseline);
        let end = baseline.operations;
        assert!(end > 0);
        (0..=end)
            .map(|k| {
                let mut state = PreprocessState::new(n, clauses.clone());
                state.expire_after = k;
                pass(&mut state);
                assert_eq!(state.stats.stopped_at_deadline, k < end, "k={k}/{end}");
                let mut active: Vec<_> = state.clauses.iter().flatten().flatten()
                    .map(|lit| lit.unsigned_abs() as usize)
                    .collect();
                active.sort_unstable();
                active.dedup();
                let assigned = state.assigned.len();
                let result = state.finalize();
                assert_eq!(result.var_map, active, "k={k}/{end}");
                assert_eq!(result.fixed_vars.len() + result.bve_stack.len(), assigned);
                check_reduction(n, &clauses, &result);
                result
            })
            .collect()
    }

    #[test]
    fn deadline_at_every_pipeline_checkpoint() {
        let chain = sweep_deadlines(3, vec![vec![1], vec![-1, 2], vec![-2, 3]], run_passes);
        assert_eq!(chain[1].stats.unit_props, 1);
        sweep_deadlines(2, vec![vec![1], vec![-1], vec![2]], run_passes);

        let pure = sweep_deadlines(4, vec![vec![1, 2], vec![-3, -4]], run_passes);
        assert_eq!(pure[2].stats.pure_literals, 1);
        assert_eq!(pure[4].stats.pure_literals, 3);

        let cycle = vec![vec![2], vec![1, 3], vec![-1, 4], vec![-3, 5], vec![-4, -5]];
        let results = sweep_deadlines(5, cycle, run_passes);
        let partial = results.iter().find(|r| r.bve_stack.len() == 1).unwrap();
        assert_eq!(partial.fixed_vars, [(2, true)]);
        assert_eq!(partial.var_map, [3, 4, 5]);
        assert_eq!(results.last().unwrap().bve_stack.len(), 3);
    }

    #[test]
    fn deadline_during_clause_simplification_and_probing() {
        let duplicate = vec![vec![1, 2], vec![1, 2], vec![-1, 3], vec![-1, 3]];
        let results = sweep_deadlines(3, duplicate, |s| s.subsumption_eliminate(4));
        assert_eq!(results[1].stats.subsumptions, 1);
        assert_eq!(results.last().unwrap().stats.subsumptions, 2);

        let forced = vec![vec![1, 2], vec![1, -2], vec![-3, 4], vec![-3, -4]];
        let results = sweep_deadlines(4, forced.clone(), |s| s.self_subsuming_resolve(4));
        assert_eq!(results[1].stats.self_subsumptions, 1);
        assert_eq!(results.last().unwrap().stats.self_subsumptions, 2);
        let results = sweep_deadlines(4, forced, |s| s.failed_literal_probe(4));
        assert_eq!(results[1].stats.failed_literals, 1);
        assert_eq!(results.last().unwrap().stats.failed_literals, 2);

        let unsat = vec![vec![1, 2], vec![1, -2], vec![-1, 2], vec![-1, -2]];
        sweep_deadlines(2, unsat, |s| s.failed_literal_probe(4));
        sweep_deadlines(2, vec![vec![1, 2], vec![-1, 2]], |s| s.failed_literal_probe(2));
    }

    #[test]
    fn deadline_during_bve_commits_whole_pivots() {
        let cycle = vec![vec![1, 2], vec![-1, 3], vec![-2, 4], vec![-3, -4]];
        let results = sweep_deadlines(4, cycle.clone(), |s| s.bounded_variable_eliminate(1));
        assert!(results[0].bve_stack.is_empty());
        // Each pivot takes one poll and two removals. Expiry during either
        // removal must leave the saved parents and the new resolvent intact.
        for result in &results[1..=3] {
            assert_eq!(result.bve_stack.len(), 1);
            assert_eq!(result.bve_stack[0].original_clauses, cycle[..2]);
            assert_eq!(result.var_map, [2, 3, 4]);
            assert_eq!(result.clauses, [vec![-1, 3], vec![-2, -3], vec![1, 2]]);
        }
        for result in &results[4..=6] {
            assert_eq!(result.bve_stack.len(), 2);
            assert_eq!(result.bve_stack[1].original_clauses, [vec![2, 3], vec![-2, 4]]);
            assert_eq!(result.var_map, [3, 4]);
        }
        assert_eq!(results.last().unwrap().bve_stack.len(), 3);
    }

    #[test]
    fn bve_must_not_resolve_a_clause_with_itself() {
        sweep_deadlines(1, vec![vec![1, -1]], run_passes);
    }

    #[test]
    fn tautological_parent_cannot_strengthen_another_clause() {
        sweep_deadlines(1, vec![vec![1, -1], vec![1]], |s| s.self_subsuming_resolve(2));
    }

    #[test]
    fn preprocessing_clause_limits() {
        let clauses = vec![vec![1], vec![-1, 2]];
        for cap in 0..=2 {
            let result = preprocess_limited(2, clauses.clone(), None, cap);
            assert_eq!(result.stats.unit_props, if cap < 2 { 0 } else { 2 });
            check_reduction(2, &clauses, &result);
        }

        // One deleted clause must not count against any active-clause limit.
        for cap in 0..=2 {
            let clauses = vec![vec![3], vec![1, 2], vec![1, 2]];
            let mut state = PreprocessState::new(3, clauses.clone());
            state.unit_propagate();
            state.subsumption_eliminate(cap);
            assert_eq!(state.stats.subsumptions, usize::from(cap == 2));
            check_reduction(3, &clauses, &state.finalize());

            let clauses = vec![vec![3], vec![1, 2], vec![1, -2]];
            let mut state = PreprocessState::new(3, clauses.clone());
            state.unit_propagate();
            state.self_subsuming_resolve(cap);
            assert_eq!(state.stats.self_subsumptions, usize::from(cap == 2));
            check_reduction(3, &clauses, &state.finalize());

            let mut state = PreprocessState::new(3, clauses.clone());
            state.unit_propagate();
            state.failed_literal_probe(cap);
            assert_eq!(state.stats.failed_literals, usize::from(cap == 2));
            check_reduction(3, &clauses, &state.finalize());
        }
    }

    #[test]
    fn bve_pair_and_growth_limits() {
        let clauses = vec![vec![1, 3], vec![-1, 3], vec![2, 3], vec![2, 4], vec![-2, 4]];
        for cap in 0..=2 {
            let mut state = PreprocessState::new(4, clauses.clone());
            state.bounded_variable_eliminate(cap);
            assert_eq!(state.bve_stack.len(), cap);
            check_reduction(4, &clauses, &state.finalize());
        }

        // Six non-tautological resolvents would replace only five clauses.
        let clauses = vec![vec![1, 2], vec![1, 3], vec![-1, 2], vec![-1, 3], vec![-1, 2, 3]];
        let mut state = PreprocessState::new(3, clauses.clone());
        state.bounded_variable_eliminate(6);
        assert!(state.bve_stack.is_empty());
        check_reduction(3, &clauses, &state.finalize());
    }

    #[test]
    fn bve_rechecks_pair_limit_after_elimination() {
        // Both products start at two. Eliminating 1 raises the product for 2 to three.
        let clauses = vec![vec![1, 2], vec![-1, 3], vec![-1, 4], vec![2, 3], vec![-2, 4]];
        let mut state = PreprocessState::new(4, clauses.clone());
        state.bounded_variable_eliminate(2);
        assert_eq!(state.bve_stack.len(), 1);
        assert_eq!(state.bve_stack[0].var, 1);
        check_reduction(4, &clauses, &state.finalize());
    }

    /// The critical correctness test: preprocess, then verify the reconstructed
    /// assignment satisfies the ORIGINAL formula.
    fn assert_preprocess_preserves_sat(num_vars: usize, clauses: Vec<Vec<i32>>, known_solution: &[bool]) {
        assert!(
            verify_assignment(&clauses, known_solution),
            "Bug in test: known_solution doesn't satisfy the original formula"
        );

        let result = preprocess(num_vars, clauses.clone());

        if result.num_vars == 0 {
            // Fully solved by preprocessing
            let full = result.reconstruct_assignment(&[], num_vars);
            assert!(
                verify_assignment(&clauses, &full),
                "Preprocessing solved formula but reconstructed assignment is WRONG!\n\
                 Assignment: {:?}\nOriginal clauses: {:?}",
                full, clauses
            );
            return;
        }

        // Find a satisfying assignment for the reduced formula by trying
        // all 2^n combinations (only feasible for small test formulas)
        let mut found = false;
        for bits in 0..(1u64 << result.num_vars) {
            let reduced_assignment: Vec<bool> = (0..result.num_vars)
                .map(|i| (bits >> i) & 1 == 1)
                .collect();

            // Check if this assignment satisfies the reduced formula
            if verify_assignment(&result.clauses, &reduced_assignment) {
                // Reconstruct and verify against ORIGINAL
                let full = result.reconstruct_assignment(&reduced_assignment, num_vars);
                assert!(
                    verify_assignment(&clauses, &full),
                    "Reduced formula is SAT but reconstructed assignment FAILS on original!\n\
                     Reduced assignment: {:?}\nFull assignment: {:?}\n\
                     Original clauses: {:?}\nReduced clauses: {:?}\n\
                     Fixed vars: {:?}\nBVE stack len: {}",
                    reduced_assignment, full, clauses, result.clauses,
                    result.fixed_vars, result.bve_stack.len()
                );
                found = true;
                break;
            }
        }

        assert!(
            found,
            "Reduced formula is UNSAT but original was SAT! Preprocessing broke equisatisfiability.\n\
             Original ({} vars, {} clauses) → Reduced ({} vars, {} clauses)\n\
             Stats: {:?}",
            num_vars, clauses.len(), result.num_vars, result.clauses.len(), result.stats
        );
    }

    // ========================================================================
    // Simple pseudo-random number generator for deterministic test generation
    // ========================================================================
    struct TestRng(u64);
    impl TestRng {
        fn new(seed: u64) -> Self { TestRng(seed) }
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn next_range(&mut self, max: u64) -> u64 {
            self.next() % max
        }
    }

    /// Generate a random SAT formula with a planted solution.
    /// Every clause is guaranteed to be satisfied by `solution`.
    fn generate_planted_sat(
        num_vars: usize,
        num_clauses: usize,
        clause_width: usize,
        seed: u64,
    ) -> (Vec<Vec<i32>>, Vec<bool>) {
        let mut rng = TestRng::new(seed);
        let solution: Vec<bool> = (0..num_vars).map(|_| rng.next() % 2 == 0).collect();
        let mut clauses = Vec::new();

        for _ in 0..num_clauses {
            let mut clause = Vec::new();
            let mut used_vars = HashSet::new();

            while clause.len() < clause_width {
                let var = (rng.next_range(num_vars as u64) as usize) + 1;
                if used_vars.contains(&var) {
                    continue;
                }
                used_vars.insert(var);

                // At least one literal must be satisfied; for robustness
                // make each literal independently random but ensure at least one is true
                let positive = rng.next() % 2 == 0;
                let lit = if positive { var as i32 } else { -(var as i32) };
                clause.push(lit);
            }

            // Ensure clause is satisfied: if no literal matches solution, flip one
            let satisfied = clause.iter().any(|&lit| {
                let v = (lit.unsigned_abs() as usize) - 1;
                (lit > 0 && solution[v]) || (lit < 0 && !solution[v])
            });
            if !satisfied {
                // Flip the first literal to match solution
                let var = clause[0].unsigned_abs() as usize;
                clause[0] = if solution[var - 1] { var as i32 } else { -(var as i32) };
            }

            clauses.push(clause);
        }

        (clauses, solution)
    }

    // ========================================================================
    // Unit tests for individual techniques
    // ========================================================================

    #[test]
    fn test_unit_propagation_basic() {
        let clauses = vec![
            vec![1],           // unit: x1 = true
            vec![1, 2, 3],    // satisfied by x1
            vec![-1, 2],      // becomes [2] → unit: x2 = true
            vec![-2, 3],      // becomes [3] → unit: x3 = true
        ];
        let result = preprocess(3, clauses);
        assert_eq!(result.num_vars, 0);
        assert_eq!(result.clauses.len(), 0);
        assert!(result.stats.unit_props >= 1);
    }

    #[test]
    fn test_unit_propagation_correctness() {
        let clauses = vec![
            vec![1],
            vec![1, 2, 3],
            vec![-1, 2],
            vec![-2, 3],
        ];
        assert_preprocess_preserves_sat(3, clauses, &[true, true, true]);
    }

    #[test]
    fn test_pure_literal_basic() {
        let clauses = vec![
            vec![1, 2, 3],
            vec![1, -2, -3],
            vec![1, -2, 3],
        ];
        let result = preprocess(3, clauses);
        assert_eq!(result.clauses.len(), 0);
        assert!(result.stats.pure_literals >= 1);
    }

    #[test]
    fn test_pure_literal_correctness() {
        let clauses = vec![
            vec![1, 2, 3],
            vec![1, -2, -3],
            vec![1, -2, 3],
        ];
        assert_preprocess_preserves_sat(3, clauses, &[true, false, true]);
    }

    #[test]
    fn test_subsumption_fires() {
        let clauses = vec![
            vec![1, 2],
            vec![1, 2, 3],
            vec![-1, 3],
            vec![-1, -2],
            vec![1, -3],
        ];
        let result = preprocess(3, clauses);
        assert!(result.stats.subsumptions >= 1);
    }

    #[test]
    fn test_subsumption_correctness() {
        // [1,2] subsumes [1,2,3]. Need solution satisfying all 5 clauses.
        // x1=true, x2=false, x3=true: [1,2]→T, [1,2,3]→T, [-1,3]→T, [-1,-2]→T, [1,-3]→T(x1)
        let clauses = vec![
            vec![1, 2],
            vec![1, 2, 3],
            vec![-1, 3],
            vec![-1, -2],
            vec![1, -3],
        ];
        assert_preprocess_preserves_sat(3, clauses, &[true, false, true]);
    }

    #[test]
    fn test_self_subsuming_resolution_correctness() {
        let clauses = vec![
            vec![1, 2],
            vec![-1, 2, 3],
            vec![-2, -3],
            vec![1, -3],
        ];
        assert_preprocess_preserves_sat(3, clauses, &[true, true, false]);
    }

    #[test]
    fn test_bve_correctness() {
        // Variable 3 appears in exactly 2 clauses: [1, 3] and [2, -3]
        // Resolving: [1, 2]
        let clauses = vec![
            vec![1, 3],
            vec![2, -3],
        ];
        assert_preprocess_preserves_sat(3, clauses, &[true, true, true]);
    }

    #[test]
    fn test_bve_reconstruction_needs_true() {
        // After BVE resolves out var 3, the original clauses require x3=true
        // to satisfy [3, -1] when x1=true.
        let clauses = vec![
            vec![1, 3],     // sat by x1=true OR x3=true
            vec![-1, -3],   // sat by x1=false OR x3=false
            vec![1, -2],    // sat by x1=true
            vec![2, -1],    // sat by x2=true OR x1=false
        ];
        assert_preprocess_preserves_sat(3, clauses, &[true, true, false]);
    }

    #[test]
    fn test_bve_reconstruction_needs_false() {
        // BVE resolves out var 2; reconstruction must find x2 value
        let clauses = vec![
            vec![1, -2],
            vec![-1, 2],
        ];
        // Solution: x1=true, x2=true satisfies both clauses
        // (x1=true→clause1 SAT, x2=true→clause2 SAT)
        assert_preprocess_preserves_sat(2, clauses, &[true, true]);
    }

    #[test]
    fn test_failed_literal_correctness() {
        let clauses = vec![
            vec![1, 2],
            vec![-2, 3],
            vec![-1, -3],
            vec![2, 3],
        ];
        assert_preprocess_preserves_sat(3, clauses, &[false, true, true]);
    }

    // ========================================================================
    // Edge cases
    // ========================================================================

    #[test]
    fn test_deadline_in_the_past_leaves_formula_unreduced() {
        // A unit clause that would normally propagate and remove everything.
        let clauses = vec![vec![1], vec![-1, 2], vec![-2, 3]];
        let past = Instant::now();
        let result = preprocess_with_deadline(3, clauses.clone(), Some(past));
        assert!(result.stats.stopped_at_deadline);
        assert_eq!(result.num_vars, 3);
        assert_eq!(result.clauses.len(), 3);
        check_reduction(3, &clauses, &result);
        // The same formula with no deadline is solved outright.
        let full = preprocess(3, clauses);
        assert!(!full.stats.stopped_at_deadline);
        assert_eq!(full.num_vars, 0);
    }

    #[test]
    fn test_deadline_result_still_reconstructs_a_model() {
        let (clauses, solution) = generate_planted_sat(40, 150, 3, 7);
        let result = preprocess_with_deadline(40, clauses.clone(), Some(Instant::now()));
        // Unreduced: variables map one to one, so the planted model carries over.
        let reduced: Vec<bool> = result.var_map.iter().map(|&v| solution[v - 1]).collect();
        let full = result.reconstruct_assignment(&reduced, 40);
        assert!(verify_assignment(&clauses, &full));
    }

    #[test]
    fn test_empty_formula() {
        let result = preprocess(0, vec![]);
        assert_eq!(result.num_vars, 0);
        assert_eq!(result.clauses.len(), 0);
    }

    #[test]
    fn test_single_clause() {
        let clauses = vec![vec![1, -2, 3]];
        assert_preprocess_preserves_sat(3, clauses, &[true, false, true]);
    }

    #[test]
    fn test_all_unit_clauses() {
        let clauses = vec![vec![1], vec![-2], vec![3], vec![-4]];
        let result = preprocess(4, clauses.clone());
        assert_eq!(result.num_vars, 0);
        assert_preprocess_preserves_sat(4, clauses, &[true, false, true, false]);
    }

    #[test]
    fn test_duplicate_literals_in_clause() {
        // Clause with duplicate literals (malformed but shouldn't crash)
        let clauses = vec![
            vec![1, 1, 2],
            vec![-1, 3],
            vec![-2, -3],
        ];
        let result = preprocess(3, clauses);
        // Should not panic; result should be valid
        assert!(result.num_vars <= 3);
    }

    #[test]
    fn test_tautological_clause() {
        // Clause [1, -1, 2] is a tautology (always true)
        // Preprocessing should handle this without breaking
        let clauses = vec![
            vec![1, -1, 2],  // tautology
            vec![-2, 3],
            vec![2, -3],
        ];
        assert_preprocess_preserves_sat(3, clauses, &[true, true, true]);
    }

    #[test]
    fn test_preprocessing_idempotent() {
        let clauses = vec![
            vec![1, 2, 3],
            vec![-1, 2],
            vec![1, -2, 3],
        ];
        let result1 = preprocess(3, clauses.clone());
        let result2 = preprocess(result1.num_vars, result1.clauses.clone());
        assert_eq!(result1.num_vars, result2.num_vars);
        assert_eq!(result1.clauses.len(), result2.clauses.len());
    }

    #[test]
    fn test_2sat_formula() {
        // x1=true,x2=true,x3=false: [1,2]→T, [-1,3]→needs x3=T! Wrong.
        // x1=true,x2=false,x3=true: [1,2]→T(x1), [-1,3]→T(x3), [-2,-3]→T(x2=F), [1,-3]→T(x1), [2,3]→T(x3)
        let clauses = vec![
            vec![1, 2],
            vec![-1, 3],
            vec![-2, -3],
            vec![1, -3],
            vec![2, 3],
        ];
        assert_preprocess_preserves_sat(3, clauses, &[true, false, true]);
    }

    #[test]
    fn test_large_clause_width() {
        // 5-SAT clause
        let clauses = vec![
            vec![1, 2, 3, 4, 5],
            vec![-1, -2, -3, -4, -5],
            vec![1, -2, 3, -4, 5],
        ];
        assert_preprocess_preserves_sat(5, clauses, &[true, false, true, false, true]);
    }

    // ========================================================================
    // Randomized correctness tests (planted SAT instances)
    // ========================================================================

    #[test]
    fn test_planted_sat_10vars_3sat_seed1() {
        let (clauses, solution) = generate_planted_sat(10, 30, 3, 12345);
        assert_preprocess_preserves_sat(10, clauses, &solution);
    }

    #[test]
    fn test_planted_sat_10vars_3sat_seed2() {
        let (clauses, solution) = generate_planted_sat(10, 30, 3, 67890);
        assert_preprocess_preserves_sat(10, clauses, &solution);
    }

    #[test]
    fn test_planted_sat_10vars_3sat_seed3() {
        let (clauses, solution) = generate_planted_sat(10, 30, 3, 11111);
        assert_preprocess_preserves_sat(10, clauses, &solution);
    }

    #[test]
    fn test_planted_sat_20vars_3sat() {
        let (clauses, solution) = generate_planted_sat(20, 80, 3, 54321);
        assert_preprocess_preserves_sat(20, clauses, &solution);
    }

    #[test]
    fn test_planted_sat_15vars_near_threshold() {
        // α ≈ 4.27 is the hardness peak for 3-SAT
        let (clauses, solution) = generate_planted_sat(15, 64, 3, 99999);
        assert_preprocess_preserves_sat(15, clauses, &solution);
    }

    #[test]
    fn test_planted_sat_overconstrained() {
        // High clause-to-variable ratio (α ≈ 6)
        let (clauses, solution) = generate_planted_sat(10, 60, 3, 77777);
        assert_preprocess_preserves_sat(10, clauses, &solution);
    }

    #[test]
    fn test_planted_sat_underconstrained() {
        // Low clause-to-variable ratio (α ≈ 2) — lots of preprocessing expected
        let (clauses, solution) = generate_planted_sat(10, 20, 3, 33333);
        assert_preprocess_preserves_sat(10, clauses, &solution);
    }

    #[test]
    fn test_planted_sat_2sat() {
        let (clauses, solution) = generate_planted_sat(10, 30, 2, 44444);
        assert_preprocess_preserves_sat(10, clauses, &solution);
    }

    #[test]
    fn test_planted_sat_4sat() {
        let (clauses, solution) = generate_planted_sat(10, 40, 4, 55555);
        assert_preprocess_preserves_sat(10, clauses, &solution);
    }

    // ========================================================================
    // Fuzz-style: many random instances with different seeds
    // ========================================================================

    #[test]
    fn test_fuzz_preprocessing_correctness() {
        // Run 50 random planted-SAT instances through preprocessing
        // and verify every single one reconstructs correctly.
        for seed in 0..50u64 {
            let num_vars = 8 + (seed % 8) as usize;  // 8-15 vars
            let ratio = 2.0 + (seed % 5) as f64;      // ratio 2-6
            let num_clauses = (num_vars as f64 * ratio) as usize;
            let width = 2 + (seed % 3) as usize;      // 2-4 SAT

            let (clauses, solution) = generate_planted_sat(
                num_vars,
                num_clauses,
                width.min(num_vars),
                seed * 7919 + 42,
            );

            // Verify planted solution works
            assert!(
                verify_assignment(&clauses, &solution),
                "Planted solution failed for seed={}", seed
            );

            let result = preprocess(num_vars, clauses.clone());

            if result.num_vars == 0 {
                let full = result.reconstruct_assignment(&[], num_vars);
                assert!(
                    verify_assignment(&clauses, &full),
                    "Fuzz seed={}: fully solved but reconstruction WRONG", seed
                );
                continue;
            }

            // For small reduced formulas, exhaustively verify
            if result.num_vars <= 20 {
                let mut found = false;
                for bits in 0..(1u64 << result.num_vars) {
                    let reduced: Vec<bool> = (0..result.num_vars)
                        .map(|i| (bits >> i) & 1 == 1)
                        .collect();
                    if verify_assignment(&result.clauses, &reduced) {
                        let full = result.reconstruct_assignment(&reduced, num_vars);
                        assert!(
                            verify_assignment(&clauses, &full),
                            "Fuzz seed={}: reduced SAT but reconstruction FAILS original\n\
                             vars: {} → {}, clauses: {} → {}",
                            seed, num_vars, result.num_vars,
                            clauses.len(), result.clauses.len()
                        );
                        found = true;
                        break;
                    }
                }
                assert!(
                    found,
                    "Fuzz seed={}: reduced formula UNSAT but original was SAT!\n\
                     vars: {} → {}, clauses: {} → {}\nStats: {:?}",
                    seed, num_vars, result.num_vars,
                    clauses.len(), result.clauses.len(), result.stats
                );
            }
        }
    }

    // ========================================================================
    // End-to-end: preprocess + solve + reconstruct + verify
    // ========================================================================

    #[test]
    fn test_end_to_end_with_solver() {
        use crate::dmm::Params;
        use crate::formula::Formula;
        use crate::solver::{solve, SolveResult, SolverConfig, Strategy};
        use crate::integrator::Method;

        // A formula that requires actual solving (not fully reducible)
        let original_clauses = vec![
            vec![1, 2, 3],
            vec![-1, -2, -3],
            vec![1, -2, 3],
            vec![-1, 2, -3],
            vec![1, 2, -3],
            vec![-1, -2, 3],
        ];
        let num_vars = 3;

        let result = preprocess(num_vars, original_clauses.clone());

        if result.num_vars == 0 {
            let full = result.reconstruct_assignment(&[], num_vars);
            assert!(verify_assignment(&original_clauses, &full));
            return;
        }

        let mut formula = Formula::new(result.num_vars, result.clauses.clone());
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 10.0,
            strategy: Strategy::Fixed(Method::Euler),
            ..Default::default()
        };

        match solve(&mut formula, &params, &config) {
            SolveResult::Sat(reduced_assignment) => {
                // Verify reduced solution is valid for reduced formula
                let reduced_raw = formula.into_raw_clauses();
                assert!(
                    verify_assignment(&reduced_raw, &reduced_assignment),
                    "Solver returned SAT but assignment doesn't satisfy reduced formula!"
                );

                // Reconstruct and verify against original
                let full = result.reconstruct_assignment(&reduced_assignment, num_vars);
                assert!(
                    verify_assignment(&original_clauses, &full),
                    "Solver+reconstruct produced WRONG answer for original formula!\n\
                     Reduced: {:?}\nFull: {:?}",
                    reduced_assignment, full
                );
            }
            SolveResult::Unsat | SolveResult::Unknown => {
                // Timeout is acceptable for test, but the formula is trivially SAT
                // so this shouldn't happen
                panic!("Solver timed out on trivial formula");
            }
        }
    }

    #[test]
    fn test_end_to_end_planted_with_solver() {
        use crate::dmm::Params;
        use crate::formula::Formula;
        use crate::solver::{solve, SolveResult, SolverConfig, Strategy};
        use crate::integrator::Method;

        // Generate a moderate instance
        let (original_clauses, planted_solution) = generate_planted_sat(15, 50, 3, 42424);
        let num_vars = 15;

        assert!(verify_assignment(&original_clauses, &planted_solution));

        let result = preprocess(num_vars, original_clauses.clone());

        if result.num_vars == 0 {
            let full = result.reconstruct_assignment(&[], num_vars);
            assert!(verify_assignment(&original_clauses, &full));
            return;
        }

        let mut formula = Formula::new(result.num_vars, result.clauses.clone());
        let params = Params::default();
        let config = SolverConfig {
            timeout_secs: 30.0,
            strategy: Strategy::Fixed(Method::Euler),
            stagnation_check_interval: 1000,
            stagnation_patience: 5,
            max_restarts: 20,
            ..Default::default()
        };

        match solve(&mut formula, &params, &config) {
            SolveResult::Sat(reduced_assignment) => {
                let full = result.reconstruct_assignment(&reduced_assignment, num_vars);
                assert!(
                    verify_assignment(&original_clauses, &full),
                    "End-to-end: solver found SAT but reconstructed assignment is WRONG!"
                );
            }
            SolveResult::Unsat | SolveResult::Unknown => {
                // Acceptable — solver might timeout on harder instances
            }
        }
    }

    // ========================================================================
    // Brute-force equivalence checks on small formulas (all assignments)
    // ========================================================================
    const BRUTE_MAX_VARS: usize = 14;

    /// Every model of the formula, as bit masks (bit i = variable i + 1).
    fn brute_force_models(num_vars: usize, clauses: &[Vec<i32>]) -> Vec<u32> {
        assert!(num_vars <= BRUTE_MAX_VARS);
        let masks: Vec<(u32, u32)> = clauses
            .iter()
            .map(|clause| {
                clause.iter().fold((0, 0), |(pos, neg), &lit| {
                    let bit = 1u32 << (lit.unsigned_abs() - 1);
                    if lit > 0 { (pos | bit, neg) } else { (pos, neg | bit) }
                })
            })
            .collect();
        (0..1u32 << num_vars)
            .filter(|&a| masks.iter().all(|&(pos, neg)| (a & pos) | (!a & neg) != 0))
            .collect()
    }

    /// The six techniques, each alone, and the full pipeline.
    const PIPELINES: [&str; 7] = [
        "unit_propagate",
        "pure_literal_eliminate",
        "subsumption_eliminate",
        "self_subsuming_resolve",
        "bounded_variable_eliminate",
        "failed_literal_probe",
        "full",
    ];

    fn run_pipeline(name: &str, num_vars: usize, clauses: Vec<Vec<i32>>) -> PreprocessResult {
        if name == "full" {
            return preprocess(num_vars, clauses);
        }
        let mut state = PreprocessState::new(num_vars, clauses);
        match name {
            "unit_propagate" => { state.unit_propagate(); }
            "pure_literal_eliminate" => { state.pure_literal_eliminate(); }
            "subsumption_eliminate" => state.subsumption_eliminate(50_000),
            "self_subsuming_resolve" => state.self_subsuming_resolve(50_000),
            "bounded_variable_eliminate" => state.bounded_variable_eliminate(1000),
            "failed_literal_probe" => state.failed_literal_probe(50_000),
            _ => unreachable!("unknown pipeline {name}"),
        }
        state.finalize()
    }

    /// Ok if `name` keeps satisfiability and every reduced model rebuilds to a
    /// model of the original. This covers "solved" (no clauses left) and
    /// "unsatisfiable" (an empty clause left) too.
    fn check_pipeline(name: &str, num_vars: usize, clauses: &[Vec<i32>]) -> Result<PreprocessStats, String> {
        let original_sat = !brute_force_models(num_vars, clauses).is_empty();
        let result = run_pipeline(name, num_vars, clauses.to_vec());
        let models = brute_force_models(result.num_vars, &result.clauses);
        let fail = |what: &str| {
            Err(format!(
                "{name}: {what}\n vars={num_vars} original={clauses:?}\n reduced={:?} var_map={:?}",
                result.clauses, result.var_map
            ))
        };
        if original_sat == models.is_empty() {
            return fail("satisfiability changed");
        }
        for &m in &models {
            let reduced: Vec<bool> = (0..result.num_vars).map(|i| m >> i & 1 == 1).collect();
            let full = result.reconstruct_assignment(&reduced, num_vars);
            if !verify_assignment(clauses, &full) {
                return fail("reconstructed model is wrong");
            }
        }
        Ok(result.stats)
    }

    fn assert_all_pipelines(num_vars: usize, clauses: &[Vec<i32>]) {
        for name in PIPELINES {
            if let Err(e) = check_pipeline(name, num_vars, clauses) {
                panic!("{e}");
            }
        }
    }

    /// Clause widths 1 to 5 and ratios 1 to 6, with duplicate literals,
    /// tautologies, repeated clauses and unit clauses mixed in.
    fn random_formula(seed: u64) -> (usize, Vec<Vec<i32>>) {
        let mut rng = TestRng::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        for _ in 0..8 {
            rng.next();
        }
        let num_vars = 1 + rng.next_range(BRUTE_MAX_VARS as u64) as usize;
        let num_clauses = num_vars * (1 + rng.next_range(6) as usize);
        // Some formulas are all wide clauses, so that not every one is
        // decided by propagating its units.
        let min_width = 1 + rng.next_range(3);
        let mut clauses: Vec<Vec<i32>> = Vec::new();
        while clauses.len() < num_clauses {
            if !clauses.is_empty() && rng.next_range(12) == 0 {
                let copy = clauses[rng.next_range(clauses.len() as u64) as usize].clone();
                clauses.push(copy);
                continue;
            }
            let width = if rng.next_range(40) == 0 {
                1
            } else {
                min_width + rng.next_range(6 - min_width)
            };
            let mut clause: Vec<i32> = (0..width)
                .map(|_| {
                    let var = 1 + rng.next_range(num_vars as u64) as i32;
                    if rng.next() & 1 == 0 { var } else { -var }
                })
                .collect();
            match rng.next_range(16) {
                0 => clause.push(clause[0]),
                1 => clause.push(-clause[0]),
                _ => {}
            }
            clauses.push(clause);
        }
        (num_vars, clauses)
    }

    #[test]
    fn test_brute_force_random_formulas() {
        let mut failures: HashMap<&str, (usize, usize, String)> = HashMap::new();
        let mut fired = [0usize; 6];
        let (mut sat, mut unsat) = (0, 0);
        for seed in 0..3000u64 {
            let (num_vars, clauses) = random_formula(seed);
            if brute_force_models(num_vars, &clauses).is_empty() {
                unsat += 1;
            } else {
                sat += 1;
            }
            for name in PIPELINES {
                match check_pipeline(name, num_vars, &clauses) {
                    Ok(s) => {
                        let counts = [
                            s.unit_props, s.pure_literals, s.subsumptions,
                            s.self_subsumptions, s.bve_eliminations, s.failed_literals,
                        ];
                        for (total, n) in fired.iter_mut().zip(counts) {
                            *total += n;
                        }
                    }
                    Err(e) => {
                        let size = clauses.iter().map(Vec::len).sum();
                        let entry = failures.entry(name).or_insert((0, usize::MAX, String::new()));
                        entry.0 += 1;
                        if size < entry.1 {
                            entry.1 = size;
                            entry.2 = format!("seed={seed} {e}");
                        }
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
        // Guard against a vacuous run.
        assert!(sat >= 500 && unsat >= 500, "sat={sat} unsat={unsat}");
        assert!(fired.iter().all(|&n| n >= 100), "techniques fired: {fired:?}");
    }

    #[test]
    fn test_corner_case_no_clauses() {
        assert_all_pipelines(0, &[]);
        assert_all_pipelines(3, &[]);
        let result = preprocess(3, vec![]);
        assert_eq!((result.num_vars, result.clauses.len()), (0, 0));
    }

    #[test]
    fn test_corner_case_empty_clause() {
        for clauses in [vec![vec![]], vec![vec![], vec![1, 2]]] {
            assert_all_pipelines(2, &clauses);
            assert!(preprocess(2, clauses).clauses.iter().any(Vec::is_empty));
        }
    }

    #[test]
    fn test_corner_case_contradicting_units_keep_empty_clause() {
        let clauses = vec![vec![1], vec![-1]];
        assert_all_pipelines(1, &clauses);
        let result = preprocess(1, clauses);
        assert_eq!(result.num_vars, 0);
        assert_eq!(result.clauses, vec![Vec::<i32>::new()]);
    }

    #[test]
    fn test_corner_case_unused_variable() {
        // Variable 2 appears nowhere.
        assert_all_pipelines(3, &[vec![1, 3], vec![-1, -3]]);
    }

    #[test]
    fn test_corner_case_every_variable_eliminated() {
        // No units and no pure literals: only elimination can finish this.
        let clauses = vec![vec![1, 2], vec![-1, -2]];
        assert_all_pipelines(2, &clauses);
        let result = preprocess(2, clauses);
        assert_eq!((result.num_vars, result.clauses.len()), (0, 0));
        assert!(result.stats.bve_eliminations > 0);
    }

    #[test]
    fn test_corner_case_same_variable_twice() {
        assert_all_pipelines(1, &[vec![1, 1]]);
        assert_all_pipelines(1, &[vec![1, 1], vec![-1, -1]]);
        assert_all_pipelines(1, &[vec![1, -1]]);
        assert_all_pipelines(2, &[vec![1, -1, 2], vec![-2]]);
    }

    /// Self-subsuming resolution against the tautology used to delete the only
    /// literal of `[1]`, turning a satisfiable formula into an empty clause.
    #[test]
    fn test_tautology_does_not_strengthen_clauses() {
        let clauses = vec![vec![1, -1], vec![1]];
        check_pipeline("self_subsuming_resolve", 1, &clauses).unwrap();
        assert_all_pipelines(1, &clauses);
    }

    /// Variable elimination used to resolve `[1, -1]` with itself into the
    /// empty clause.
    #[test]
    fn test_tautology_is_not_resolved_on() {
        let clauses = vec![vec![1, -1]];
        check_pipeline("bounded_variable_eliminate", 1, &clauses).unwrap();
        assert_all_pipelines(1, &clauses);
    }

    // ========================================================================
    // The passes against the walk-everything passes of v0.5.20
    // (`preprocess_reference.rs`): same clauses in the same places, same
    // assignments, same eliminations, same counts, same number of deadline
    // polls. The integration starts from the formula these passes leave, so
    // anything less than equality would change step counts.
    // ========================================================================

    trait Pipeline {
        fn pipeline(&mut self);
    }
    impl Pipeline for PreprocessState {
        fn pipeline(&mut self) {
            run_passes(self)
        }
    }
    impl Pipeline for reference::PreprocessState {
        fn pipeline(&mut self) {
            reference::run_passes(self)
        }
    }

    /// The occurrence lists and `short` must cover every active clause.
    fn assert_lists_cover(state: &PreprocessState, what: &str) {
        for (i, clause) in state.clauses.iter().enumerate() {
            let Some(lits) = clause else { continue };
            assert!(lits.len() > 1 || state.short.contains(&i), "{what}: short clause {i} is not listed");
            for &lit in lits {
                assert!(state.listed(lit).contains(&i), "{what}: clause {i} is not listed under {lit}");
            }
        }
        for list in &state.occ {
            assert!(list.windows(2).all(|w| w[0] < w[1]), "{what}: a list is out of order");
        }
    }

    /// Run the same passes on a new state and on a reference state, stopping
    /// both at the same poll, and require the same state and the same result.
    macro_rules! assert_same_as_reference {
        ($what:expr, $n:expr, $clauses:expr, $expire:expr, |$s:ident| $passes:block) => {{
            let what: String = $what;
            let mut $s = PreprocessState::new($n, $clauses.clone());
            $s.expire_after = $expire;
            $passes
            let new = $s;
            let mut $s = reference::PreprocessState::new($n, $clauses.clone());
            $s.expire_after = $expire;
            $passes
            let old = $s;

            assert_lists_cover(&new, &what);
            assert_eq!(new.clauses, old.clauses, "{what}: clauses");
            assert_eq!(new.assigned, old.assigned, "{what}: assignments");
            assert_eq!(new.operations, old.operations, "{what}: polls");
            let polls = new.operations;
            let (new, old) = (new.finalize(), old.finalize());
            assert_eq!(new.clauses, old.clauses, "{what}: final clauses");
            assert_eq!(new.num_vars, old.num_vars, "{what}: variables");
            assert_eq!(new.var_map, old.var_map, "{what}: variable map");
            let sorted = |fixed: &[(usize, bool)]| {
                let mut fixed = fixed.to_vec();
                fixed.sort_unstable();
                fixed
            };
            assert_eq!(sorted(&new.fixed_vars), sorted(&old.fixed_vars), "{what}: fixed variables");
            let stack = |r: &PreprocessResult| -> Vec<(usize, Vec<Vec<i32>>)> {
                r.bve_stack.iter().map(|e| (e.var, e.original_clauses.clone())).collect()
            };
            assert_eq!(stack(&new), stack(&old), "{what}: eliminations");
            assert_eq!(format!("{:?}", new.stats), format!("{:?}", old.stats), "{what}: counts");
            polls
        }};
    }

    /// Every pass alone, the pipeline, and the passes in orders the pipeline
    /// never uses. With `sweep`, the passes whose order of work is fixed are
    /// also stopped at every poll.
    fn assert_matches_reference(name: &str, n: usize, clauses: &[Vec<i32>], sweep: bool) {
        let clauses = clauses.to_vec();
        let never = usize::MAX;
        let w = |pass: &str| format!("{name}, {pass}");
        assert_same_as_reference!(w("pipeline"), n, clauses, never, |s| { s.pipeline(); });
        assert_same_as_reference!(w("core"), n, clauses, never, |s| { s.core_reductions(); });
        assert_same_as_reference!(w("pure literals"), n, clauses, never, |s| { s.pure_literal_eliminate(); });
        assert_same_as_reference!(w("elimination, 2 pairs"), n, clauses, never, |s| { s.bounded_variable_eliminate(2); });
        assert_same_as_reference!(w("backwards"), n, clauses, never, |s| {
            s.failed_literal_probe(50_000);
            s.bounded_variable_eliminate(1000);
            s.self_subsuming_resolve(50_000);
            s.subsumption_eliminate(50_000);
            s.core_reductions();
        });
        assert_same_as_reference!(w("mixed"), n, clauses, never, |s| {
            s.bounded_variable_eliminate(4);
            s.failed_literal_probe(50_000);
            s.self_subsuming_resolve(50_000);
            s.bounded_variable_eliminate(1000);
            s.failed_literal_probe(50_000);
            s.subsumption_eliminate(50_000);
            s.unit_propagate();
            s.failed_literal_probe(50_000);
        });

        // In these four the reference does its work in a fixed order, so the
        // two must agree at every poll. (It assigns pure literals in the
        // order of a hash set, which changes from run to run.)
        let stops = |pass: &str, k: usize| -> usize {
            match pass {
                "units" => assert_same_as_reference!(w(pass), n, clauses, k, |s| { s.unit_propagate(); }),
                "subsumption" => {
                    assert_same_as_reference!(w(pass), n, clauses, k, |s| { s.subsumption_eliminate(50_000); })
                }
                "strengthening" => {
                    assert_same_as_reference!(w(pass), n, clauses, k, |s| { s.self_subsuming_resolve(50_000); })
                }
                "elimination" => {
                    assert_same_as_reference!(w(pass), n, clauses, k, |s| { s.bounded_variable_eliminate(1000); })
                }
                _ => assert_same_as_reference!(w(pass), n, clauses, k, |s| { s.failed_literal_probe(50_000); }),
            }
        };
        for pass in ["units", "subsumption", "strengthening", "elimination", "probing"] {
            let polls = stops(pass, never);
            if sweep {
                for k in 0..polls.min(40) {
                    stops(pass, k);
                }
            }
        }
    }

    /// Larger than `random_formula`: 2- and 3-literal clauses at a given
    /// ratio, some units, some repeated clauses.
    fn mixed_formula(seed: u64, num_vars: usize, ratio: f64, share_of_pairs: u64) -> Vec<Vec<i32>> {
        let mut rng = TestRng::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        for _ in 0..8 {
            rng.next();
        }
        let num_clauses = (num_vars as f64 * ratio) as usize;
        let mut clauses: Vec<Vec<i32>> = Vec::new();
        while clauses.len() < num_clauses {
            if !clauses.is_empty() && rng.next_range(40) == 0 {
                let mut copy = clauses[rng.next_range(clauses.len() as u64) as usize].clone();
                if rng.next() & 1 == 0 {
                    // A longer clause that the original subsumes.
                    copy.push(1 + rng.next_range(num_vars as u64) as i32);
                }
                clauses.push(copy);
                continue;
            }
            let width = if rng.next_range(200) == 0 {
                1
            } else if rng.next_range(100) < share_of_pairs {
                2
            } else {
                3
            };
            clauses.push(
                (0..width)
                    .map(|_| {
                        let var = 1 + rng.next_range(num_vars as u64) as i32;
                        if rng.next() & 1 == 0 { var } else { -var }
                    })
                    .collect(),
            );
        }
        clauses
    }

    #[test]
    fn small_formulas_match_the_reference_at_every_poll() {
        // Duplicate literals, tautologies, units, repeated clauses, 1 to 14 variables.
        for seed in 0..500 {
            let (n, clauses) = random_formula(seed);
            assert_matches_reference(&format!("small formula {seed}"), n, &clauses, seed % 4 == 0);
        }
    }

    #[test]
    fn odd_formulas_match_the_reference() {
        let cases: Vec<(usize, Vec<Vec<i32>>)> = vec![
            (0, vec![]),
            (1, vec![vec![]]),
            (3, vec![vec![], vec![1], vec![-1, 2], vec![2, 3]]),
            (3, vec![vec![1], vec![], vec![-1, 2], vec![]]),
            (2, vec![vec![1], vec![-1], vec![2]]),
            (2, vec![vec![1, 1], vec![-1, -1], vec![1, 2]]),
            (3, vec![vec![1, 1, 2], vec![-1, 2], vec![-2, 3, 3], vec![-3]]),
            (2, vec![vec![1, -1], vec![1], vec![2, -2, 1]]),
            (4, vec![vec![1, 2], vec![1, 2], vec![1, 2, 3], vec![-1, 2], vec![-2, 4], vec![-4, -2]]),
            // A unit and an empty clause that probing meets as they are.
            (4, vec![vec![3], vec![1, 2], vec![-3, 4], vec![-4, -1], vec![-2, -1]]),
            (4, vec![vec![1, 2], vec![-1, 2], vec![-2, 3], vec![-2, -3], vec![4]]),
            // Variable 5 is in the header and in no clause.
            (5, vec![vec![1, 2, 3], vec![-1, -2], vec![-3, 4], vec![3, -4]]),
        ];
        for (at, (n, clauses)) in cases.iter().enumerate() {
            assert_matches_reference(&format!("odd formula {at}"), *n, clauses, true);
        }
        // Exactly one of each group of five, in a ring: at-most-one pairs
        // give the strengthening and elimination passes much to do.
        let mut ring: Vec<Vec<i32>> = Vec::new();
        for group in 0..8i32 {
            let vars: Vec<i32> = (1..=5).map(|k| group * 5 + k).collect();
            ring.push(vars.clone());
            for a in 0..5 {
                for b in a + 1..5 {
                    ring.push(vec![-vars[a], -vars[b]]);
                }
            }
            ring.push(vec![-vars[0], ((group + 1) % 8) * 5 + 2]);
            ring.push(vec![vars[4], vars[0], -(((group + 3) % 8) * 5 + 1)]);
        }
        assert_matches_reference("ring of exactly-one groups", 40, &ring, true);
    }

    #[test]
    fn larger_formulas_match_the_reference() {
        let mut seed = 0;
        for num_vars in [20, 45, 80] {
            for ratio in [1.2, 2.0, 3.0, 4.3, 6.0] {
                for share_of_pairs in [0, 30, 70, 100] {
                    seed += 1;
                    let clauses = mixed_formula(seed, num_vars, ratio, share_of_pairs);
                    let name = format!("{num_vars} variables, ratio {ratio}, {share_of_pairs}% pairs");
                    assert_matches_reference(&name, num_vars, &clauses, false);
                }
            }
        }
        // The kind the solver is run on: planted 3-SAT at ratio 4.3.
        for seed in 1..=2 {
            let (clauses, _) = generate_planted_sat(200, 860, 3, seed);
            let never = usize::MAX;
            assert_same_as_reference!(format!("planted {seed}"), 200, clauses, never, |s| { s.pipeline(); });
        }
    }
}
