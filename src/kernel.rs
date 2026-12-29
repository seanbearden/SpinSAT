//! The right-hand side of the equations of motion (Eqs. 2-6), written for speed.
//!
//! A solve spends over 90% of its time here, so there are four versions of
//! the same computation: portable scalar code, AVX2 (four clauses at a time),
//! AVX-512 (eight at a time) and, in `kernel/neon.rs`, NEON for 64-bit ARM (two
//! at a time). The version is picked once, at run time, from what
//! the CPU supports.
//!
//! **Every version returns the same bits.** The paper's measurements and the
//! recorded benchmarks count integration steps, so a faster kernel must not move
//! a single step. That holds because:
//!
//! * each floating-point operation is the one the plain loop performs, in the
//!   same order within a clause, or one proved to round to the same number
//!   (each such case is argued where it is used, at `lean8`);
//! * the per-clause work is independent, so doing several clauses at once changes
//!   nothing; only the sums into `dv` depend on order, and each variable's terms
//!   are always added in clause order;
//! * multiplying by a polarity of +1 or -1 is replaced by flipping the sign bit,
//!   which is exact for every number that is not NaN (the state is never NaN:
//!   every term is finite and bounded by the cap on `x_l`);
//! * adding the rigidity term to "the literal that attains the minimum" is done
//!   by adding either that term or -0.0 to each literal, and `x + (-0.0) == x`
//!   bit for bit for every `x`.
//!
//! The sums into `dv` can be formed in two ways (`Sums`). `ByClause` walks the
//! clauses and adds each term to its variable, as the plain loop does; a block
//! of clauses that names no variable twice (`FreeBlocks`) does all its additions
//! at once, because each goes to a different entry of `dv`.
//! `ByVariable` first writes every literal's two terms to a buffer, then walks
//! the variables and adds up each one's terms. A variable's terms are added in
//! clause order either way, starting from 0.0, so its sum has the same bits;
//! only the order in which different variables are visited changes, and they
//! do not interact. `Sums::best` picks `ByVariable` only where it was measured
//! faster: small formulas with few free blocks, with the AVX-512 kernel, and
//! only where the lean blocks with plain loads cannot be used.
//!
//! The wide kernels have two versions of a block. The lean one (`lean8`,
//! `lean4`) does the same arithmetic in fewer instructions. It needs voltages
//! within [-1, 1], which the integrators guarantee, no clause skipping and
//! `ByClause`; in all other cases the plain one runs. NEON has only the lean one,
//! and falls back to the scalar code.
//!
//! `tests/bit_identical.rs` checks all of this against a copy of the original
//! loop, on every kernel the machine can run.

use std::sync::OnceLock;

use crate::dmm::{clause_constraint, Derivatives, DmmState, Params};
use crate::formula::Formula;

/// Which implementation computes the derivatives. All give identical results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    /// Portable code, one clause at a time.
    Scalar,
    /// 64-bit ARM (NEON): two clauses at a time.
    Neon,
    /// x86-64 with AVX2: four 3-literal clauses at a time.
    Avx2,
    /// x86-64 with AVX-512F: eight 3-literal clauses at a time.
    Avx512,
}

impl Kernel {
    /// The kernels this CPU can run, slowest first.
    pub fn available() -> Vec<Kernel> {
        [Kernel::Scalar, Kernel::Neon, Kernel::Avx2, Kernel::Avx512]
            .into_iter()
            .filter(|k| k.runnable())
            .collect()
    }

    /// The kernel the solver uses: the fastest available, unless the environment
    /// variable `SPINSAT_KERNEL` names another (`scalar`, `neon`,
    /// `avx2` or `avx512`).
    /// A name this CPU cannot run is ignored. Read once per process.
    pub fn best() -> Kernel {
        static BEST: OnceLock<Kernel> = OnceLock::new();
        *BEST.get_or_init(|| {
            let available = Kernel::available();
            let asked = std::env::var("SPINSAT_KERNEL").ok().and_then(|s| Kernel::from_name(&s));
            match asked {
                Some(k) if available.contains(&k) => k,
                _ => *available.last().unwrap(),
            }
        })
    }

    pub fn from_name(name: &str) -> Option<Kernel> {
        match name.trim().to_ascii_lowercase().as_str() {
            "scalar" => Some(Kernel::Scalar),
            "neon" => Some(Kernel::Neon),
            "avx2" => Some(Kernel::Avx2),
            "avx512" => Some(Kernel::Avx512),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kernel::Scalar => "scalar",
            Kernel::Neon => "neon",
            Kernel::Avx2 => "avx2",
            Kernel::Avx512 => "avx512",
        }
    }

    /// Whether this CPU can run the kernel. Cheap: the feature checks are cached.
    #[inline]
    pub(crate) fn runnable(self) -> bool {
        match self {
            Kernel::Scalar => true,
            #[cfg(target_arch = "x86_64")]
            Kernel::Avx2 => std::arch::is_x86_feature_detected!("avx2"),
            #[cfg(target_arch = "x86_64")]
            Kernel::Avx512 => {
                std::arch::is_x86_feature_detected!("avx2")
                    && std::arch::is_x86_feature_detected!("avx512f")
            }
            // Part of every 64-bit ARM CPU that Rust compiles for.
            #[cfg(target_arch = "aarch64")]
            Kernel::Neon => true,
            #[allow(unreachable_patterns)]
            _ => false,
        }
    }
}

/// How the per-literal terms are summed into `dv`. Both give identical results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sums {
    /// Clause by clause, adding to each literal's variable.
    ByClause,
    /// Variable by variable, from a buffer of every literal's terms.
    ByVariable,
}

/// Above this many literals `Sums::ByVariable` is not used: its buffer (16
/// bytes per literal, read in variable order) no longer fits in cache, and
/// walking the clauses is the faster way again.
pub const BY_VARIABLE_MAX_LITERALS: usize = 1 << 15;

/// From this share of clauses in free blocks of eight on (`FreeBlocks`),
/// `Sums::ByClause` is used at every size. Measured on one machine (steps of
/// planted 3-SAT, AVX-512): `ByClause` 5% behind at a share of 0.6 (500
/// variables), level at 0.7 (750), 10% ahead at 0.77 (1,000); `ByVariable` a
/// quarter ahead in the derivative below 0.15.
const FREE_SHARE_MIN: f64 = 0.65;

/// The same where the lean blocks run, which are faster. Measured on a Xeon of
/// family 6, model 207, with gathers (planted 3-SAT, AVX-512): `ByClause` a
/// fifth behind at a share of 0.02 (60 variables), level within the noise at
/// 0.28 (200), 0 to 4% ahead at 0.43 (300), 0 to 15% at 0.53 (400).
const FREE_SHARE_MIN_LEAN: f64 = 0.33;

impl Sums {
    /// The order the solver uses for this formula with this kernel and way of
    /// reading, unless the environment variable `SPINSAT_SUMS` says `clause`
    /// or `variable`.
    ///
    /// `ByVariable` pays only with the AVX-512 kernel, which reads eight
    /// scattered numbers with one instruction; only up to
    /// `BY_VARIABLE_MAX_LITERALS` literals; and only where consecutive clauses
    /// often share a variable, so that `ByClause` finds few free blocks. In
    /// random 3-SAT that means fewer than about 700 variables in runs that skip
    /// clauses, and fewer than about 230 in others. Even there the lean blocks
    /// with plain loads are ahead (by 3 to 27% from 100 to 2,000 variables, 2
    /// to 3% behind at 60), so it is left for gathers and for skipping.
    pub fn best(kernel: Kernel, reads: Reads, params: &Params, formula: &Formula) -> Sums {
        static ASKED: OnceLock<Option<Sums>> = OnceLock::new();
        let asked = *ASKED.get_or_init(|| {
            match std::env::var("SPINSAT_SUMS").ok()?.trim().to_ascii_lowercase().as_str() {
                "clause" => Some(Sums::ByClause),
                "variable" => Some(Sums::ByVariable),
                _ => None,
            }
        });
        let skipping = params.activity_threshold > 0.0;
        asked.unwrap_or(
            if kernel == Kernel::Avx512
                && (reads == Reads::Gather || skipping)
                && formula.total_literals() <= BY_VARIABLE_MAX_LITERALS
                && if skipping || formula.num_vars >= MAX_OFFSET_VARS {
                    formula.free_blocks().share < FREE_SHARE_MIN
                } else {
                    // Padded blocks are far ahead of either order of single clauses.
                    formula.free_blocks().share + formula.plan().padded_share() < FREE_SHARE_MIN_LEAN
                }
            {
                Sums::ByVariable
            } else {
                Sums::ByClause
            },
        )
    }
}

/// How the wide kernels read scattered numbers (the voltages of a block of
/// clauses, and its entries of `dv`). Both give identical results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    /// One gather instruction per vector.
    Gather,
    /// One plain load per number, put together into a vector.
    Loads,
}

impl Reads {
    /// The faster way on this machine for this kernel, unless the environment
    /// variable `SPINSAT_READS` says `gather` or `loads`.
    ///
    /// The CPU model does not settle this: on some machines gathers are
    /// several times slower than loads (measured on an Ice Lake Xeon: 9.2 ns
    /// for eight numbers against 2.6 ns), probably from a security fix in
    /// the microcode, which a virtual machine does not report. So the first
    /// call times both on a small formula, usually in about 0.2 ms.
    pub fn best(kernel: Kernel) -> Reads {
        static ASKED: OnceLock<Option<Reads>> = OnceLock::new();
        static AVX2: OnceLock<Reads> = OnceLock::new();
        static AVX512: OnceLock<Reads> = OnceLock::new();
        let asked = *ASKED.get_or_init(|| {
            match std::env::var("SPINSAT_READS").ok()?.trim().to_ascii_lowercase().as_str() {
                "gather" => Some(Reads::Gather),
                "loads" => Some(Reads::Loads),
                _ => None,
            }
        });
        asked.unwrap_or_else(|| match kernel {
            // ARM's NEON has no gather.
            Kernel::Scalar | Kernel::Neon => Reads::Loads,
            _ if !kernel.runnable() => Reads::Loads,
            Kernel::Avx2 => *AVX2.get_or_init(|| Reads::measure(kernel)),
            Kernel::Avx512 => *AVX512.get_or_init(|| Reads::measure(kernel)),
        })
    }

    /// Times the derivatives of a small formula both ways, in turns, and
    /// compares the fastest time of each.
    ///
    /// A core runs AVX-512 at about a third of its speed for the first 0.1 to
    /// 1.5 ms, and until then the two ways look alike. So a small lead does
    /// not count: the timing ends when one way has led by a quarter for eight
    /// rounds in a row, or after 400 rounds (about 3 ms), when the two are
    /// close and either will do.
    fn measure(kernel: Kernel) -> Reads {
        const VARS: usize = 1009; // prime, so the strides below visit every variable
        let clauses = (1..=512i32)
            .map(|i| [i * 37, i * 101 + 1, i * 211 + 2].map(|x| x % VARS as i32 + 1).to_vec())
            .collect();
        let formula = Formula::new(VARS, clauses);
        let params = Params::default();
        let state = DmmState::new(&formula, 1, &params);
        let mut derivs = Derivatives::new(VARS, formula.num_clauses());
        let mut best = [std::time::Duration::MAX; 2];
        let mut clear = 0;
        for _ in 0..400 {
            for (reads, best) in [Reads::Gather, Reads::Loads].into_iter().zip(&mut best) {
                let start = std::time::Instant::now();
                compute_derivatives_using(kernel, Sums::ByClause, reads, &formula, &state, &params, &mut derivs);
                *best = start.elapsed().min(*best);
            }
            let (fast, slow) = (best[0].min(best[1]), best[0].max(best[1]));
            clear = if slow > fast * 5 / 4 { clear + 1 } else { 0 };
            if clear == 8 {
                break;
            }
        }
        if best[0] < best[1] { Reads::Gather } else { Reads::Loads }
    }
}

/// Every variable's occurrences, laid out for `Sums::ByVariable`.
///
/// Literal number p (counting through the clauses) writes its gradient term
/// and its rigidity term (or -0.0) to entries 2·slot(p) and 2·slot(p) + 1 of
/// the buffer. In a run of R three-literal clauses starting at literal s,
/// literal i of the run's clause j has slot s + i·R + j, so that each kernel
/// stores a whole block of clauses side by side; elsewhere slot(p) = p.
pub(crate) struct ByVariable {
    /// Variables in batches of eight with similar numbers of occurrences.
    batches: Vec<Batch>,
    /// The variables left over (fewer than eight), each summed alone.
    rest: Vec<Single>,
    /// Slots to add, eight per row for a batch (one column per variable, each
    /// column in clause order, short columns padded with `pad`), one per row
    /// for a leftover variable.
    slots: Vec<u32>,
    /// A slot past every literal's; its two buffer entries hold -0.0.
    pad: u32,
}

struct Batch {
    vars: [u32; 8],
    rows: u32,
    first: usize,
}

struct Single {
    var: u32,
    rows: u32,
    first: usize,
}

impl ByVariable {
    /// None when the formula has too many literals for 32-bit slots.
    pub(crate) fn build(formula: &Formula) -> Option<ByVariable> {
        let total = formula.total_literals();
        if total >= (u32::MAX / 2) as usize {
            return None;
        }
        let n = formula.num_vars;
        let starts = formula.starts();
        let lits = formula.packed();

        // Each variable's slots in clause order (and literal order within a clause).
        let mut degree = vec![0u32; n];
        for &lit in lits {
            degree[(lit >> 1) as usize] += 1;
        }
        let mut begin = vec![0usize; n + 1];
        for v in 0..n {
            begin[v + 1] = begin[v] + degree[v] as usize;
        }
        let mut fill = begin.clone();
        let mut by_var = vec![0u32; total];
        for run in formula.runs() {
            let s0 = starts[run.start];
            for j in 0..run.len {
                let m = run.start + j;
                for (i, p) in (starts[m]..starts[m + 1]).enumerate() {
                    let slot = if run.three { s0 + i * run.len + j } else { p };
                    let var = (lits[p] >> 1) as usize;
                    by_var[fill[var]] = slot as u32;
                    fill[var] += 1;
                }
            }
        }

        // Most occurrences first, so the eight columns of a batch are nearly
        // the same length and little padding is needed.
        let mut order: Vec<u32> = (0..n as u32).collect();
        order.sort_by_key(|&v| std::cmp::Reverse(degree[v as usize]));

        let pad = total as u32;
        let mut batches = Vec::with_capacity(n / 8);
        let mut rest = Vec::new();
        let mut slots = Vec::with_capacity(total + n);
        let mut groups = order.chunks_exact(8);
        for group in &mut groups {
            let rows = degree[group[0] as usize];
            let first = slots.len();
            for k in 0..rows as usize {
                for &v in group {
                    let v = v as usize;
                    slots.push(if k < degree[v] as usize { by_var[begin[v] + k] } else { pad });
                }
            }
            batches.push(Batch { vars: group.try_into().unwrap(), rows, first });
        }
        for &v in groups.remainder() {
            let first = slots.len();
            slots.extend_from_slice(&by_var[begin[v as usize]..begin[v as usize + 1]]);
            rest.push(Single { var: v, rows: degree[v as usize], first });
        }
        Some(ByVariable { batches, rest, slots, pad })
    }

    /// Bytes held, for the memory estimate.
    pub(crate) fn heap_bytes(&self) -> usize {
        self.slots.len() * 4
            + self.batches.len() * std::mem::size_of::<Batch>()
            + self.rest.len() * std::mem::size_of::<Single>()
    }
}

/// Blocks of consecutive 3-literal clauses whose variables are all different.
///
/// `Sums::ByClause` must add each variable's terms in clause order. Within a
/// block that names no variable twice there is no order to keep: every term
/// goes to a different entry of `dv`, so the wide kernels read all the
/// entries, add, and write them back, instead of adding one clause after
/// another. The blocks are the ones the kernels cut: clauses `j..j + 8` (or
/// `j..j + 4`) of a `three` run, with `j` a multiple of the width.
pub(crate) struct FreeBlocks {
    /// Bit m is set when the block of eight that starts at clause m is free.
    eight: Vec<u64>,
    /// The same for blocks of four.
    four: Vec<u64>,
    /// The share of all clauses that are in free blocks of eight.
    share: f64,
}

/// Below this many variables `Block8` and `Row` can hold byte offsets.
const MAX_OFFSET_VARS: usize = 1 << 28;

/// A block of eight 3-literal clauses, taken apart once for the lean blocks.
#[repr(C)]
#[derive(PartialEq)]
pub(crate) struct Block8 {
    /// Eight times the variable of literal `i` of clause `k`, in entry `[i][k]`:
    /// its byte offset in an array of f64.
    at: [[u32; 8]; 3],
    /// Bit k of entry `i`: literal `i` of clause `k` is negated.
    neg: [u8; 3],
    /// No variable occurs twice (see `FreeBlocks`).
    free: bool,
    /// The same for the first and the last four clauses alone.
    free_half: [bool; 2],
}

/// Every block of eight in the order the wide kernels meet them.
pub(crate) fn blocks8(formula: &Formula) -> Vec<Block8> {
    let (starts, lits, table) = (formula.starts(), formula.packed(), formula.free_blocks());
    let is_free = |bits: &[u64], m: usize| bits[m / 64] >> (m % 64) & 1 != 0;
    assert!(formula.num_vars < MAX_OFFSET_VARS, "offsets do not fit in 31 bits");
    let mut out = Vec::new();
    for run in formula.runs().iter().filter(|r| r.three) {
        for m in (run.start..run.start + run.len).step_by(8).filter(|m| m + 8 <= run.start + run.len) {
            let mut b = Block8 {
                at: [[0; 8]; 3],
                neg: [0; 3],
                free: is_free(&table.eight, m),
                free_half: [is_free(&table.four, m), is_free(&table.four, m + 4)],
            };
            for k in 0..8 {
                for i in 0..3 {
                    let lit = lits[starts[m] + 3 * k + i];
                    b.at[i][k] = (lit >> 1) * 8;
                    b.neg[i] |= ((lit & 1) as u8) << k;
                }
            }
            out.push(b);
        }
    }
    out
}

/// The clauses in order, cut into stretches that the lean blocks treat alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Span {
    /// `blocks` entries of `blocks8`, from clause `start` on.
    Three { start: usize, blocks: usize },
    /// One entry of `Plan::padded`: eight clauses from `start` on.
    Padded { start: usize },
    /// `len` clauses done one after another.
    Single { start: usize, len: usize },
}

/// One literal of each of eight clauses.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Row {
    /// Eight times the variable, as in `Block8`. A clause that has no such
    /// literal names its first one's variable here and is not in `has`.
    at: [u32; 8],
    /// Bit k: the literal of clause k is negated.
    neg: u8,
    /// Bit k: clause k has such a literal.
    has: u8,
}

/// Eight consecutive clauses of any widths, as if all were as wide as the
/// widest: `Plan::rows[first..first + width]`.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Padded {
    first: usize,
    width: usize,
    /// No variable occurs twice among the literals, as in `Block8`.
    free: bool,
    free_half: [bool; 2],
}

/// Which clauses the lean blocks take together.
#[derive(PartialEq)]
pub(crate) struct Plan {
    spans: Vec<Span>,
    padded: Vec<Padded>,
    rows: Vec<Row>,
}

/// A block's rows are summed through a buffer of this many.
const PADDED_WIDTH_MAX: usize = 32;

impl Plan {
    /// The share of all clauses that are in padded blocks.
    fn padded_share(&self) -> f64 {
        let clauses: usize = self
            .spans
            .iter()
            .map(|s| match *s {
                Span::Three { blocks, .. } => 8 * blocks,
                Span::Padded { .. } => 8,
                Span::Single { len, .. } => len,
            })
            .sum();
        (8 * self.padded.len()) as f64 / clauses.max(1) as f64
    }

    /// The width of a padded block of clauses `m..m + 8`, if they can share one:
    /// each has a literal, and at least half of the places are filled.
    fn fits(formula: &Formula, m: usize) -> Option<usize> {
        let starts = &formula.starts()[m..m + 9];
        let widths = || starts.windows(2).map(|w| w[1] - w[0]);
        let widest = widths().max()?;
        let ok = widest <= PADDED_WIDTH_MAX && 8 * widest <= 2 * (starts[8] - starts[0]) && widths().all(|w| w > 0);
        ok.then_some(widest)
    }

    pub(crate) fn build(formula: &Formula) -> Plan {
        assert!(formula.num_vars < MAX_OFFSET_VARS, "offsets do not fit in 31 bits");
        let m = formula.num_clauses();
        let (starts, lits) = (formula.starts(), formula.packed());
        let mut plan = Plan { spans: Vec::new(), padded: Vec::new(), rows: Vec::new() };
        // seen[v] = the last half block that named variable v, counted from 1.
        let mut seen = vec![0usize; formula.num_vars];
        let mut half = 0;
        let mut next = 0;
        let long = formula.runs().iter().filter(|r| r.three && r.len >= 8).map(|r| (r.start, r.len / 8));
        for (stop, blocks) in long.chain([(m, 0)]) {
            while next < stop {
                let width = if next + 8 <= stop { Plan::fits(formula, next) } else { None };
                let Some(width) = width else {
                    match plan.spans.last_mut() {
                        Some(Span::Single { len, .. }) => *len += 1,
                        _ => plan.spans.push(Span::Single { start: next, len: 1 }),
                    }
                    next += 1;
                    continue;
                };
                let first = plan.rows.len();
                plan.rows.extend((0..width).map(|_| Row { at: [0; 8], neg: 0, has: 0 }));
                let rows = &mut plan.rows[first..];
                let mut free_half = [true; 2];
                let mut apart = true;
                for k in 0..8 {
                    half += usize::from(k % 4 == 0);
                    let c = &lits[starts[next + k]..starts[next + k + 1]];
                    for (i, row) in rows.iter_mut().enumerate() {
                        let lit = *c.get(i).unwrap_or(&(c[0] & !1));
                        row.at[k] = (lit >> 1) * 8;
                        row.neg |= ((lit & 1) as u8) << k;
                        row.has |= u8::from(i < c.len()) << k;
                    }
                    for &lit in c {
                        let v = (lit >> 1) as usize;
                        free_half[k / 4] &= seen[v] != half;
                        apart &= k < 4 || seen[v] != half - 1;
                        seen[v] = half;
                    }
                }
                plan.spans.push(Span::Padded { start: next });
                plan.padded.push(Padded { first, width, free: apart && free_half == [true; 2], free_half });
                next += 8;
            }
            if blocks > 0 {
                plan.spans.push(Span::Three { start: stop, blocks });
                next = stop + 8 * blocks;
            }
        }
        plan
    }

    /// Bytes held, for the memory estimate.
    pub(crate) fn heap_bytes(&self) -> usize {
        std::mem::size_of_val(&self.spans[..])
            + std::mem::size_of_val(&self.padded[..])
            + std::mem::size_of_val(&self.rows[..])
    }
}

impl FreeBlocks {
    pub(crate) fn build(formula: &Formula) -> FreeBlocks {
        let words = formula.num_clauses() / 64 + 1;
        let mut t = FreeBlocks { eight: vec![0; words], four: vec![0; words], share: 0.0 };
        let starts = formula.starts();
        let lits = formula.packed();
        // seen[v] = the last block that named variable v, counted from 1.
        let mut seen = vec![0u32; formula.num_vars];
        let mut stamp = 0u32;
        for (width, bits) in [(8, &mut t.eight), (4, &mut t.four)] {
            for run in formula.runs().iter().filter(|r| r.three) {
                let mut j = 0;
                while j + width <= run.len {
                    let m = run.start + j;
                    stamp = stamp.wrapping_add(1);
                    if stamp == 0 {
                        seen.fill(0);
                        stamp = 1;
                    }
                    let mut free = true;
                    for &lit in &lits[starts[m]..starts[m + width]] {
                        let v = (lit >> 1) as usize;
                        free &= seen[v] != stamp;
                        seen[v] = stamp;
                    }
                    if free {
                        bits[m / 64] |= 1 << (m % 64);
                    }
                    j += width;
                }
            }
        }
        let free: usize = t.eight.iter().map(|w| w.count_ones() as usize).sum();
        t.share = (8 * free) as f64 / formula.num_clauses().max(1) as f64;
        t
    }

    /// Bytes held, for the memory estimate.
    pub(crate) fn heap_bytes(&self) -> usize {
        (self.eight.len() + self.four.len()) * 8
    }
}

/// `dv[n]` = the terms of variable n added in clause order, starting from 0.0.
///
/// Safety: `pairs` has two entries for every slot in `t.slots` (including the
/// pad), and `dv` has an entry for every variable in `t`.
#[inline(never)]
unsafe fn sum_by_variable(t: &ByVariable, pairs: &[f64], dv: &mut [f64]) {
    let pairs = pairs.as_ptr();
    let slots = t.slots.as_ptr();
    let dv = dv.as_mut_ptr();
    for b in &t.batches {
        let mut acc = [0.0f64; 8];
        let mut row = slots.add(b.first);
        for _ in 0..b.rows {
            for (w, a) in acc.iter_mut().enumerate() {
                let e = *row.add(w) as usize;
                *a = (*a + *pairs.add(2 * e)) + *pairs.add(2 * e + 1);
            }
            row = row.add(8);
        }
        for (w, a) in acc.iter().enumerate() {
            *dv.add(b.vars[w] as usize) = *a;
        }
    }
    for r in &t.rest {
        let mut acc = 0.0f64;
        for k in 0..r.rows as usize {
            let e = *slots.add(r.first + k) as usize;
            acc = (acc + *pairs.add(2 * e)) + *pairs.add(2 * e + 1);
        }
        *dv.add(r.var as usize) = acc;
    }
}

/// Compute all derivatives with the given kernel, summing in the order
/// `Sums::best` picks for the formula.
///
/// Panics if `kernel` needs CPU features this machine lacks, or if the state
/// and derivative buffers do not match the formula's size.
pub fn compute_derivatives_with(
    kernel: Kernel,
    formula: &Formula,
    state: &DmmState,
    params: &Params,
    derivs: &mut Derivatives,
) {
    let reads = Reads::best(kernel);
    let sums = Sums::best(kernel, reads, params, formula);
    compute_derivatives_using(kernel, sums, reads, formula, state, params, derivs)
}

/// Compute all derivatives with the given kernel and order of summation.
/// `Sums::ByVariable` falls back to `ByClause` on a formula too large for it.
pub fn compute_derivatives_in(
    kernel: Kernel,
    sums: Sums,
    formula: &Formula,
    state: &DmmState,
    params: &Params,
    derivs: &mut Derivatives,
) {
    compute_derivatives_using(kernel, sums, Reads::best(kernel), formula, state, params, derivs)
}

/// The same, with the way of reading scattered numbers given too (the scalar
/// kernel has only one).
pub fn compute_derivatives_using(
    kernel: Kernel,
    sums: Sums,
    #[cfg_attr(not(target_arch = "x86_64"), allow(unused_variables))] reads: Reads,
    formula: &Formula,
    state: &DmmState,
    params: &Params,
    derivs: &mut Derivatives,
) {
    let m = formula.num_clauses();
    let n = formula.num_vars;
    // The kernels index without bounds checks; these are the bounds.
    assert!(state.v.len() == n && derivs.dv.len() == n, "voltage buffers do not match the formula");
    assert!(
        state.x_s.len() == m
            && state.x_l.len() == m
            && state.alpha_m.len() == m
            && derivs.dx_s.len() == m
            && derivs.dx_l.len() == m
            && derivs.c_m.len() == m,
        "clause buffers do not match the formula"
    );
    let by_variable = match sums {
        Sums::ByVariable => formula.by_variable(),
        Sums::ByClause => None,
    };
    if let Some(t) = by_variable {
        // Two entries per literal and two for the pad. Every literal's entries
        // are rewritten on each call; only the pad keeps its -0.0.
        let len = 2 * (t.pad as usize) + 2;
        assert_eq!(t.pad as usize, formula.total_literals());
        if derivs.pairs.len() != len {
            derivs.pairs.clear();
            derivs.pairs.resize(len, -0.0);
        }
    }
    // Only the wide kernels cut blocks, and only when summing by clause.
    let free = (by_variable.is_none() && kernel != Kernel::Scalar).then(|| formula.free_blocks());
    if let Some(t) = free {
        assert!(t.eight.len() > m / 64 && t.four.len() > m / 64, "block table does not match the formula");
    }
    let mut io = Io {
        starts: formula.starts(),
        lits: formula.packed(),
        v: &state.v,
        x_s: &state.x_s,
        x_l: &state.x_l,
        alpha_m: &state.alpha_m,
        dv: &mut derivs.dv,
        dx_s: &mut derivs.dx_s,
        dx_l: &mut derivs.dx_l,
        c_m: &mut derivs.c_m,
        pairs: &mut derivs.pairs,
        free8: free.map_or(&[], |t| &t.eight),
        free4: free.map_or(&[], |t| &t.four),
    };
    let p = Consts {
        beta: params.beta,
        gamma: params.gamma,
        delta: params.delta,
        epsilon: params.epsilon,
        zeta: params.zeta,
        activity_threshold: params.activity_threshold,
        rigidity_linear: params.rigidity_linear,
    };
    // The lean blocks leave out clause skipping, and rely on |v| <= 1, which
    // every integrator keeps by clamping.
    let lean = by_variable.is_none()
        && kernel != Kernel::Scalar
        && p.activity_threshold <= 0.0
        && n < MAX_OFFSET_VARS
        && max_abs(kernel, &state.v) <= 1.0;
    assert!(kernel.runnable(), "this CPU cannot run the {} kernel", kernel.name());
    // Safety: the asserts above bound every clause index; `Formula` guarantees
    // each packed variable is below `num_vars` and that runs cover clauses
    // 0..m with `three` only on 3-literal clauses of distinct variables;
    // `pairs` was sized for `by_variable`, and `free` checked, just above; and
    // the SIMD kernels run only where their CPU features were detected.
    unsafe {
        match (kernel, by_variable) {
            (Kernel::Scalar, None) => {
                io.dv.fill(0.0);
                clauses::<false>(formula, &p, &mut io);
            }
            #[cfg(target_arch = "aarch64")]
            (Kernel::Neon, None) if lean => {
                io.dv.fill(0.0);
                neon::lean(formula, &p, &mut io);
            }
            // Clause skipping and sums by variable: one clause at a time.
            #[cfg(target_arch = "aarch64")]
            (Kernel::Neon, None) => {
                io.dv.fill(0.0);
                clauses::<false>(formula, &p, &mut io);
            }
            #[cfg(target_arch = "aarch64")]
            (Kernel::Neon, Some(t)) => {
                clauses::<true>(formula, &p, &mut io);
                sum_by_variable(t, io.pairs, io.dv);
            }
            (Kernel::Scalar, Some(t)) => {
                clauses::<true>(formula, &p, &mut io);
                sum_by_variable(t, io.pairs, io.dv);
            }
            #[cfg(target_arch = "x86_64")]
            (Kernel::Avx2, None) => {
                io.dv.fill(0.0);
                match (reads, lean) {
                    (Reads::Gather, true) => x86::avx2_lean::<true>(formula, &p, &mut io),
                    (Reads::Loads, true) => x86::avx2_lean::<false>(formula, &p, &mut io),
                    (Reads::Gather, false) => x86::avx2::<false, true>(formula, &p, &mut io),
                    (Reads::Loads, false) => x86::avx2::<false, false>(formula, &p, &mut io),
                }
            }
            #[cfg(target_arch = "x86_64")]
            (Kernel::Avx2, Some(t)) => {
                match reads {
                    Reads::Gather => x86::avx2::<true, true>(formula, &p, &mut io),
                    Reads::Loads => x86::avx2::<true, false>(formula, &p, &mut io),
                }
                sum_by_variable(t, io.pairs, io.dv);
            }
            #[cfg(target_arch = "x86_64")]
            (Kernel::Avx512, None) => {
                io.dv.fill(0.0);
                match (reads, lean) {
                    (Reads::Gather, true) => x86::avx512_lean::<true>(formula, &p, &mut io),
                    (Reads::Loads, true) => x86::avx512_lean::<false>(formula, &p, &mut io),
                    (Reads::Gather, false) => x86::avx512::<false, true>(formula, &p, &mut io),
                    (Reads::Loads, false) => x86::avx512::<false, false>(formula, &p, &mut io),
                }
            }
            #[cfg(target_arch = "x86_64")]
            (Kernel::Avx512, Some(t)) => {
                match reads {
                    Reads::Gather => x86::avx512::<true, true>(formula, &p, &mut io),
                    Reads::Loads => x86::avx512::<true, false>(formula, &p, &mut io),
                }
                sum_by_variable(t, io.pairs, io.dv);
            }
            #[allow(unreachable_patterns)]
            _ => unreachable!("this kernel is not runnable here"),
        }
    }
}

/// Explicit Euler update of the whole state from `derivs`, with clamping.
/// Element by element this is the plain loop; the kernel only decides how wide
/// the compiler may vectorize it.
pub fn euler_update(kernel: Kernel, state: &mut DmmState, derivs: &Derivatives, dt: f64) {
    assert!(
        state.x_l.len() == derivs.dx_l.len()
            && state.x_s.len() == derivs.dx_s.len()
            && state.v.len() == derivs.dv.len(),
        "state and derivative buffers differ in size"
    );
    match kernel {
        #[cfg(target_arch = "x86_64")]
        Kernel::Avx2 if kernel.runnable() => unsafe { x86::euler_update_avx2(state, derivs, dt) },
        #[cfg(target_arch = "x86_64")]
        Kernel::Avx512 if kernel.runnable() => unsafe { x86::euler_update_avx512(state, derivs, dt) },
        _ => euler_update_body(state, derivs, dt),
    }
}

#[inline(always)]
fn euler_update_body(state: &mut DmmState, derivs: &Derivatives, dt: f64) {
    let max_xl = state.max_xl;
    for (x, &dx) in state.x_l.iter_mut().zip(&derivs.dx_l) {
        *x = (*x + dx * dt).clamp(1.0, max_xl);
    }
    for (x, &dx) in state.x_s.iter_mut().zip(&derivs.dx_s) {
        *x = (*x + dx * dt).clamp(0.0, 1.0);
    }
    for (x, &dx) in state.v.iter_mut().zip(&derivs.dv) {
        *x = (*x + dx * dt).clamp(-1.0, 1.0);
    }
}

/// `out[i] = f([ins[0][i], ins[1][i], ...])` for every i, compiled once per
/// kernel so that the compiler may use its vectors. Rust never fuses or
/// reorders operations, so the kernel changes no bit.
pub fn map<const K: usize>(
    kernel: Kernel,
    out: &mut [f64],
    ins: [&[f64]; K],
    f: impl Fn([f64; K]) -> f64,
) {
    assert!(ins.iter().all(|x| x.len() == out.len()), "buffers differ in size");
    match kernel {
        #[cfg(target_arch = "x86_64")]
        Kernel::Avx2 if kernel.runnable() => unsafe { x86::map_avx2(out, ins, f) },
        #[cfg(target_arch = "x86_64")]
        Kernel::Avx512 if kernel.runnable() => unsafe { x86::map_avx512(out, ins, f) },
        _ => map_body(out, ins, f),
    }
}

#[inline(always)]
fn map_body<const K: usize>(out: &mut [f64], ins: [&[f64]; K], f: impl Fn([f64; K]) -> f64) {
    let n = out.len();
    let ins = ins.map(|x| &x[..n]);
    for (i, out) in out.iter_mut().enumerate() {
        // Safety: every slice was cut to n entries above.
        *out = f(std::array::from_fn(|k| unsafe { *ins[k].get_unchecked(i) }));
    }
}

/// C_m of every clause (Eq. 1): `clause_constraint` for all of them at once.
pub fn clause_constraints(kernel: Kernel, formula: &Formula, v: &[f64], c_m: &mut [f64]) {
    assert!(v.len() == formula.num_vars && c_m.len() == formula.num_clauses(), "buffers do not match the formula");
    assert!(kernel.runnable(), "this CPU cannot run the {} kernel", kernel.name());
    let single = |c_m: &mut [f64], clauses: std::ops::Range<usize>| {
        for m in clauses {
            c_m[m] = clause_constraint(formula, m, v);
        }
    };
    if kernel == Kernel::Scalar || formula.num_vars >= MAX_OFFSET_VARS {
        return single(c_m, 0..c_m.len());
    }
    let plan = formula.plan();
    #[cfg(target_arch = "x86_64")]
    let gather = Reads::best(kernel) == Reads::Gather;
    #[cfg(target_arch = "aarch64")]
    let mut threes = formula.blocks8().iter();
    let mut others = plan.padded.iter();
    for span in &plan.spans {
        match *span {
            Span::Single { start, len } => single(c_m, start..start + len),
            Span::Three { start, blocks } => {
                let c = &mut c_m[start..start + 8 * blocks];
                // Safety: three literals per entry of `c`, variables below `num_vars`
                // (kept by `Formula`), and the CPU can run the kernel.
                #[cfg(target_arch = "x86_64")]
                unsafe {
                    let lits = &formula.packed()[formula.starts()[start]..][..24 * blocks];
                    match (kernel, gather) {
                        (Kernel::Avx512, true) => x86::constraints8::<true>(lits, v, c),
                        (Kernel::Avx512, false) => x86::constraints8::<false>(lits, v, c),
                        (_, true) => x86::constraints4::<true>(lits, v, c),
                        (_, false) => x86::constraints4::<false>(lits, v, c),
                    };
                }
                #[cfg(target_arch = "aarch64")]
                for c in c.chunks_exact_mut(8) {
                    let b = threes.next().expect("a block for every eight clauses");
                    // Safety: offsets of variables below `num_vars`.
                    unsafe { neon::constraints(b, v, c.try_into().unwrap()) };
                }
                #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
                let _ = c;
            }
            Span::Padded { start } => {
                let b = others.next().expect("an entry for every padded block");
                let rows = &plan.rows[b.first..b.first + b.width];
                let c: &mut [f64; 8] = (&mut c_m[start..start + 8]).try_into().unwrap();
                // Safety: as above; a row's offsets are those of its literals.
                #[cfg(target_arch = "x86_64")]
                unsafe {
                    match (kernel, gather) {
                        (Kernel::Avx512, true) => x86::padded_constraints8::<true>(rows, v, c),
                        (Kernel::Avx512, false) => x86::padded_constraints8::<false>(rows, v, c),
                        (_, true) => x86::padded_constraints4::<true>(rows, v, c),
                        (_, false) => x86::padded_constraints4::<false>(rows, v, c),
                    };
                }
                #[cfg(target_arch = "aarch64")]
                unsafe {
                    neon::padded_constraints(rows, v, c)
                };
                #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
                let _ = (rows, c);
            }
        }
    }
}

/// Largest absolute value in `xs`, or 0 for an empty slice. NaN entries are
/// ignored, as `f64::max` ignores them.
pub fn max_abs(kernel: Kernel, xs: &[f64]) -> f64 {
    match kernel {
        #[cfg(target_arch = "x86_64")]
        Kernel::Avx2 if kernel.runnable() => unsafe { x86::max_abs_avx2(xs) },
        #[cfg(target_arch = "x86_64")]
        Kernel::Avx512 if kernel.runnable() => unsafe { x86::max_abs_avx512(xs) },
        _ => max_abs_body(xs),
    }
}

/// `max(floor, largest entry of xs)`, ignoring NaN entries.
pub fn max_with(kernel: Kernel, xs: &[f64], floor: f64) -> f64 {
    match kernel {
        #[cfg(target_arch = "x86_64")]
        Kernel::Avx2 if kernel.runnable() => unsafe { x86::max_with_avx2(xs, floor) },
        #[cfg(target_arch = "x86_64")]
        Kernel::Avx512 if kernel.runnable() => unsafe { x86::max_with_avx512(xs, floor) },
        _ => max_with_body(xs, floor),
    }
}

/// A maximum is the same in any order, so eight running maxima side by side
/// give the bits of the one-at-a-time loop and let the compiler use SIMD.
#[inline(always)]
fn max_abs_body(xs: &[f64]) -> f64 {
    let mut acc = [0.0f64; 8];
    let mut chunks = xs.chunks_exact(8);
    for c in &mut chunks {
        for j in 0..8 {
            let a = c[j].abs();
            acc[j] = if a > acc[j] { a } else { acc[j] };
        }
    }
    let mut best = 0.0f64;
    for &a in &acc {
        best = if a > best { a } else { best };
    }
    for &x in chunks.remainder() {
        let a = x.abs();
        best = if a > best { a } else { best };
    }
    best
}

#[inline(always)]
fn max_with_body(xs: &[f64], floor: f64) -> f64 {
    let mut acc = [floor; 8];
    let mut chunks = xs.chunks_exact(8);
    for c in &mut chunks {
        for j in 0..8 {
            acc[j] = if c[j] > acc[j] { c[j] } else { acc[j] };
        }
    }
    let mut best = floor;
    for &a in acc.iter().chain(chunks.remainder()) {
        best = if a > best { a } else { best };
    }
    best
}

struct Consts {
    beta: f64,
    gamma: f64,
    delta: f64,
    epsilon: f64,
    zeta: f64,
    activity_threshold: f64,
    rigidity_linear: bool,
}

struct Io<'a> {
    starts: &'a [usize],
    lits: &'a [u32],
    v: &'a [f64],
    x_s: &'a [f64],
    x_l: &'a [f64],
    alpha_m: &'a [f64],
    dv: &'a mut [f64],
    dx_s: &'a mut [f64],
    dx_l: &'a mut [f64],
    c_m: &'a mut [f64],
    /// Two entries per literal slot, for `Sums::ByVariable` (empty otherwise).
    pairs: &'a mut [f64],
    /// `FreeBlocks` bit sets, for `Sums::ByClause` (empty otherwise).
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    free8: &'a [u64],
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    free4: &'a [u64],
}

/// Sign bit of an f64: set when the packed literal is negated.
#[inline(always)]
fn sign_of(lit: u32) -> u64 {
    ((lit & 1) as u64) << 63
}

/// `x` times a polarity of +1 (`sign` clear) or -1 (`sign` set).
#[inline(always)]
fn flip(x: f64, sign: u64) -> f64 {
    f64::from_bits(x.to_bits() ^ sign)
}

/// `a` if `c`, else `b`, as bit masks rather than a branch.
#[inline(always)]
fn pick_bits(c: bool, a: u64, b: u64) -> u64 {
    let mask = (c as u64).wrapping_neg();
    (a & mask) | (b & !mask)
}

/// `a` if `c`, else `b`, without a branch. Returns the chosen value's exact bits.
#[inline(always)]
fn pick(c: bool, a: f64, b: f64) -> f64 {
    f64::from_bits(pick_bits(c, a.to_bits(), b.to_bits()))
}

/// One clause of any width, exactly as the original loop: the minimum search
/// keeps the first literal on ties, the gradient term goes to every literal in
/// order, then the rigidity term to the minimum literal.
///
/// With `BY_VARIABLE` the terms go to the literals' buffer entries instead of
/// `dv`. The rigidity term is then filed under the last literal of the clause
/// on the minimum literal's variable, so that it still follows every gradient
/// term the clause adds to that variable.
///
/// Safety: `m` is a clause index and every buffer in `io` has the formula's size.
#[inline(always)]
unsafe fn clause_any<const BY_VARIABLE: bool>(m: usize, p: &Consts, io: &mut Io) {
    let s = *io.starts.get_unchecked(m);
    let e = *io.starts.get_unchecked(m + 1);
    let lits = io.lits.get_unchecked(s..e);

    // L_i = ½(1 - q_i v_i). Both minima start at 1, the largest value of L: a
    // missing literal (unit or empty clause) counts as false.
    let mut min_val = 1.0f64;
    let mut second = 1.0f64;
    let mut min_idx = 0usize;
    for (i, &lit) in lits.iter().enumerate() {
        let l = 0.5 * (1.0 - flip(*io.v.get_unchecked((lit >> 1) as usize), sign_of(lit)));
        if l < min_val {
            second = min_val;
            min_val = l;
            min_idx = i;
        } else if l < second {
            second = l;
        }
    }

    let c_m = min_val;
    let xs = *io.x_s.get_unchecked(m);
    let xl = *io.x_l.get_unchecked(m);
    *io.c_m.get_unchecked_mut(m) = c_m;
    *io.dx_s.get_unchecked_mut(m) = p.beta * (xs + p.epsilon) * (c_m - p.gamma);
    *io.dx_l.get_unchecked_mut(m) = *io.alpha_m.get_unchecked(m) * (c_m - p.delta);

    // Activity-based clause skipping: when C_m and x_s are both below the
    // threshold, the clause's voltage contributions are negligible.
    let thr = p.activity_threshold;
    let skipped = thr > 0.0 && c_m < thr && xs < thr;
    if BY_VARIABLE {
        // Nothing to add is written as -0.0, which leaves any sum as it is.
        io.pairs.get_unchecked_mut(2 * s..2 * e).fill(-0.0);
    }
    if skipped || lits.is_empty() {
        return;
    }

    let fs = xl * xs;
    for (i, &lit) in lits.iter().enumerate() {
        let others = if i == min_idx { second } else { min_val };
        let g = flip(fs, sign_of(lit)) * others;
        if BY_VARIABLE {
            *io.pairs.get_unchecked_mut(2 * (s + i)) = g;
        } else {
            *io.dv.get_unchecked_mut((lit >> 1) as usize) += g;
        }
    }
    let lit = *lits.get_unchecked(min_idx);
    let var = (lit >> 1) as usize;
    let r_nm = 0.5 * (flip(1.0, sign_of(lit)) - *io.v.get_unchecked(var));
    let c_factor = if p.rigidity_linear { 1.0 } else { c_m };
    let h = (1.0 + p.zeta * xl) * c_factor * (1.0 - xs) * r_nm;
    if BY_VARIABLE {
        let mut last = min_idx;
        for (i, &other) in lits.iter().enumerate().skip(min_idx + 1) {
            if (other >> 1) as usize == var {
                last = i;
            }
        }
        *io.pairs.get_unchecked_mut(2 * (s + last) + 1) = h;
    } else {
        *io.dv.get_unchecked_mut(var) += h;
    }
}

/// One 3-literal clause on three different variables, without branches that
/// depend on the voltages. Same arithmetic as `clause_any`.
///
/// Safety: as `clause_any`, and clause `m` is clause `j` of a `three` run of
/// `len` clauses whose first literal is at offset `s0`.
#[inline(always)]
unsafe fn clause_three<const BY_VARIABLE: bool>(
    m: usize,
    s0: usize,
    j: usize,
    len: usize,
    p: &Consts,
    io: &mut Io,
) {
    let s = s0 + 3 * j;
    let a = *io.lits.get_unchecked(s);
    let b = *io.lits.get_unchecked(s + 1);
    let c = *io.lits.get_unchecked(s + 2);
    let (ia, ib, ic) = ((a >> 1) as usize, (b >> 1) as usize, (c >> 1) as usize);
    let (sa, sb, sc) = (sign_of(a), sign_of(b), sign_of(c));
    let va = *io.v.get_unchecked(ia);
    let vb = *io.v.get_unchecked(ib);
    let vc = *io.v.get_unchecked(ic);
    let l0 = 0.5 * (1.0 - flip(va, sa));
    let l1 = 0.5 * (1.0 - flip(vb, sb));
    let l2 = 0.5 * (1.0 - flip(vc, sc));

    // The minimum search of `clause_any`, unrolled: after literal 0 the second
    // minimum is still 1. `pick` keeps the compiler from turning these into
    // branches, which the processor cannot predict here.
    let mut mn = pick(l0 < 1.0, l0, 1.0);
    let mut sec = 1.0;
    let lt1 = l1 < mn;
    sec = pick(lt1, mn, pick(l1 < sec, l1, sec));
    mn = pick(lt1, l1, mn);
    let lt2 = l2 < mn;
    sec = pick(lt2, mn, pick(l2 < sec, l2, sec));
    mn = pick(lt2, l2, mn);
    // The minimum literal: 2 if it won last, else 1 if it beat literal 0, else 0.
    let k2 = lt2;
    let k1 = lt1 & !lt2;
    let k0 = !(lt1 | lt2);

    let xs = *io.x_s.get_unchecked(m);
    let xl = *io.x_l.get_unchecked(m);
    *io.c_m.get_unchecked_mut(m) = mn;
    *io.dx_s.get_unchecked_mut(m) = p.beta * (xs + p.epsilon) * (mn - p.gamma);
    *io.dx_l.get_unchecked_mut(m) = *io.alpha_m.get_unchecked(m) * (mn - p.delta);

    let thr = p.activity_threshold;
    let skipped = thr > 0.0 && mn < thr && xs < thr;
    if skipped && !BY_VARIABLE {
        return;
    }

    let fs = xl * xs;
    let g0 = flip(fs, sa) * pick(k0, sec, mn);
    let g1 = flip(fs, sb) * pick(k1, sec, mn);
    let g2 = flip(fs, sc) * pick(k2, sec, mn);
    let smin = pick_bits(k2, sc, pick_bits(k1, sb, sa));
    let vmin = pick(k2, vc, pick(k1, vb, va));
    let r_nm = 0.5 * (flip(1.0, smin) - vmin);
    let c_factor = if p.rigidity_linear { 1.0 } else { mn };
    let h = (1.0 + p.zeta * xl) * c_factor * (1.0 - xs) * r_nm;
    // The minimum literal gets the rigidity term after its gradient term; the
    // others get -0.0, which changes nothing.
    let h0 = pick(k0, h, -0.0);
    let h1 = pick(k1, h, -0.0);
    let h2 = pick(k2, h, -0.0);
    if BY_VARIABLE {
        let out = io.pairs.as_mut_ptr().add(2 * (s0 + j));
        let step = 2 * len;
        let keep = !skipped;
        *out = pick(keep, g0, -0.0);
        *out.add(1) = pick(keep, h0, -0.0);
        *out.add(step) = pick(keep, g1, -0.0);
        *out.add(step + 1) = pick(keep, h1, -0.0);
        *out.add(2 * step) = pick(keep, g2, -0.0);
        *out.add(2 * step + 1) = pick(keep, h2, -0.0);
    } else {
        // The three variables differ, so the sums do not feed each other.
        let da = *io.dv.get_unchecked(ia) + g0;
        let db = *io.dv.get_unchecked(ib) + g1;
        let dc = *io.dv.get_unchecked(ic) + g2;
        *io.dv.get_unchecked_mut(ia) = da + h0;
        *io.dv.get_unchecked_mut(ib) = db + h1;
        *io.dv.get_unchecked_mut(ic) = dc + h2;
    }
}

/// Every clause, one at a time.
///
/// Safety: see `compute_derivatives_in`.
#[inline(always)]
unsafe fn clauses<const BY_VARIABLE: bool>(formula: &Formula, p: &Consts, io: &mut Io) {
    for run in formula.runs() {
        if run.three {
            let s0 = *io.starts.get_unchecked(run.start);
            for j in 0..run.len {
                clause_three::<BY_VARIABLE>(run.start + j, s0, j, run.len, p, io);
            }
        } else {
            for m in run.start..run.start + run.len {
                clause_any::<BY_VARIABLE>(m, p, io);
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod neon;

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::*;
    use std::arch::x86_64::*;

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn euler_update_avx2(state: &mut DmmState, derivs: &Derivatives, dt: f64) {
        euler_update_body(state, derivs, dt)
    }

    #[target_feature(enable = "avx512f,avx2")]
    pub(super) unsafe fn euler_update_avx512(state: &mut DmmState, derivs: &Derivatives, dt: f64) {
        euler_update_body(state, derivs, dt)
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn max_abs_avx2(xs: &[f64]) -> f64 {
        max_abs_body(xs)
    }

    #[target_feature(enable = "avx512f,avx2")]
    pub(super) unsafe fn max_abs_avx512(xs: &[f64]) -> f64 {
        max_abs_body(xs)
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn max_with_avx2(xs: &[f64], floor: f64) -> f64 {
        max_with_body(xs, floor)
    }

    #[target_feature(enable = "avx512f,avx2")]
    pub(super) unsafe fn max_with_avx512(xs: &[f64], floor: f64) -> f64 {
        max_with_body(xs, floor)
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn map_avx2<const K: usize>(
        out: &mut [f64],
        ins: [&[f64]; K],
        f: impl Fn([f64; K]) -> f64,
    ) {
        map_body(out, ins, f)
    }

    #[target_feature(enable = "avx512f,avx2")]
    pub(super) unsafe fn map_avx512<const K: usize>(
        out: &mut [f64],
        ins: [&[f64]; K],
        f: impl Fn([f64; K]) -> f64,
    ) {
        map_body(out, ins, f)
    }

    /// C_m of 3-literal clauses, eight at a time; returns how many are done.
    /// `lits` has three packed literals for each entry of `c_m`.
    #[target_feature(enable = "avx512f,avx2")]
    pub(super) unsafe fn constraints8<const GATHER: bool>(lits: &[u32], v: &[f64], c_m: &mut [f64]) -> usize {
        let one = _mm512_set1_pd(1.0);
        let every_third = _mm256_setr_epi32(0, 3, 6, 9, 12, 15, 18, 21);
        let blocks = c_m.len() / 8;
        for b in 0..blocks {
            let lp = lits.as_ptr().add(24 * b);
            let mut min = _mm512_set1_pd(2.0);
            for i in 0..3 {
                let lit = _mm256_i32gather_epi32::<4>(lp.add(i) as *const i32, every_third);
                let x = read8::<GATHER>(v.as_ptr(), _mm256_srli_epi32::<1>(lit), lp.add(i));
                let sign = _mm512_slli_epi64::<63>(_mm512_cvtepu32_epi64(lit));
                let x = _mm512_castsi512_pd(_mm512_xor_si512(_mm512_castpd_si512(x), sign));
                // The second operand where either is NaN, as `val < min_val` keeps it.
                min = _mm512_min_pd(_mm512_sub_pd(one, x), min);
            }
            _mm512_storeu_pd(c_m.as_mut_ptr().add(8 * b), _mm512_mul_pd(_mm512_set1_pd(0.5), min));
        }
        8 * blocks
    }

    /// The same, four at a time.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn constraints4<const GATHER: bool>(lits: &[u32], v: &[f64], c_m: &mut [f64]) -> usize {
        let one = _mm256_set1_pd(1.0);
        let blocks = c_m.len() / 4;
        for b in 0..blocks {
            let lp = lits.as_ptr().add(12 * b);
            let mut min = _mm256_set1_pd(2.0);
            for i in 0..3 {
                let at = |k: usize| *lp.add(3 * k + i) as i32;
                let lit = _mm_setr_epi32(at(0), at(1), at(2), at(3));
                let x = read4::<GATHER>(v.as_ptr(), _mm_srli_epi32::<1>(lit), lp.add(i));
                let sign = _mm256_slli_epi64::<63>(_mm256_cvtepu32_epi64(lit));
                let x = _mm256_xor_pd(x, _mm256_castsi256_pd(sign));
                min = _mm256_min_pd(_mm256_sub_pd(one, x), min);
            }
            _mm256_storeu_pd(c_m.as_mut_ptr().add(4 * b), _mm256_mul_pd(_mm256_set1_pd(0.5), min));
        }
        4 * blocks
    }

    /// Adds the gradient and rigidity terms of `N` clauses to `dv`, one clause
    /// after another. `idx[i][j]` is the variable of literal `i` of clause `j`,
    /// `g[i][j]` its gradient term and `g[3 + i][j]` its rigidity term or -0.0.
    #[inline(always)]
    unsafe fn add_in_order<const N: usize>(
        dv: *mut f64,
        idx: &[[u32; N]; 3],
        g: &[[f64; N]; 6],
        skip: u32,
    ) {
        for j in 0..N {
            if skip & (1 << j) != 0 {
                continue;
            }
            let (ia, ib, ic) = (idx[0][j] as usize, idx[1][j] as usize, idx[2][j] as usize);
            let da = *dv.add(ia) + g[0][j];
            let db = *dv.add(ib) + g[1][j];
            let dc = *dv.add(ic) + g[2][j];
            *dv.add(ia) = da + g[3][j];
            *dv.add(ib) = db + g[4][j];
            *dv.add(ic) = dc + g[5][j];
        }
    }

    /// The entry of `base` that belongs to the packed literal at `lit`: entry
    /// `lit >> 1`, that is, byte offset `(lit & !1) * 4`.
    #[inline(always)]
    unsafe fn entry(base: *const f64, lit: *const u32) -> *const f64 {
        base.byte_add((*lit & !1) as usize * 4)
    }

    /// `base[idx[k]]` for eight lanes. `lits` points at the packed literal of
    /// lane 0; those of the next lanes follow three apart.
    #[inline]
    #[target_feature(enable = "avx512f,avx2")]
    unsafe fn read8<const GATHER: bool>(base: *const f64, idx: __m256i, lits: *const u32) -> __m512d {
        if GATHER {
            _mm512_i32gather_pd::<8>(idx, base)
        } else {
            let lo = read4::<false>(base, _mm_setzero_si128(), lits);
            let hi = read4::<false>(base, _mm_setzero_si128(), lits.add(12));
            _mm512_insertf64x4::<1>(_mm512_castpd256_pd512(lo), hi)
        }
    }

    /// The same for four lanes.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn read4<const GATHER: bool>(base: *const f64, idx: __m128i, lits: *const u32) -> __m256d {
        if GATHER {
            _mm256_i32gather_pd::<8>(base, idx)
        } else {
            // Volatile only so that the compiler keeps four loads: it may
            // turn plain ones back into the gather this branch avoids.
            let x = |k: usize| std::ptr::read_volatile(entry(base, lits.add(3 * k)));
            _mm256_setr_pd(x(0), x(1), x(2), x(3))
        }
    }

    /// Eight consecutive 3-literal clauses: clauses `j..j + 8` of a `three`
    /// run of `len` clauses whose first clause is `m0` and first literal is at
    /// offset `s0`. Lane k of every vector belongs to clause m0 + j + k.
    #[inline]
    #[target_feature(enable = "avx512f,avx2")]
    unsafe fn block8<const BY_VARIABLE: bool, const GATHER: bool>(
        m0: usize,
        s0: usize,
        j: usize,
        len: usize,
        free: bool,
        p: &Consts,
        io: &mut Io,
    ) {
        let m = m0 + j;
        let s = s0 + 3 * j;
        // 24 packed literals, taken apart into literal 0, 1 and 2 of each clause.
        let lp = io.lits.as_ptr().add(s);
        let lo = _mm512_loadu_si512(lp as *const _);
        let hi = _mm512_castsi256_si512(_mm256_loadu_si256(lp.add(16) as *const _));
        let pick0 = _mm512_setr_epi32(0, 3, 6, 9, 12, 15, 18, 21, 0, 0, 0, 0, 0, 0, 0, 0);
        let pick1 = _mm512_setr_epi32(1, 4, 7, 10, 13, 16, 19, 22, 0, 0, 0, 0, 0, 0, 0, 0);
        let pick2 = _mm512_setr_epi32(2, 5, 8, 11, 14, 17, 20, 23, 0, 0, 0, 0, 0, 0, 0, 0);
        let a = _mm512_castsi512_si256(_mm512_permutex2var_epi32(lo, pick0, hi));
        let b = _mm512_castsi512_si256(_mm512_permutex2var_epi32(lo, pick1, hi));
        let c = _mm512_castsi512_si256(_mm512_permutex2var_epi32(lo, pick2, hi));
        let bit = _mm256_set1_epi32(1);
        let ia = _mm256_srli_epi32::<1>(a);
        let ib = _mm256_srli_epi32::<1>(b);
        let ic = _mm256_srli_epi32::<1>(c);
        let sa = _mm512_slli_epi64::<63>(_mm512_cvtepu32_epi64(_mm256_and_si256(a, bit)));
        let sb = _mm512_slli_epi64::<63>(_mm512_cvtepu32_epi64(_mm256_and_si256(b, bit)));
        let sc = _mm512_slli_epi64::<63>(_mm512_cvtepu32_epi64(_mm256_and_si256(c, bit)));
        let vp = io.v.as_ptr();
        let va = read8::<GATHER>(vp, ia, lp.add(0));
        let vb = read8::<GATHER>(vp, ib, lp.add(1));
        let vc = read8::<GATHER>(vp, ic, lp.add(2));

        let one = _mm512_set1_pd(1.0);
        let half = _mm512_set1_pd(0.5);
        let flipv =
            |x: __m512d, s: __m512i| _mm512_castsi512_pd(_mm512_xor_si512(_mm512_castpd_si512(x), s));
        let l0 = _mm512_mul_pd(half, _mm512_sub_pd(one, flipv(va, sa)));
        let l1 = _mm512_mul_pd(half, _mm512_sub_pd(one, flipv(vb, sb)));
        let l2 = _mm512_mul_pd(half, _mm512_sub_pd(one, flipv(vc, sc)));

        // `clause_three`'s minimum search. mask_blend(k, x, y) is y where k is set.
        let mut mn = _mm512_mask_blend_pd(_mm512_cmp_pd_mask::<_CMP_LT_OQ>(l0, one), one, l0);
        let mut sec = one;
        let lt1 = _mm512_cmp_pd_mask::<_CMP_LT_OQ>(l1, mn);
        let ls1 = _mm512_cmp_pd_mask::<_CMP_LT_OQ>(l1, sec);
        sec = _mm512_mask_blend_pd(lt1, _mm512_mask_blend_pd(ls1, sec, l1), mn);
        mn = _mm512_mask_blend_pd(lt1, mn, l1);
        let lt2 = _mm512_cmp_pd_mask::<_CMP_LT_OQ>(l2, mn);
        let ls2 = _mm512_cmp_pd_mask::<_CMP_LT_OQ>(l2, sec);
        sec = _mm512_mask_blend_pd(lt2, _mm512_mask_blend_pd(ls2, sec, l2), mn);
        mn = _mm512_mask_blend_pd(lt2, mn, l2);
        let k2: __mmask8 = lt2;
        let k1: __mmask8 = lt1 & !lt2;
        let k0: __mmask8 = !(lt1 | lt2);

        let xs = _mm512_loadu_pd(io.x_s.as_ptr().add(m));
        let xl = _mm512_loadu_pd(io.x_l.as_ptr().add(m));
        let am = _mm512_loadu_pd(io.alpha_m.as_ptr().add(m));
        _mm512_storeu_pd(io.c_m.as_mut_ptr().add(m), mn);
        let dxs = _mm512_mul_pd(
            _mm512_mul_pd(_mm512_set1_pd(p.beta), _mm512_add_pd(xs, _mm512_set1_pd(p.epsilon))),
            _mm512_sub_pd(mn, _mm512_set1_pd(p.gamma)),
        );
        _mm512_storeu_pd(io.dx_s.as_mut_ptr().add(m), dxs);
        let dxl = _mm512_mul_pd(am, _mm512_sub_pd(mn, _mm512_set1_pd(p.delta)));
        _mm512_storeu_pd(io.dx_l.as_mut_ptr().add(m), dxl);

        let thr = p.activity_threshold;
        let skip = if thr > 0.0 {
            let t = _mm512_set1_pd(thr);
            (_mm512_cmp_pd_mask::<_CMP_LT_OQ>(mn, t) & _mm512_cmp_pd_mask::<_CMP_LT_OQ>(xs, t)) as u32
        } else {
            0
        };

        let fs = _mm512_mul_pd(xl, xs);
        let smin = _mm512_mask_blend_epi64(k2, _mm512_mask_blend_epi64(k1, sa, sb), sc);
        let vmin = _mm512_mask_blend_pd(k2, _mm512_mask_blend_pd(k1, va, vb), vc);
        let r_nm = _mm512_mul_pd(half, _mm512_sub_pd(flipv(one, smin), vmin));
        let c_factor = if p.rigidity_linear { one } else { mn };
        let h = _mm512_mul_pd(
            _mm512_mul_pd(
                _mm512_mul_pd(_mm512_add_pd(one, _mm512_mul_pd(_mm512_set1_pd(p.zeta), xl)), c_factor),
                _mm512_sub_pd(one, xs),
            ),
            r_nm,
        );
        let nothing = _mm512_set1_pd(-0.0);
        let g0 = _mm512_mul_pd(flipv(fs, sa), _mm512_mask_blend_pd(k0, mn, sec));
        let g1 = _mm512_mul_pd(flipv(fs, sb), _mm512_mask_blend_pd(k1, mn, sec));
        let g2 = _mm512_mul_pd(flipv(fs, sc), _mm512_mask_blend_pd(k2, mn, sec));
        let h0 = _mm512_mask_blend_pd(k0, nothing, h);
        let h1 = _mm512_mask_blend_pd(k1, nothing, h);
        let h2 = _mm512_mask_blend_pd(k2, nothing, h);

        if BY_VARIABLE {
            // Literal i of clause j + k goes to entries 2(s0 + i·len + j + k)
            // and the next: gradient and rigidity terms side by side.
            let lo = _mm512_setr_epi64(0, 8, 1, 9, 2, 10, 3, 11);
            let hi = _mm512_setr_epi64(4, 12, 5, 13, 6, 14, 7, 15);
            let skip = skip as __mmask8;
            let out = io.pairs.as_mut_ptr().add(2 * (s0 + j));
            let step = 2 * len;
            for (i, (g, h)) in [(g0, h0), (g1, h1), (g2, h2)].into_iter().enumerate() {
                let g = _mm512_mask_blend_pd(skip, g, nothing);
                let h = _mm512_mask_blend_pd(skip, h, nothing);
                _mm512_storeu_pd(out.add(i * step), _mm512_permutex2var_pd(g, lo, h));
                _mm512_storeu_pd(out.add(i * step + 8), _mm512_permutex2var_pd(g, hi, h));
            }
        } else if free {
            // 24 different variables: (dv + g) + h for all of them at once.
            // A skipped clause adds -0.0 twice, which leaves any dv as it is.
            let skip = skip as __mmask8;
            let dp = io.dv.as_mut_ptr();
            let add = |i: __m256i, lits: *const u32, g: __m512d, h: __m512d| {
                let g = _mm512_mask_blend_pd(skip, g, nothing);
                let h = _mm512_mask_blend_pd(skip, h, nothing);
                _mm512_add_pd(_mm512_add_pd(read8::<GATHER>(dp, i, lits), g), h)
            };
            let da = add(ia, lp.add(0), g0, h0);
            let db = add(ib, lp.add(1), g1, h1);
            let dc = add(ic, lp.add(2), g2, h2);
            _mm512_i32scatter_pd::<8>(dp, ia, da);
            _mm512_i32scatter_pd::<8>(dp, ib, db);
            _mm512_i32scatter_pd::<8>(dp, ic, dc);
        } else {
            let mut terms = [[0.0f64; 8]; 6];
            let mut idx = [[0u32; 8]; 3];
            _mm512_storeu_pd(terms[0].as_mut_ptr(), g0);
            _mm512_storeu_pd(terms[1].as_mut_ptr(), g1);
            _mm512_storeu_pd(terms[2].as_mut_ptr(), g2);
            _mm512_storeu_pd(terms[3].as_mut_ptr(), h0);
            _mm512_storeu_pd(terms[4].as_mut_ptr(), h1);
            _mm512_storeu_pd(terms[5].as_mut_ptr(), h2);
            _mm256_storeu_si256(idx[0].as_mut_ptr() as *mut _, ia);
            _mm256_storeu_si256(idx[1].as_mut_ptr() as *mut _, ib);
            _mm256_storeu_si256(idx[2].as_mut_ptr() as *mut _, ic);
            add_in_order(io.dv.as_mut_ptr(), &idx, &terms, skip);
        }
    }

    /// Four consecutive 3-literal clauses: clauses `j..j + 4` of a `three`
    /// run of `len` clauses whose first clause is `m0` and first literal is at
    /// offset `s0`. Lane k of every vector belongs to clause m0 + j + k.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn block4<const BY_VARIABLE: bool, const GATHER: bool>(
        m0: usize,
        s0: usize,
        j: usize,
        len: usize,
        free: bool,
        p: &Consts,
        io: &mut Io,
    ) {
        let m = m0 + j;
        let s = s0 + 3 * j;
        // 12 packed literals, taken apart into literal 0, 1 and 2 of each clause.
        let lp = io.lits.as_ptr().add(s);
        let lo = _mm256_loadu_si256(lp as *const _); // literals 0..8
        let hi = _mm_loadu_si128(lp.add(8) as *const _); // literals 8..12
        let lo_a = _mm256_castsi256_si128(_mm256_permutevar8x32_epi32(lo, _mm256_setr_epi32(0, 3, 6, 0, 0, 0, 0, 0)));
        let lo_b = _mm256_castsi256_si128(_mm256_permutevar8x32_epi32(lo, _mm256_setr_epi32(1, 4, 7, 0, 0, 0, 0, 0)));
        let lo_c = _mm256_castsi256_si128(_mm256_permutevar8x32_epi32(lo, _mm256_setr_epi32(2, 5, 0, 0, 0, 0, 0, 0)));
        // a = literals 0, 3, 6, 9; b = 1, 4, 7, 10; c = 2, 5, 8, 11.
        let a = _mm_blend_epi32::<0b1000>(lo_a, _mm_shuffle_epi32::<0b01_01_01_01>(hi));
        let b = _mm_blend_epi32::<0b1000>(lo_b, _mm_shuffle_epi32::<0b10_10_10_10>(hi));
        let c = _mm_blend_epi32::<0b1100>(lo_c, _mm_shuffle_epi32::<0b11_00_00_00>(hi));
        let bit = _mm_set1_epi32(1);
        let ia = _mm_srli_epi32::<1>(a);
        let ib = _mm_srli_epi32::<1>(b);
        let ic = _mm_srli_epi32::<1>(c);
        let sa = _mm256_castsi256_pd(_mm256_slli_epi64::<63>(_mm256_cvtepu32_epi64(_mm_and_si128(a, bit))));
        let sb = _mm256_castsi256_pd(_mm256_slli_epi64::<63>(_mm256_cvtepu32_epi64(_mm_and_si128(b, bit))));
        let sc = _mm256_castsi256_pd(_mm256_slli_epi64::<63>(_mm256_cvtepu32_epi64(_mm_and_si128(c, bit))));
        let vp = io.v.as_ptr();
        let va = read4::<GATHER>(vp, ia, lp.add(0));
        let vb = read4::<GATHER>(vp, ib, lp.add(1));
        let vc = read4::<GATHER>(vp, ic, lp.add(2));

        let one = _mm256_set1_pd(1.0);
        let half = _mm256_set1_pd(0.5);
        let l0 = _mm256_mul_pd(half, _mm256_sub_pd(one, _mm256_xor_pd(va, sa)));
        let l1 = _mm256_mul_pd(half, _mm256_sub_pd(one, _mm256_xor_pd(vb, sb)));
        let l2 = _mm256_mul_pd(half, _mm256_sub_pd(one, _mm256_xor_pd(vc, sc)));

        // `clause_three`'s minimum search. blendv(x, y, k) is y where k is set.
        let mut mn = _mm256_blendv_pd(one, l0, _mm256_cmp_pd::<_CMP_LT_OQ>(l0, one));
        let mut sec = one;
        let lt1 = _mm256_cmp_pd::<_CMP_LT_OQ>(l1, mn);
        let ls1 = _mm256_cmp_pd::<_CMP_LT_OQ>(l1, sec);
        sec = _mm256_blendv_pd(_mm256_blendv_pd(sec, l1, ls1), mn, lt1);
        mn = _mm256_blendv_pd(mn, l1, lt1);
        let lt2 = _mm256_cmp_pd::<_CMP_LT_OQ>(l2, mn);
        let ls2 = _mm256_cmp_pd::<_CMP_LT_OQ>(l2, sec);
        sec = _mm256_blendv_pd(_mm256_blendv_pd(sec, l2, ls2), mn, lt2);
        mn = _mm256_blendv_pd(mn, l2, lt2);
        let k2 = lt2;
        let k1 = _mm256_andnot_pd(lt2, lt1);
        let k0 = _mm256_xor_pd(_mm256_or_pd(lt1, lt2), _mm256_castsi256_pd(_mm256_set1_epi64x(-1)));

        let xs = _mm256_loadu_pd(io.x_s.as_ptr().add(m));
        let xl = _mm256_loadu_pd(io.x_l.as_ptr().add(m));
        let am = _mm256_loadu_pd(io.alpha_m.as_ptr().add(m));
        _mm256_storeu_pd(io.c_m.as_mut_ptr().add(m), mn);
        let dxs = _mm256_mul_pd(
            _mm256_mul_pd(_mm256_set1_pd(p.beta), _mm256_add_pd(xs, _mm256_set1_pd(p.epsilon))),
            _mm256_sub_pd(mn, _mm256_set1_pd(p.gamma)),
        );
        _mm256_storeu_pd(io.dx_s.as_mut_ptr().add(m), dxs);
        let dxl = _mm256_mul_pd(am, _mm256_sub_pd(mn, _mm256_set1_pd(p.delta)));
        _mm256_storeu_pd(io.dx_l.as_mut_ptr().add(m), dxl);

        let thr = p.activity_threshold;
        let skip_lanes = if thr > 0.0 {
            let t = _mm256_set1_pd(thr);
            _mm256_and_pd(_mm256_cmp_pd::<_CMP_LT_OQ>(mn, t), _mm256_cmp_pd::<_CMP_LT_OQ>(xs, t))
        } else {
            _mm256_setzero_pd()
        };

        let fs = _mm256_mul_pd(xl, xs);
        let smin = _mm256_blendv_pd(_mm256_blendv_pd(sa, sb, k1), sc, k2);
        let vmin = _mm256_blendv_pd(_mm256_blendv_pd(va, vb, k1), vc, k2);
        let r_nm = _mm256_mul_pd(half, _mm256_sub_pd(_mm256_xor_pd(one, smin), vmin));
        let c_factor = if p.rigidity_linear { one } else { mn };
        let h = _mm256_mul_pd(
            _mm256_mul_pd(
                _mm256_mul_pd(_mm256_add_pd(one, _mm256_mul_pd(_mm256_set1_pd(p.zeta), xl)), c_factor),
                _mm256_sub_pd(one, xs),
            ),
            r_nm,
        );
        let nothing = _mm256_set1_pd(-0.0);
        let g0 = _mm256_mul_pd(_mm256_xor_pd(fs, sa), _mm256_blendv_pd(mn, sec, k0));
        let g1 = _mm256_mul_pd(_mm256_xor_pd(fs, sb), _mm256_blendv_pd(mn, sec, k1));
        let g2 = _mm256_mul_pd(_mm256_xor_pd(fs, sc), _mm256_blendv_pd(mn, sec, k2));
        let h0 = _mm256_blendv_pd(nothing, h, k0);
        let h1 = _mm256_blendv_pd(nothing, h, k1);
        let h2 = _mm256_blendv_pd(nothing, h, k2);

        if BY_VARIABLE {
            // Literal i of clause j + k goes to entries 2(s0 + i·len + j + k)
            // and the next: gradient and rigidity terms side by side.
            let out = io.pairs.as_mut_ptr().add(2 * (s0 + j));
            let step = 2 * len;
            for (i, (g, h)) in [(g0, h0), (g1, h1), (g2, h2)].into_iter().enumerate() {
                let g = _mm256_blendv_pd(g, nothing, skip_lanes);
                let h = _mm256_blendv_pd(h, nothing, skip_lanes);
                let even = _mm256_unpacklo_pd(g, h); // g0 h0 g2 h2
                let odd = _mm256_unpackhi_pd(g, h); // g1 h1 g3 h3
                _mm256_storeu_pd(out.add(i * step), _mm256_permute2f128_pd::<0x20>(even, odd));
                _mm256_storeu_pd(out.add(i * step + 4), _mm256_permute2f128_pd::<0x31>(even, odd));
            }
        } else if free {
            // Twelve different variables: see `block8`. AVX2 has no scatter,
            // so the sums are written back one by one.
            let dp = io.dv.as_mut_ptr();
            for (at, (i, g, h)) in [(ia, g0, h0), (ib, g1, h1), (ic, g2, h2)].into_iter().enumerate() {
                let g = _mm256_blendv_pd(g, nothing, skip_lanes);
                let h = _mm256_blendv_pd(h, nothing, skip_lanes);
                let d = _mm256_add_pd(_mm256_add_pd(read4::<GATHER>(dp, i, lp.add(at)), g), h);
                let (lo, hi) = (_mm256_castpd256_pd128(d), _mm256_extractf128_pd::<1>(d));
                _mm_storel_pd(dp.add(_mm_extract_epi32::<0>(i) as u32 as usize), lo);
                _mm_storeh_pd(dp.add(_mm_extract_epi32::<1>(i) as u32 as usize), lo);
                _mm_storel_pd(dp.add(_mm_extract_epi32::<2>(i) as u32 as usize), hi);
                _mm_storeh_pd(dp.add(_mm_extract_epi32::<3>(i) as u32 as usize), hi);
            }
        } else {
            let mut terms = [[0.0f64; 4]; 6];
            let mut idx = [[0u32; 4]; 3];
            _mm256_storeu_pd(terms[0].as_mut_ptr(), g0);
            _mm256_storeu_pd(terms[1].as_mut_ptr(), g1);
            _mm256_storeu_pd(terms[2].as_mut_ptr(), g2);
            _mm256_storeu_pd(terms[3].as_mut_ptr(), h0);
            _mm256_storeu_pd(terms[4].as_mut_ptr(), h1);
            _mm256_storeu_pd(terms[5].as_mut_ptr(), h2);
            _mm_storeu_si128(idx[0].as_mut_ptr() as *mut _, ia);
            _mm_storeu_si128(idx[1].as_mut_ptr() as *mut _, ib);
            _mm_storeu_si128(idx[2].as_mut_ptr() as *mut _, ic);
            add_in_order(io.dv.as_mut_ptr(), &idx, &terms, _mm256_movemask_pd(skip_lanes) as u32);
        }
    }

    /// `avx512::<false, GATHER>` with less work per block, for voltages within
    /// [-1, 1] and no clause skipping. Same bits; see `lean8`.
    #[target_feature(enable = "avx512f,avx2")]
    pub(super) unsafe fn avx512_lean<const GATHER: bool>(formula: &Formula, p: &Consts, io: &mut Io) {
        // Safety (closure): `lean` passes blocks that match their clauses.
        lean(
            formula,
            p,
            io,
            |m, block, io| lean8::<GATHER>(m, block, p, io),
            |m, block, rows, io| padded8::<GATHER>(m, block, rows, p, io),
        );
    }

    /// The same for AVX2: each block of eight as two halves.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn avx2_lean<const GATHER: bool>(formula: &Formula, p: &Consts, io: &mut Io) {
        lean(
            formula,
            p,
            io,
            |m, block, io| {
                lean4::<GATHER>(m, 0, block, p, io);
                lean4::<GATHER>(m + 4, 4, block, p, io);
            },
            |m, block, rows, io| {
                padded4::<GATHER>(m, 0, block, rows, p, io);
                padded4::<GATHER>(m + 4, 4, block, rows, p, io);
            },
        );
    }

    #[inline(always)]
    unsafe fn lean(
        formula: &Formula,
        p: &Consts,
        io: &mut Io,
        mut eight: impl FnMut(usize, &Block8, &mut Io),
        mut padded: impl FnMut(usize, &Padded, &[Row], &mut Io),
    ) {
        let plan = formula.plan();
        let mut threes = formula.blocks8().iter();
        let mut others = plan.padded.iter();
        for span in &plan.spans {
            match *span {
                Span::Three { start, blocks } => {
                    for b in 0..blocks {
                        eight(start + 8 * b, threes.next().expect("a block for every eight clauses"), io);
                    }
                }
                Span::Padded { start } => {
                    let b = others.next().expect("an entry for every padded block");
                    padded(start, b, &plan.rows[b.first..b.first + b.width], io);
                }
                Span::Single { start, len } => {
                    for m in start..start + len {
                        clause_any::<false>(m, p, io);
                    }
                }
            }
        }
    }

    /// The entries of `base` for literal `i` of the block's eight clauses.
    #[inline]
    #[target_feature(enable = "avx512f,avx2")]
    unsafe fn fetch8<const GATHER: bool>(base: *const f64, b: &Block8, i: usize) -> __m512d {
        if GATHER {
            _mm512_i32gather_pd::<1>(_mm256_loadu_si256(b.at.get_unchecked(i).as_ptr() as *const _), base)
        } else {
            let (lo, hi) = (fetch4::<false>(base, b, i, 0), fetch4::<false>(base, b, i, 4));
            _mm512_insertf64x4::<1>(_mm512_castpd256_pd512(lo), hi)
        }
    }

    /// The same for clauses `k0..k0 + 4` of the block.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn fetch4<const GATHER: bool>(base: *const f64, b: &Block8, i: usize, k0: usize) -> __m256d {
        let at = b.at.get_unchecked(i).as_ptr().add(k0);
        if GATHER {
            _mm256_i32gather_pd::<1>(base, _mm_loadu_si128(at as *const _))
        } else {
            // Volatile: see `read4`.
            let x = |k: usize| std::ptr::read_volatile(base.byte_add(*at.add(k) as usize));
            _mm256_setr_pd(x(0), x(1), x(2), x(3))
        }
    }

    /// Eight 3-literal clauses from clause `m` on. The formulas of
    /// `clause_three`, rearranged where that cannot change a bit:
    ///
    /// * `0.5 * (1 - q v)` is one fused operation, `0.5 - (0.5 q) v`: halving
    ///   is exact, so both round the same number once.
    /// * With |v| <= 1 every L is at most 1, so the minimum is always some
    ///   literal's own L, and that literal's `0.5 * (q - v)` is `q L`.
    ///   Where that is a zero its sign may differ, which no sum can show:
    ///   sums start at +0.0 and adding to +0.0 never gives -0.0.
    /// * `q` is applied last, to the finished term, instead of to `fs`.
    /// * The rigidity term is added in its literal's lanes only, instead of
    ///   -0.0 in the others.
    #[inline]
    #[target_feature(enable = "avx512f,avx2")]
    unsafe fn lean8<const GATHER: bool>(m: usize, b: &Block8, p: &Consts, io: &mut Io) {
        let v = io.v.as_ptr();
        let (va, vb, vc) = (fetch8::<GATHER>(v, b, 0), fetch8::<GATHER>(v, b, 1), fetch8::<GATHER>(v, b, 2));

        let one = _mm512_set1_pd(1.0);
        let half = _mm512_set1_pd(0.5);
        let minus = _mm512_set1_epi64(i64::MIN);
        let sa = _mm512_maskz_mov_epi64(b.neg[0], minus);
        let sb = _mm512_maskz_mov_epi64(b.neg[1], minus);
        let sc = _mm512_maskz_mov_epi64(b.neg[2], minus);
        let flipv = |x: __m512d, s: __m512i| _mm512_castsi512_pd(_mm512_xor_si512(_mm512_castpd_si512(x), s));
        let l0 = _mm512_fnmadd_pd(flipv(half, sa), va, half);
        let l1 = _mm512_fnmadd_pd(flipv(half, sb), vb, half);
        let l2 = _mm512_fnmadd_pd(flipv(half, sc), vc, half);

        // The minimum search of `clause_three`. No L is above 1, so
        // `l < 1 ? l : 1` is l itself.
        let lt1 = _mm512_cmp_pd_mask::<_CMP_LT_OQ>(l1, l0);
        let mn = _mm512_min_pd(l1, l0);
        let sec = _mm512_max_pd(l1, l0);
        let lt2 = _mm512_cmp_pd_mask::<_CMP_LT_OQ>(l2, mn);
        let sec = _mm512_max_pd(_mm512_min_pd(l2, sec), mn);
        let mn = _mm512_min_pd(l2, mn);
        let k2: __mmask8 = lt2;
        let k1: __mmask8 = lt1 & !lt2;
        let k0: __mmask8 = !(lt1 | lt2);

        let xs = _mm512_loadu_pd(io.x_s.as_ptr().add(m));
        let xl = _mm512_loadu_pd(io.x_l.as_ptr().add(m));
        let am = _mm512_loadu_pd(io.alpha_m.as_ptr().add(m));
        _mm512_storeu_pd(io.c_m.as_mut_ptr().add(m), mn);
        let dxs = _mm512_mul_pd(
            _mm512_mul_pd(_mm512_set1_pd(p.beta), _mm512_add_pd(xs, _mm512_set1_pd(p.epsilon))),
            _mm512_sub_pd(mn, _mm512_set1_pd(p.gamma)),
        );
        _mm512_storeu_pd(io.dx_s.as_mut_ptr().add(m), dxs);
        let dxl = _mm512_mul_pd(am, _mm512_sub_pd(mn, _mm512_set1_pd(p.delta)));
        _mm512_storeu_pd(io.dx_l.as_mut_ptr().add(m), dxl);

        let fs = _mm512_mul_pd(xl, xs);
        let by_mn = _mm512_mul_pd(fs, mn);
        let by_sec = _mm512_mul_pd(fs, sec);
        let memory = _mm512_add_pd(one, _mm512_mul_pd(_mm512_set1_pd(p.zeta), xl));
        let memory = if p.rigidity_linear { memory } else { _mm512_mul_pd(memory, mn) };
        let h = _mm512_mul_pd(_mm512_mul_pd(memory, _mm512_sub_pd(one, xs)), mn);

        let dv = io.dv.as_mut_ptr();
        if b.free {
            for (i, (k, s)) in [(k0, sa), (k1, sb), (k2, sc)].into_iter().enumerate() {
                let d = fetch8::<GATHER>(dv, b, i);
                let d = _mm512_add_pd(d, flipv(_mm512_mask_mov_pd(by_mn, k, by_sec), s));
                let d = _mm512_mask_add_pd(d, k, d, flipv(h, s));
                _mm512_i32scatter_pd::<1>(dv, _mm256_loadu_si256(b.at[i].as_ptr() as *const _), d);
            }
        } else {
            let nothing = _mm512_set1_pd(-0.0);
            let mut terms = [[0.0f64; 8]; 6];
            for (i, (k, s)) in [(k0, sa), (k1, sb), (k2, sc)].into_iter().enumerate() {
                let g = flipv(_mm512_mask_mov_pd(by_mn, k, by_sec), s);
                _mm512_storeu_pd(terms[i].as_mut_ptr(), g);
                _mm512_storeu_pd(terms[3 + i].as_mut_ptr(), _mm512_mask_mov_pd(nothing, k, flipv(h, s)));
            }
            let idx = b.at.map(|row| row.map(|at| at / 8));
            add_in_order(dv, &idx, &terms, 0);
        }
    }

    /// The entries of `base` for a row's eight clauses.
    #[inline]
    #[target_feature(enable = "avx512f,avx2")]
    unsafe fn row8<const GATHER: bool>(base: *const f64, row: &Row) -> __m512d {
        if GATHER {
            _mm512_i32gather_pd::<1>(_mm256_loadu_si256(row.at.as_ptr() as *const _), base)
        } else {
            let (lo, hi) = (row4::<false>(base, row, 0), row4::<false>(base, row, 4));
            _mm512_insertf64x4::<1>(_mm512_castpd256_pd512(lo), hi)
        }
    }

    /// The same for clauses `k0..k0 + 4`.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn row4<const GATHER: bool>(base: *const f64, row: &Row, k0: usize) -> __m256d {
        let at = row.at.as_ptr().add(k0);
        if GATHER {
            _mm256_i32gather_pd::<1>(base, _mm_loadu_si128(at as *const _))
        } else {
            // Volatile: see `read4`.
            let x = |k: usize| std::ptr::read_volatile(base.byte_add(*at.add(k) as usize));
            _mm256_setr_pd(x(0), x(1), x(2), x(3))
        }
    }

    /// `lean8` for eight clauses of any widths. A place that a clause does not
    /// fill has L = 1, the value `clause_any` starts its search with, so it
    /// is never the minimum; its term is -0.0 for its clause's first variable,
    /// which changes no sum.
    #[inline]
    #[target_feature(enable = "avx512f,avx2")]
    unsafe fn padded8<const GATHER: bool>(m: usize, b: &Padded, rows: &[Row], p: &Consts, io: &mut Io) {
        let v = io.v.as_ptr();
        let one = _mm512_set1_pd(1.0);
        let half = _mm512_set1_pd(0.5);
        let minus = _mm512_set1_epi64(i64::MIN);
        let flipv = |x: __m512d, s: __m512i| _mm512_castsi512_pd(_mm512_xor_si512(_mm512_castpd_si512(x), s));

        // wins[i], bit k: literal i is the smallest so far in clause k.
        let mut wins = [0xffu8; PADDED_WIDTH_MAX];
        let mut mn = one;
        let mut sec = one;
        for (i, row) in rows.iter().enumerate() {
            let s = _mm512_maskz_mov_epi64(row.neg, minus);
            let l = _mm512_fnmadd_pd(flipv(half, s), row8::<GATHER>(v, row), half);
            let l = _mm512_mask_mov_pd(one, row.has, l);
            if i > 0 {
                wins[i] = _mm512_cmp_pd_mask::<_CMP_LT_OQ>(l, mn);
                sec = _mm512_max_pd(_mm512_min_pd(l, sec), mn);
            }
            mn = _mm512_min_pd(l, mn);
        }
        // Leave each clause's bit only with the last winner, its minimum.
        let mut later = 0u8;
        for w in wins[..rows.len()].iter_mut().rev() {
            *w &= !later;
            later |= *w;
        }

        let xs = _mm512_loadu_pd(io.x_s.as_ptr().add(m));
        let xl = _mm512_loadu_pd(io.x_l.as_ptr().add(m));
        let am = _mm512_loadu_pd(io.alpha_m.as_ptr().add(m));
        _mm512_storeu_pd(io.c_m.as_mut_ptr().add(m), mn);
        let dxs = _mm512_mul_pd(
            _mm512_mul_pd(_mm512_set1_pd(p.beta), _mm512_add_pd(xs, _mm512_set1_pd(p.epsilon))),
            _mm512_sub_pd(mn, _mm512_set1_pd(p.gamma)),
        );
        _mm512_storeu_pd(io.dx_s.as_mut_ptr().add(m), dxs);
        let dxl = _mm512_mul_pd(am, _mm512_sub_pd(mn, _mm512_set1_pd(p.delta)));
        _mm512_storeu_pd(io.dx_l.as_mut_ptr().add(m), dxl);

        let fs = _mm512_mul_pd(xl, xs);
        let by_mn = _mm512_mul_pd(fs, mn);
        let by_sec = _mm512_mul_pd(fs, sec);
        let memory = _mm512_add_pd(one, _mm512_mul_pd(_mm512_set1_pd(p.zeta), xl));
        let memory = if p.rigidity_linear { memory } else { _mm512_mul_pd(memory, mn) };
        let h = _mm512_mul_pd(_mm512_mul_pd(memory, _mm512_sub_pd(one, xs)), mn);

        let dv = io.dv.as_mut_ptr();
        let nothing = _mm512_set1_pd(-0.0);
        if b.free {
            for (row, &k) in rows.iter().zip(&wins) {
                let s = _mm512_maskz_mov_epi64(row.neg, minus);
                let g = _mm512_mask_mov_pd(nothing, row.has, flipv(_mm512_mask_mov_pd(by_mn, k, by_sec), s));
                let d = _mm512_add_pd(row8::<GATHER>(dv, row), g);
                let d = _mm512_mask_add_pd(d, k, d, flipv(h, s));
                _mm512_i32scatter_pd::<1>(dv, _mm256_loadu_si256(row.at.as_ptr() as *const _), d);
            }
        } else {
            // Not set to zero first: that would cost more than filling it.
            let mut terms = std::mem::MaybeUninit::<[[f64; 8]; PADDED_WIDTH_MAX]>::uninit();
            let g = terms.as_mut_ptr() as *mut f64;
            let mut at = _mm256_setzero_si256();
            let mut last = h;
            for (i, (row, &k)) in rows.iter().zip(&wins).enumerate() {
                let s = _mm512_maskz_mov_epi64(row.neg, minus);
                let x = flipv(_mm512_mask_mov_pd(by_mn, k, by_sec), s);
                _mm512_storeu_pd(g.add(8 * i), _mm512_mask_mov_pd(nothing, row.has, x));
                last = _mm512_mask_mov_pd(last, k, flipv(h, s));
                let here = _mm512_castsi256_si512(_mm256_loadu_si256(row.at.as_ptr() as *const _));
                at = _mm512_castsi512_si256(_mm512_mask_mov_epi32(_mm512_castsi256_si512(at), k as u16, here));
            }
            let mut h = [0.0f64; 8];
            let mut min_at = [0u32; 8];
            _mm512_storeu_pd(h.as_mut_ptr(), last);
            _mm256_storeu_si256(min_at.as_mut_ptr() as *mut _, at);
            add_padded(dv, rows, 0, g, &h, &min_at);
        }
    }

    /// Adds the terms of the `N` clauses from `k0` of a padded block to `dv`, one
    /// clause after another: its gradient terms (`g`, `N` for each row), then its rigidity term
    /// `h` to the variable at offset `min_at`.
    #[inline(always)]
    unsafe fn add_padded<const N: usize>(
        dv: *mut f64,
        rows: &[Row],
        k0: usize,
        g: *const f64,
        h: &[f64; N],
        min_at: &[u32; N],
    ) {
        for k in 0..N {
            for (i, row) in rows.iter().enumerate() {
                *dv.byte_add(row.at[k0 + k] as usize) += *g.add(N * i + k);
            }
            *dv.byte_add(min_at[k] as usize) += h[k];
        }
    }

    /// C_m of a padded block (see `constraints8`).
    #[target_feature(enable = "avx512f,avx2")]
    pub(super) unsafe fn padded_constraints8<const GATHER: bool>(rows: &[Row], v: &[f64], c_m: &mut [f64; 8]) {
        let minus = _mm512_set1_epi64(i64::MIN);
        let mut min = _mm512_set1_pd(2.0);
        for row in rows {
            let x = _mm512_castpd_si512(row8::<GATHER>(v.as_ptr(), row));
            let x = _mm512_castsi512_pd(_mm512_mask_xor_epi64(x, row.neg, x, minus));
            // A place without a literal leaves the minimum as it is.
            min = _mm512_mask_min_pd(min, row.has, _mm512_sub_pd(_mm512_set1_pd(1.0), x), min);
        }
        _mm512_storeu_pd(c_m.as_mut_ptr(), _mm512_mul_pd(_mm512_set1_pd(0.5), min));
    }

    /// The same with AVX2, as two halves.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn padded_constraints4<const GATHER: bool>(rows: &[Row], v: &[f64], c_m: &mut [f64; 8]) {
        for k0 in [0, 4] {
            let to_sign = _mm256_sub_epi64(_mm256_set1_epi64x(63 - k0 as i64), _mm256_setr_epi64x(0, 1, 2, 3));
            let spread =
                |bits: u8| _mm256_castsi256_pd(_mm256_sllv_epi64(_mm256_set1_epi64x(bits as i64), to_sign));
            let mut min = _mm256_set1_pd(2.0);
            for row in rows {
                let sign = _mm256_and_pd(spread(row.neg), _mm256_set1_pd(-0.0));
                let x = _mm256_xor_pd(row4::<GATHER>(v.as_ptr(), row, k0), sign);
                let smaller = _mm256_min_pd(_mm256_sub_pd(_mm256_set1_pd(1.0), x), min);
                min = _mm256_blendv_pd(min, smaller, spread(row.has));
            }
            _mm256_storeu_pd(c_m.as_mut_ptr().add(k0), _mm256_mul_pd(_mm256_set1_pd(0.5), min));
        }
    }

    /// `padded8` for clauses `k0..k0 + 4` of the block; `m` is the first of them.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn padded4<const GATHER: bool>(
        m: usize,
        k0: usize,
        b: &Padded,
        rows: &[Row],
        p: &Consts,
        io: &mut Io,
    ) {
        let v = io.v.as_ptr();
        let one = _mm256_set1_pd(1.0);
        let half = _mm256_set1_pd(0.5);
        // Lane k's bit of a byte moved to the sign bit (see `lean4`).
        let to_sign = _mm256_sub_epi64(_mm256_set1_epi64x(63 - k0 as i64), _mm256_setr_epi64x(0, 1, 2, 3));
        let spread = |bits: u8| _mm256_castsi256_pd(_mm256_sllv_epi64(_mm256_set1_epi64x(bits as i64), to_sign));
        let nothing = _mm256_set1_pd(-0.0);
        let sign = |row: &Row| _mm256_and_pd(spread(row.neg), nothing);

        let mut wins = [_mm256_castsi256_pd(_mm256_set1_epi64x(-1)); PADDED_WIDTH_MAX];
        let mut mn = one;
        let mut sec = one;
        for (i, row) in rows.iter().enumerate() {
            let x = _mm256_xor_pd(row4::<GATHER>(v, row, k0), sign(row));
            let l = _mm256_mul_pd(half, _mm256_sub_pd(one, x));
            let l = _mm256_blendv_pd(one, l, spread(row.has));
            if i > 0 {
                wins[i] = _mm256_cmp_pd::<_CMP_LT_OQ>(l, mn);
                sec = _mm256_max_pd(_mm256_min_pd(l, sec), mn);
            }
            mn = _mm256_min_pd(l, mn);
        }
        let mut later = _mm256_setzero_pd();
        for w in wins[..rows.len()].iter_mut().rev() {
            *w = _mm256_andnot_pd(later, *w);
            later = _mm256_or_pd(later, *w);
        }

        let xs = _mm256_loadu_pd(io.x_s.as_ptr().add(m));
        let xl = _mm256_loadu_pd(io.x_l.as_ptr().add(m));
        let am = _mm256_loadu_pd(io.alpha_m.as_ptr().add(m));
        _mm256_storeu_pd(io.c_m.as_mut_ptr().add(m), mn);
        let dxs = _mm256_mul_pd(
            _mm256_mul_pd(_mm256_set1_pd(p.beta), _mm256_add_pd(xs, _mm256_set1_pd(p.epsilon))),
            _mm256_sub_pd(mn, _mm256_set1_pd(p.gamma)),
        );
        _mm256_storeu_pd(io.dx_s.as_mut_ptr().add(m), dxs);
        let dxl = _mm256_mul_pd(am, _mm256_sub_pd(mn, _mm256_set1_pd(p.delta)));
        _mm256_storeu_pd(io.dx_l.as_mut_ptr().add(m), dxl);

        let fs = _mm256_mul_pd(xl, xs);
        let by_mn = _mm256_mul_pd(fs, mn);
        let by_sec = _mm256_mul_pd(fs, sec);
        let memory = _mm256_add_pd(one, _mm256_mul_pd(_mm256_set1_pd(p.zeta), xl));
        let memory = if p.rigidity_linear { memory } else { _mm256_mul_pd(memory, mn) };
        let h = _mm256_mul_pd(_mm256_mul_pd(memory, _mm256_sub_pd(one, xs)), mn);

        let dv = io.dv.as_mut_ptr();
        let term = |row: &Row, k: __m256d| {
            let g = _mm256_xor_pd(_mm256_blendv_pd(by_mn, by_sec, k), sign(row));
            _mm256_blendv_pd(nothing, g, spread(row.has))
        };
        if b.free_half[k0 / 4] {
            for (row, &k) in rows.iter().zip(&wins) {
                let d = _mm256_add_pd(row4::<GATHER>(dv, row, k0), term(row, k));
                // Zeros in the other lanes, which change no sum (see `lean8`).
                let d = _mm256_add_pd(d, _mm256_and_pd(k, _mm256_xor_pd(h, sign(row))));
                let to = |k: usize| dv.byte_add(row.at[k0 + k] as usize);
                let (lo, hi) = (_mm256_castpd256_pd128(d), _mm256_extractf128_pd::<1>(d));
                _mm_storel_pd(to(0), lo);
                _mm_storeh_pd(to(1), lo);
                _mm_storel_pd(to(2), hi);
                _mm_storeh_pd(to(3), hi);
            }
        } else {
            // Not set to zero first: that would cost more than filling it.
            let mut terms = std::mem::MaybeUninit::<[[f64; 4]; PADDED_WIDTH_MAX]>::uninit();
            let g = terms.as_mut_ptr() as *mut f64;
            let mut last = h;
            let mut at = _mm256_setzero_pd();
            for (i, (row, &k)) in rows.iter().zip(&wins).enumerate() {
                _mm256_storeu_pd(g.add(4 * i), term(row, k));
                last = _mm256_blendv_pd(last, _mm256_xor_pd(h, sign(row)), k);
                let here = _mm256_cvtepu32_epi64(_mm_loadu_si128(row.at.as_ptr().add(k0) as *const _));
                at = _mm256_blendv_pd(at, _mm256_castsi256_pd(here), k);
            }
            let mut h = [0.0f64; 4];
            let mut wide_at = [0u64; 4];
            _mm256_storeu_pd(h.as_mut_ptr(), last);
            _mm256_storeu_si256(wide_at.as_mut_ptr() as *mut _, _mm256_castpd_si256(at));
            add_padded(dv, rows, k0, g, &h, &wide_at.map(|x| x as u32));
        }
    }

    /// `lean8` for clauses `k0..k0 + 4` of the block; `m` is the first of them.
    /// Without a fused operation, as a CPU may have AVX2 and not that.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn lean4<const GATHER: bool>(m: usize, k0: usize, b: &Block8, p: &Consts, io: &mut Io) {
        let v = io.v.as_ptr();
        let va = fetch4::<GATHER>(v, b, 0, k0);
        let vb = fetch4::<GATHER>(v, b, 1, k0);
        let vc = fetch4::<GATHER>(v, b, 2, k0);

        let one = _mm256_set1_pd(1.0);
        let half = _mm256_set1_pd(0.5);
        // Lane k's bit of `neg` moved to the sign bit; the rest masked away.
        let to_sign = _mm256_sub_epi64(_mm256_set1_epi64x(63 - k0 as i64), _mm256_setr_epi64x(0, 1, 2, 3));
        let sign = |i: usize| {
            let bits = _mm256_sllv_epi64(_mm256_set1_epi64x(b.neg[i] as i64), to_sign);
            _mm256_and_pd(_mm256_castsi256_pd(bits), _mm256_set1_pd(-0.0))
        };
        let (sa, sb, sc) = (sign(0), sign(1), sign(2));
        let l0 = _mm256_mul_pd(half, _mm256_sub_pd(one, _mm256_xor_pd(va, sa)));
        let l1 = _mm256_mul_pd(half, _mm256_sub_pd(one, _mm256_xor_pd(vb, sb)));
        let l2 = _mm256_mul_pd(half, _mm256_sub_pd(one, _mm256_xor_pd(vc, sc)));

        let lt1 = _mm256_cmp_pd::<_CMP_LT_OQ>(l1, l0);
        let mn = _mm256_min_pd(l1, l0);
        let sec = _mm256_max_pd(l1, l0);
        let k2 = _mm256_cmp_pd::<_CMP_LT_OQ>(l2, mn);
        let sec = _mm256_max_pd(_mm256_min_pd(l2, sec), mn);
        let mn = _mm256_min_pd(l2, mn);
        let k1 = _mm256_andnot_pd(k2, lt1);
        let not0 = _mm256_or_pd(lt1, k2);

        let xs = _mm256_loadu_pd(io.x_s.as_ptr().add(m));
        let xl = _mm256_loadu_pd(io.x_l.as_ptr().add(m));
        let am = _mm256_loadu_pd(io.alpha_m.as_ptr().add(m));
        _mm256_storeu_pd(io.c_m.as_mut_ptr().add(m), mn);
        let dxs = _mm256_mul_pd(
            _mm256_mul_pd(_mm256_set1_pd(p.beta), _mm256_add_pd(xs, _mm256_set1_pd(p.epsilon))),
            _mm256_sub_pd(mn, _mm256_set1_pd(p.gamma)),
        );
        _mm256_storeu_pd(io.dx_s.as_mut_ptr().add(m), dxs);
        let dxl = _mm256_mul_pd(am, _mm256_sub_pd(mn, _mm256_set1_pd(p.delta)));
        _mm256_storeu_pd(io.dx_l.as_mut_ptr().add(m), dxl);

        let fs = _mm256_mul_pd(xl, xs);
        let by_mn = _mm256_mul_pd(fs, mn);
        let by_sec = _mm256_mul_pd(fs, sec);
        let memory = _mm256_add_pd(one, _mm256_mul_pd(_mm256_set1_pd(p.zeta), xl));
        let memory = if p.rigidity_linear { memory } else { _mm256_mul_pd(memory, mn) };
        let h = _mm256_mul_pd(_mm256_mul_pd(memory, _mm256_sub_pd(one, xs)), mn);
        let g0 = _mm256_xor_pd(_mm256_blendv_pd(by_sec, by_mn, not0), sa);
        let g1 = _mm256_xor_pd(_mm256_blendv_pd(by_mn, by_sec, k1), sb);
        let g2 = _mm256_xor_pd(_mm256_blendv_pd(by_mn, by_sec, k2), sc);
        // Zeros in the other lanes, which change no sum (see `lean8`).
        let h0 = _mm256_andnot_pd(not0, _mm256_xor_pd(h, sa));
        let h1 = _mm256_and_pd(k1, _mm256_xor_pd(h, sb));
        let h2 = _mm256_and_pd(k2, _mm256_xor_pd(h, sc));

        let dv = io.dv.as_mut_ptr();
        if b.free_half[k0 / 4] {
            for (i, (g, h)) in [(g0, h0), (g1, h1), (g2, h2)].into_iter().enumerate() {
                let d = _mm256_add_pd(_mm256_add_pd(fetch4::<GATHER>(dv, b, i, k0), g), h);
                let to = |k: usize| dv.byte_add(b.at[i][k0 + k] as usize);
                let (lo, hi) = (_mm256_castpd256_pd128(d), _mm256_extractf128_pd::<1>(d));
                _mm_storel_pd(to(0), lo);
                _mm_storeh_pd(to(1), lo);
                _mm_storel_pd(to(2), hi);
                _mm_storeh_pd(to(3), hi);
            }
        } else {
            let mut terms = [[0.0f64; 4]; 6];
            for (row, x) in terms.iter_mut().zip([g0, g1, g2, h0, h1, h2]) {
                _mm256_storeu_pd(row.as_mut_ptr(), x);
            }
            let idx = b.at.map(|row| [0, 1, 2, 3].map(|k| row[k0 + k] / 8));
            add_in_order(dv, &idx, &terms, 0);
        }
    }

    /// Every clause, eight at a time where a run of 3-literal clauses allows.
    ///
    /// Safety: see `compute_derivatives_in`; the CPU has AVX-512F and AVX2.
    #[target_feature(enable = "avx512f,avx2")]
    pub(super) unsafe fn avx512<const BY_VARIABLE: bool, const GATHER: bool>(formula: &Formula, p: &Consts, io: &mut Io) {
        for run in formula.runs() {
            if run.three {
                let s0 = *io.starts.get_unchecked(run.start);
                let mut j = 0;
                while j + 8 <= run.len {
                    let m = run.start + j;
                    let free = !BY_VARIABLE && *io.free8.get_unchecked(m / 64) >> (m % 64) & 1 != 0;
                    block8::<BY_VARIABLE, GATHER>(run.start, s0, j, run.len, free, p, io);
                    j += 8;
                }
                while j < run.len {
                    clause_three::<BY_VARIABLE>(run.start + j, s0, j, run.len, p, io);
                    j += 1;
                }
            } else {
                for m in run.start..run.start + run.len {
                    clause_any::<BY_VARIABLE>(m, p, io);
                }
            }
        }
    }

    /// Every clause, four at a time where a run of 3-literal clauses allows.
    ///
    /// Safety: see `compute_derivatives_in`; the CPU has AVX2.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn avx2<const BY_VARIABLE: bool, const GATHER: bool>(formula: &Formula, p: &Consts, io: &mut Io) {
        for run in formula.runs() {
            if run.three {
                let s0 = *io.starts.get_unchecked(run.start);
                let mut j = 0;
                while j + 4 <= run.len {
                    let m = run.start + j;
                    let free = !BY_VARIABLE && *io.free4.get_unchecked(m / 64) >> (m % 64) & 1 != 0;
                    block4::<BY_VARIABLE, GATHER>(run.start, s0, j, run.len, free, p, io);
                    j += 4;
                }
                while j < run.len {
                    clause_three::<BY_VARIABLE>(run.start + j, s0, j, run.len, p, io);
                    j += 1;
                }
            } else {
                for m in run.start..run.start + run.len {
                    clause_any::<BY_VARIABLE>(m, p, io);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3-SAT on `n` variables from a small generator; `window` limits how far
    /// apart the variables of neighbouring clauses are.
    fn formula(n: usize, m: usize, window: usize) -> Formula {
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let mut below = |k: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % k as u64) as usize
        };
        let mut clauses = Vec::new();
        while clauses.len() < m {
            let base = clauses.len() * (n - window) / m;
            let c: Vec<usize> = (0..3).map(|_| base + below(window)).collect();
            if c[0] != c[1] && c[0] != c[2] && c[1] != c[2] {
                clauses.push(c.iter().map(|&v| if below(2) == 1 { v as i32 + 1 } else { -(v as i32 + 1) }).collect());
            }
            // Now and then a clause that ends a run, so blocks start anywhere.
            if clauses.len() % 53 == 7 {
                clauses.push(vec![1, 2]);
            }
        }
        Formula::new(n, clauses)
    }

    #[test]
    fn free_blocks_are_the_blocks_without_a_repeated_variable() {
        for (n, m, window) in [(60, 300, 60), (400, 1700, 400), (400, 1700, 50), (3000, 5, 3000)] {
            let f = formula(n, m, window);
            let t = f.free_blocks();
            let bit = |bits: &[u64], m: usize| bits[m / 64] >> (m % 64) & 1 == 1;
            for (width, bits) in [(8, &t.eight), (4, &t.four)] {
                let mut want = vec![false; f.num_clauses()];
                for run in f.runs().iter().filter(|r| r.three) {
                    for j in (0..run.len).step_by(width).filter(|j| j + width <= run.len) {
                        let block = run.start + j..run.start + j + width;
                        let vars: std::collections::HashSet<usize> =
                            block.flat_map(|m| f.clause(m).iter().map(|l| l.0)).collect();
                        want[run.start + j] = vars.len() == 3 * width;
                    }
                }
                let got: Vec<bool> = (0..f.num_clauses()).map(|m| bit(bits, m)).collect();
                assert_eq!(got, want, "blocks of {width}, n={n} m={m} window={window}");
            }
        }
    }

    /// Every clause is in one span, padded blocks hold its literals in order,
    /// and the tables stay within what the memory estimate reserves.
    #[test]
    fn plan_covers_every_clause_once() {
        // The width of clause `m` in each of the formulas; 70 is too wide.
        let widths: [fn(usize) -> usize; 6] = [
            |_| 5,
            |m| 2 + m % 2,
            |m| if m % 40 < 21 { 3 } else { 1 + m % 6 },
            |m| if m % 9 == 4 { 70 } else { 3 },
            |m| if m % 8 == 0 { 9 } else { 1 },
            // Eleven literals in a block of 32 places: too empty to pad.
            |m| if m % 8 == 0 { 4 } else { 1 },
        ];
        for (i, width) in widths.into_iter().enumerate() {
            for m in [0, 7, 8, 203] {
                let clause = |c: usize| {
                    (0..width(c) as i32).map(|j| (c as i32 % 7 + j + 1) * if j % 3 == 1 { -1 } else { 1 }).collect()
                };
                let f = Formula::new(80, (0..m).map(clause).collect());
                let plan = f.plan();
                let mut next = 0;
                let mut threes = 0;
                let mut others = plan.padded.iter();
                for span in &plan.spans {
                    match *span {
                        Span::Three { start, blocks } => {
                            assert_eq!(start, next);
                            assert!((start..start + 8 * blocks).all(|c| f.clause(c).len() == 3));
                            threes += blocks;
                            next += 8 * blocks;
                        }
                        Span::Padded { start } => {
                            assert_eq!(start, next);
                            let b = others.next().unwrap();
                            for k in 0..8 {
                                let got: Vec<(usize, bool)> = plan.rows[b.first..b.first + b.width]
                                    .iter()
                                    .filter(|r| r.has >> k & 1 == 1)
                                    .map(|r| (r.at[k] as usize / 8, r.neg >> k & 1 == 1))
                                    .collect();
                                let want: Vec<(usize, bool)> =
                                    f.clause(start + k).iter().map(|l| (l.0, l.1 < 0.0)).collect();
                                assert_eq!(got, want, "formula {i}, clause {}", start + k);
                            }
                            next += 8;
                        }
                        Span::Single { start, len } => {
                            assert_eq!(start, next);
                            next += len;
                        }
                    }
                }
                assert_eq!((next, others.count(), threes), (m, 0, f.blocks8().len()), "formula {i}");
                let taken_apart = std::mem::size_of_val(f.blocks8()) + std::mem::size_of_val(&plan.rows[..]);
                assert!(taken_apart <= f.block_bytes(), "formula {i}: {taken_apart} bytes");
                // Five literals everywhere: padded as far as whole blocks go.
                if i == 0 && m > 0 {
                    assert_eq!(plan.padded_share(), (m / 8 * 8) as f64 / m as f64);
                }
            }
        }
    }

    #[test]
    fn added_clauses_get_their_own_blocks() {
        let mut f = formula(400, 60, 400);
        f.blocks8();
        for i in 0..200 {
            f.add_clause(&[i % 390 + 1, i % 390 + 2, -(i % 390 + 3)]);
            let raw = (0..f.num_clauses())
                .map(|m| f.clause(m).iter().map(|&(v, q)| if q > 0.0 { v as i32 + 1 } else { -(v as i32 + 1) }).collect())
                .collect();
            let fresh = Formula::new(400, raw);
            assert_eq!(f.free_blocks().eight, fresh.free_blocks().eight, "{i} clauses added");
            assert_eq!(f.free_blocks().four, fresh.free_blocks().four, "{i} clauses added");
            assert!(f.blocks8() == fresh.blocks8(), "{i} clauses added");
        }
    }

    #[test]
    fn the_way_of_reading_is_settled_once() {
        // Whatever is picked, on any machine, stays picked for the process.
        for kernel in [Kernel::Scalar, Kernel::Avx2, Kernel::Avx512] {
            assert_eq!(Reads::best(kernel), Reads::best(kernel));
        }
    }

    #[test]
    fn sums_go_by_variable_only_where_few_blocks_are_free() {
        let spread = formula(1000, 4000, 1000);
        let local = formula(1000, 4000, 40);
        let large_local = formula(12_000, 48_000, 40);
        if std::env::var("SPINSAT_SUMS").is_err() {
            let plain = Params::default();
            let skipping = Params { activity_threshold: 0.01, ..Params::default() };
            for (reads, params) in [(Reads::Gather, &plain), (Reads::Gather, &skipping), (Reads::Loads, &skipping)] {
                assert_eq!(Sums::best(Kernel::Avx512, reads, params, &local), Sums::ByVariable);
                assert_eq!(Sums::best(Kernel::Avx512, reads, params, &spread), Sums::ByClause);
                assert_eq!(Sums::best(Kernel::Avx512, reads, params, &large_local), Sums::ByClause);
                assert_eq!(Sums::best(Kernel::Avx2, reads, params, &local), Sums::ByClause);
                assert_eq!(Sums::best(Kernel::Scalar, reads, params, &local), Sums::ByClause);
            }
            assert_eq!(Sums::best(Kernel::Avx512, Reads::Loads, &plain, &local), Sums::ByClause);
        }
    }
}
