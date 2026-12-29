/// Represents a SAT formula optimized for DMM integration.
///
/// Literals are stored in one contiguous array, clause after clause, as
/// (variable_index_0based, polarity) pairs, with an offset per clause. A second
/// array holds the same literals packed into 32 bits each for the derivative
/// kernel (`crate::kernel`), which is where a solve spends its time.
pub struct Formula {
    pub num_vars: usize,
    /// Every literal as (variable_index_0based, polarity +1/-1), clause after clause.
    lits: Vec<(usize, f64)>,
    /// Clause m is `lits[starts[m]..starts[m + 1]]`. Always holds one more entry
    /// than there are clauses.
    starts: Vec<usize>,
    /// The same literals as `variable << 1 | negated`, at the same positions.
    packed: Vec<u32>,
    /// Consecutive clauses grouped by whether the kernel's 3-literal path applies.
    runs: Vec<Run>,
    /// Each variable's occurrences, for the kernel's variable-by-variable sums.
    /// Built on first use and dropped when a clause is added.
    by_variable: std::sync::OnceLock<Option<crate::kernel::ByVariable>>,
    /// Which blocks of consecutive clauses share no variable, for the kernel's
    /// clause-by-clause sums. Built on first use and dropped when a clause is added.
    free_blocks: std::sync::OnceLock<crate::kernel::FreeBlocks>,
    /// Blocks of eight clauses taken apart for the kernel. Built on first use and
    /// dropped when a clause is added.
    blocks8: std::sync::OnceLock<Vec<crate::kernel::Block8>>,
    /// How the lean blocks cover the clauses that are not in `blocks8`. Built on
    /// first use and dropped when a clause is added.
    plan: std::sync::OnceLock<crate::kernel::Plan>,
    /// Where each clause sits for the fast kernel (`crate::fast`), which is
    /// off by default. Built on first use and dropped when a clause is added.
    fast: std::sync::OnceLock<Option<crate::fast::FastLayout>>,
}

/// A stretch of consecutive clauses that the derivative kernel treats alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    /// Index of the first clause.
    pub start: usize,
    /// Number of clauses.
    pub len: usize,
    /// Every clause has exactly three literals on three different variables.
    pub three: bool,
}

/// Largest variable index the packed form can hold.
const MAX_PACKED_VAR: usize = (u32::MAX >> 1) as usize;

impl Formula {
    pub fn new(num_vars: usize, raw_clauses: Vec<Vec<i32>>) -> Self {
        let total: usize = raw_clauses.iter().map(Vec::len).sum();
        let mut formula = Formula {
            num_vars,
            lits: Vec::with_capacity(total),
            starts: Vec::with_capacity(raw_clauses.len() + 1),
            packed: Vec::with_capacity(total),
            runs: Vec::new(),
            by_variable: std::sync::OnceLock::new(),
            free_blocks: std::sync::OnceLock::new(),
            blocks8: std::sync::OnceLock::new(),
            plan: std::sync::OnceLock::new(),
            fast: std::sync::OnceLock::new(),
        };
        formula.starts.push(0);
        for clause in &raw_clauses {
            formula.add_clause(clause);
        }
        formula
    }

    /// Convert back to raw signed literal clauses (1-based).
    /// Used to feed into the preprocessing pipeline.
    pub fn into_raw_clauses(self) -> Vec<Vec<i32>> {
        (0..self.num_clauses())
            .map(|m| {
                self.clause(m)
                    .iter()
                    .map(|&(var_idx, polarity)| {
                        let var = (var_idx + 1) as i32;
                        if polarity > 0.0 { var } else { -var }
                    })
                    .collect()
            })
            .collect()
    }

    #[inline]
    pub fn num_clauses(&self) -> usize {
        self.starts.len() - 1
    }

    #[inline]
    pub fn clause(&self, m: usize) -> &[(usize, f64)] {
        &self.lits[self.starts[m]..self.starts[m + 1]]
    }

    #[inline]
    #[allow(dead_code)]
    pub fn clause_width(&self, m: usize) -> usize {
        self.starts[m + 1] - self.starts[m]
    }

    /// Maximum clause width across all clauses (k in k-SAT).
    pub fn max_clause_width(&self) -> usize {
        self.starts.windows(2).map(|w| w[1] - w[0]).max().unwrap_or(0)
    }

    /// Total number of literals over all clauses.
    pub fn total_literals(&self) -> usize {
        self.lits.len()
    }

    /// Add a clause to the formula (raw 1-based signed literals).
    /// Used for incorporating learned clauses from CaDiCaL.
    ///
    /// Panics on a literal that is 0 or names a variable above `num_vars`: the
    /// derivative kernel reads voltages by these indices without a bounds check.
    pub fn add_clause(&mut self, raw_clause: &[i32]) {
        self.by_variable.take();
        self.free_blocks.take();
        self.blocks8.take();
        self.plan.take();
        self.fast.take();
        let first = self.lits.len();
        for &lit in raw_clause {
            assert!(lit != 0, "literal 0 in a clause");
            let var_idx = (lit.unsigned_abs() as usize) - 1;
            assert!(
                var_idx < self.num_vars && var_idx <= MAX_PACKED_VAR,
                "literal {lit} names a variable beyond the formula's {} variables",
                self.num_vars
            );
            let polarity = if lit > 0 { 1.0 } else { -1.0 };
            self.lits.push((var_idx, polarity));
            self.packed.push(((var_idx as u32) << 1) | u32::from(lit < 0));
        }
        self.starts.push(self.lits.len());

        let c = &self.lits[first..];
        let three = c.len() == 3 && c[0].0 != c[1].0 && c[0].0 != c[2].0 && c[1].0 != c[2].0;
        match self.runs.last_mut() {
            Some(run) if run.three == three => run.len += 1,
            _ => self.runs.push(Run {
                start: self.starts.len() - 2,
                len: 1,
                three,
            }),
        }
    }

    /// Literal offsets per clause, for the derivative kernel.
    #[inline]
    pub(crate) fn starts(&self) -> &[usize] {
        &self.starts
    }

    /// Literals as `variable << 1 | negated`, for the derivative kernel. Every
    /// variable index is below `num_vars`.
    #[inline]
    pub(crate) fn packed(&self) -> &[u32] {
        &self.packed
    }

    /// Runs of like clauses, in clause order, covering every clause once.
    #[inline]
    pub(crate) fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// Each variable's occurrences in clause order, for the derivative kernel.
    /// None for a formula with too many literals to index.
    pub(crate) fn by_variable(&self) -> Option<&crate::kernel::ByVariable> {
        self.by_variable
            .get_or_init(|| crate::kernel::ByVariable::build(self))
            .as_ref()
    }

    /// Blocks of eight consecutive clauses taken apart, for the derivative
    /// kernel.
    pub(crate) fn blocks8(&self) -> &[crate::kernel::Block8] {
        self.blocks8.get_or_init(|| crate::kernel::blocks8(self))
    }

    /// At most how many bytes the kernels' tables of clauses taken apart will
    /// need: 13 per clause in a run of eight or more 3-literal clauses (104 per
    /// block) and 9 per literal elsewhere (`Plan`: 36 for every eight places,
    /// at least half of them filled).
    pub fn block_bytes(&self) -> usize {
        let threes: usize = self.runs.iter().filter(|r| r.three && r.len >= 8).map(|r| r.len / 8 * 8).sum();
        13 * threes + 9 * (self.packed.len() - 3 * threes)
    }

    /// Which clauses the wide kernels take together, for the derivative kernel.
    pub(crate) fn plan(&self) -> &crate::kernel::Plan {
        self.plan.get_or_init(|| crate::kernel::Plan::build(self))
    }

    /// Which blocks of four and of eight consecutive clauses share no
    /// variable, for the derivative kernel.
    pub(crate) fn free_blocks(&self) -> &crate::kernel::FreeBlocks {
        self.free_blocks.get_or_init(|| crate::kernel::FreeBlocks::build(self))
    }

    /// The fast kernel's layout of this formula, built on first use. None
    /// for a formula too large for its 32-bit indices.
    pub fn fast_layout(&self) -> Option<&crate::fast::FastLayout> {
        self.fast.get_or_init(|| crate::fast::FastLayout::build(self)).as_ref()
    }

    /// Bytes the formula holds on the heap, for the memory estimate: 20 per
    /// literal and 8 per clause, plus the kernel's occurrence table once built.
    pub fn heap_bytes(&self) -> usize {
        self.lits.len() * 16
            + self.packed.len() * 4
            + self.starts.len() * 8
            + self.runs.len() * std::mem::size_of::<Run>()
            + self.by_variable.get().and_then(Option::as_ref).map_or(0, |t| t.heap_bytes())
            + self.free_blocks.get().map_or(0, |t| t.heap_bytes())
            + self.blocks8.get().map_or(0, |t| std::mem::size_of_val(&t[..]))
            + self.plan.get().map_or(0, |t| t.heap_bytes())
            + self.fast.get().and_then(Option::as_ref).map_or(0, |t| t.heap_bytes())
    }

    /// Verify a Boolean assignment satisfies the formula.
    pub fn verify(&self, assignment: &[bool]) -> bool {
        (0..self.num_clauses()).all(|m| {
            self.clause(m).iter().any(|&(var_idx, polarity)| {
                let val = assignment[var_idx];
                (polarity > 0.0 && val) || (polarity < 0.0 && !val)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_formula_construction() {
        let f = Formula::new(3, vec![vec![1, -2, 3], vec![-1, 2]]);
        assert_eq!(f.num_vars, 3);
        assert_eq!(f.num_clauses(), 2);
        assert_eq!(f.clause_width(0), 3);
        assert_eq!(f.clause_width(1), 2);
        assert_eq!(f.total_literals(), 5);
    }

    #[test]
    fn test_verify_sat() {
        let f = Formula::new(2, vec![vec![1, -2], vec![-1, 2]]);
        assert!(f.verify(&[true, true]));
        assert!(f.verify(&[false, false]));
        assert!(!f.verify(&[true, false]));
    }

    #[test]
    fn test_add_clause() {
        let mut f = Formula::new(2, vec![vec![1, 2]]);
        assert_eq!(f.num_clauses(), 1);
        assert!(f.verify(&[true, true]));

        // Add unit clause forcing x1=true
        f.add_clause(&[1]);
        assert_eq!(f.num_clauses(), 2);
        assert!(f.verify(&[true, true]));
        assert!(f.verify(&[true, false])); // x1=T satisfies both

        // Add contradictory clause: now requires x1=false too
        f.add_clause(&[-1]);
        assert_eq!(f.num_clauses(), 3);
        // No assignment satisfies (x1 OR x2) AND (x1) AND (NOT x1)
        assert!(!f.verify(&[true, true]));
        assert!(!f.verify(&[true, false]));
        assert!(!f.verify(&[false, true]));
        assert!(!f.verify(&[false, false]));
    }

    #[test]
    fn test_runs_cover_every_clause_in_order() {
        // 3 literals on 3 variables; a repeated variable; widths 2 and 4; then 3 again.
        let mut f = Formula::new(
            5,
            vec![
                vec![1, -2, 3],
                vec![2, 3, -4],
                vec![1, 1, 3],
                vec![1, -1, 4],
                vec![1, 2],
                vec![1, 2, 3, 4],
                vec![-3, 4, 5],
            ],
        );
        f.add_clause(&[-1, -2, -5]);
        f.add_clause(&[]);
        let want = [(0, 2, true), (2, 4, false), (6, 2, true), (8, 1, false)];
        let got: Vec<_> = f.runs().iter().map(|r| (r.start, r.len, r.three)).collect();
        assert_eq!(got, want);
        assert_eq!(f.starts().len(), f.num_clauses() + 1);
        for m in 0..f.num_clauses() {
            let packed = &f.packed()[f.starts()[m]..f.starts()[m + 1]];
            let unpacked: Vec<(usize, f64)> = packed
                .iter()
                .map(|&p| ((p >> 1) as usize, if p & 1 == 1 { -1.0 } else { 1.0 }))
                .collect();
            assert_eq!(unpacked, f.clause(m));
        }
    }

    #[test]
    fn test_round_trip_keeps_clauses() {
        let raw = vec![vec![1, -2, 3], vec![], vec![-1], vec![2, 2, -3, 1]];
        assert_eq!(Formula::new(3, raw.clone()).into_raw_clauses(), raw);
    }

    #[test]
    #[should_panic(expected = "beyond the formula")]
    fn test_literal_above_num_vars_is_refused() {
        Formula::new(2, vec![vec![1, 3]]);
    }
}
