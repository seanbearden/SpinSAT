//! The exact short-memory update, `(x_s + ε)·exp(β(C_m - γ)·dt) - ε`, for eight
//! (AVX-512), four (AVX2) or two (NEON) clauses at once.
//!
//! Every integration method except Euler uses it once per clause and stage, and
//! one call of `exp` per clause took over half of each step.
//!
//! **The results have the same bits as calling `exp` clause by clause.** That
//! takes the library's own algorithm, not just an accurate one: two good
//! versions of `exp` differ in the last bit now and then. The `exp` of glibc
//! (2.28 and later) and musl is the one of Arm's Optimized Routines (S. Nagy,
//! MIT license): split x into k·ln2/128 + r, look up 2^(k/128), and multiply by
//! a polynomial in r. glibc runs it with fused multiply-adds on a CPU that has
//! them; musl, which the released binary is linked with, does not. The two
//! round differently, so both are here (`Way`), and `Way::best` compares each
//! with the linked `exp` before the first use. If neither matches, as with
//! another library, the update calls `exp` clause by clause as before.

use std::sync::OnceLock;

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
use crate::exp_table::TABLE;
use crate::kernel::Kernel;

/// `(x + ε)·e^(β(c - γ)·dt) - ε`, clamped to [0, 1]: the exact solution of
/// dx/dt = β(x + ε)(c - γ) with c frozen over the step.
#[derive(Clone, Copy)]
pub struct ShortMemory {
    pub beta: f64,
    pub epsilon: f64,
    pub gamma: f64,
    pub dt: f64,
}

impl ShortMemory {
    #[inline(always)]
    pub fn one(&self, x: f64, c: f64) -> f64 {
        let exponent = self.beta * (c - self.gamma) * self.dt;
        ((x + self.epsilon) * exponent.exp() - self.epsilon).clamp(0.0, 1.0)
    }

    /// `out[i] = one(from[i], c[i])`.
    pub fn update(&self, kernel: Kernel, out: &mut [f64], from: &[f64], c: &[f64]) {
        assert!(out.len() == from.len() && out.len() == c.len(), "buffers differ in size");
        // Safety: three buffers of this length.
        unsafe { self.run(kernel, Way::best(kernel), out.as_mut_ptr(), from.as_ptr(), c.as_ptr(), c.len()) }
    }

    /// `x[i] = one(x[i], c[i])`.
    pub fn update_in_place(&self, kernel: Kernel, x: &mut [f64], c: &[f64]) {
        assert!(x.len() == c.len(), "buffers differ in size");
        let x = x.as_mut_ptr();
        // Safety: as above; each entry is read before it is written.
        unsafe { self.run(kernel, Way::best(kernel), x, x, c.as_ptr(), c.len()) }
    }

    /// Safety: `out`, `from` and `c` hold `n` entries; `out` may be `from`.
    /// `way` is not `Library` only if `way.runnable(kernel)`.
    unsafe fn run(&self, kernel: Kernel, way: Way, out: *mut f64, from: *const f64, c: *const f64, n: usize) {
        let done = match (kernel, way) {
            #[cfg(target_arch = "x86_64")]
            (Kernel::Avx512, Way::Fused) => x86::avx512::<true>(self, out, from, c, n),
            #[cfg(target_arch = "x86_64")]
            (Kernel::Avx512, Way::Plain) => x86::avx512::<false>(self, out, from, c, n),
            #[cfg(target_arch = "x86_64")]
            (Kernel::Avx2, Way::Fused) => x86::avx2_fused(self, out, from, c, n),
            #[cfg(target_arch = "x86_64")]
            (Kernel::Avx2, Way::Plain) => x86::avx2_plain(self, out, from, c, n),
            #[cfg(target_arch = "aarch64")]
            (Kernel::Neon, Way::Fused) => arm::neon::<true>(self, out, from, c, n),
            #[cfg(target_arch = "aarch64")]
            (Kernel::Neon, Way::Plain) => arm::neon::<false>(self, out, from, c, n),
            _ => 0,
        };
        for i in done..n {
            *out.add(i) = self.one(*from.add(i), *c.add(i));
        }
    }
}

/// How the exponentials are computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Several at once, with fused multiply-adds.
    #[cfg_attr(not(any(target_arch = "x86_64", target_arch = "aarch64")), allow(dead_code))]
    Fused,
    /// Several at once, each product rounded before it is added.
    #[cfg_attr(not(any(target_arch = "x86_64", target_arch = "aarch64")), allow(dead_code))]
    Plain,
    /// One call of the linked `exp` each.
    Library,
}

impl Way {
    fn runnable(self, kernel: Kernel) -> bool {
        #[cfg(target_arch = "x86_64")]
        let fused = std::arch::is_x86_feature_detected!("fma");
        #[cfg(not(target_arch = "x86_64"))]
        let fused = kernel == Kernel::Neon;
        let wide = kernel != Kernel::Scalar && kernel.runnable();
        match self {
            Way::Library => true,
            Way::Plain => wide,
            Way::Fused => wide && fused,
        }
    }

    /// The way that returns the bits of the linked `exp`, settled once per
    /// kernel by comparing 32,768 values (about 0.2 ms). The two vector ways
    /// differ in about one value in 2,000, so a few would not be enough.
    fn best(kernel: Kernel) -> Way {
        static NEON: OnceLock<Way> = OnceLock::new();
        static AVX2: OnceLock<Way> = OnceLock::new();
        static AVX512: OnceLock<Way> = OnceLock::new();
        let cell = match kernel {
            Kernel::Scalar => return Way::Library,
            Kernel::Neon => &NEON,
            Kernel::Avx2 => &AVX2,
            Kernel::Avx512 => &AVX512,
        };
        *cell.get_or_init(|| {
            [Way::Fused, Way::Plain]
                .into_iter()
                .find(|way| way.runnable(kernel) && way.matches_library(kernel))
                .unwrap_or(Way::Library)
        })
    }

    fn matches_library(self, kernel: Kernel) -> bool {
        // With these constants the update is e^c itself, for results up to 1.
        let plain = ShortMemory { beta: 1.0, epsilon: 0.0, gamma: 0.0, dt: 1.0 };
        const N: usize = 32_768;
        // Exponents from 0 down to -20, spread evenly by the golden ratio.
        let c: Vec<f64> = (0..N).map(|i| -20.0 * (i as f64 * 0.618_033_988_749_894_9).fract()).collect();
        let ones = vec![1.0; N];
        let (mut fast, mut library) = (vec![0.0; N], vec![0.0; N]);
        // Safety: buffers of N entries, and the caller checked `runnable`.
        unsafe {
            plain.run(kernel, self, fast.as_mut_ptr(), ones.as_ptr(), c.as_ptr(), N);
            plain.run(kernel, Way::Library, library.as_mut_ptr(), ones.as_ptr(), c.as_ptr(), N);
        }
        fast.iter().zip(&library).all(|(a, b)| a.to_bits() == b.to_bits())
    }
}

/// The algorithm's constants.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod constants {
    use super::ShortMemory;

    /// 128 / ln 2.
    pub(super) const INV_LN2: f64 = f64::from_bits(0x40671547652b82fe);
    /// Adding 1.5 · 2^52 rounds to an integer and leaves it in the low bits.
    pub(super) const SHIFT: f64 = f64::from_bits(0x4338000000000000);
    /// -ln 2 / 128, in two parts.
    pub(super) const NEG_LN2_HI: f64 = f64::from_bits(0xbf762e42fefa0000);
    pub(super) const NEG_LN2_LO: f64 = f64::from_bits(0xbd0cf79abc9e3b3a);
    /// e^r - 1 - r is about r²(C2 + C3 r) + r⁴(C4 + C5 r).
    pub(super) const C2: f64 = f64::from_bits(0x3fdffffffffffdbd);
    pub(super) const C3: f64 = f64::from_bits(0x3fc555555555543c);
    pub(super) const C4: f64 = f64::from_bits(0x3fa55555cf172b91);
    pub(super) const C5: f64 = f64::from_bits(0x3f81111167a4d017);
    /// From here on the library's `exp` takes another path (overflow and
    /// underflow), and so do we; see `saturates`.
    pub(super) const LARGE: f64 = 512.0;
    /// Close to `LARGE` and below it.
    pub(super) const CUT: f64 = 511.0;

    /// Whether exponents beyond ±`CUT` may be cut to ±`CUT`, for x_s in [0, 1].
    /// e^-511 is about 1e-222, so x falls to -ε and is clamped to 0, as it is
    /// with any smaller power; and ε·e^511 is far above 1, so x is clamped to 1,
    /// as with any larger one. This happens in steps of dt above about 34 (with
    /// β = 20), which the solver takes where nearly nothing moves.
    pub(super) fn saturates(s: &ShortMemory) -> bool {
        (1e-100..=1.0).contains(&s.epsilon)
    }
}

#[cfg(target_arch = "aarch64")]
mod arm {
    use super::constants::*;
    use super::{ShortMemory, TABLE};
    use std::arch::aarch64::*;

    /// Does whole pairs and returns how many entries are done. See `x86::avx512`.
    ///
    /// glibc on ARM rounds x·128/ln 2 with the instruction for it instead of
    /// adding and subtracting `SHIFT`, and so does the fused way here. The two
    /// can part only where that product is within its last bit of halfway
    /// between two integers, too rare for the tests to have met.
    ///
    /// Safety: as `ShortMemory::run`.
    pub(super) unsafe fn neon<const FUSED: bool>(
        s: &ShortMemory,
        out: *mut f64,
        from: *const f64,
        c: *const f64,
        n: usize,
    ) -> usize {
        let all = |x: f64| vdupq_n_f64(x);
        let both = |k: uint64x2_t| vminvq_u32(vreinterpretq_u32_u64(k)) != 0;
        // a·b + c
        let mul_add = |a: float64x2_t, b: float64x2_t, c: float64x2_t| {
            if FUSED { vfmaq_f64(c, a, b) } else { vaddq_f64(vmulq_f64(a, b), c) }
        };
        let saturates = saturates(s);
        let mut i = 0;
        while i + 2 <= n {
            let mut x = vmulq_f64(vmulq_f64(all(s.beta), vsubq_f64(vld1q_f64(c.add(i)), all(s.gamma))), all(s.dt));
            if !both(vcaltq_f64(x, all(LARGE))) {
                let y = vld1q_f64(from.add(i));
                if saturates && both(vandq_u64(vcgezq_f64(y), vcleq_f64(y, all(1.0)))) {
                    // An exponent that is not a number passes through both.
                    x = vminq_f64(all(CUT), vmaxq_f64(all(-CUT), x));
                } else {
                    for k in i..i + 2 {
                        *out.add(k) = s.one(*from.add(k), *c.add(k));
                    }
                    i += 2;
                    continue;
                }
            }
            let (k, bits) = if FUSED {
                let z = vmulq_f64(x, all(INV_LN2));
                (vrndaq_f64(z), vreinterpretq_u64_s64(vcvtaq_s64_f64(z)))
            } else {
                let shifted = vaddq_f64(vmulq_f64(x, all(INV_LN2)), all(SHIFT));
                (vsubq_f64(shifted, all(SHIFT)), vreinterpretq_u64_f64(shifted))
            };
            let r = mul_add(k, all(NEG_LN2_LO), mul_add(k, all(NEG_LN2_HI), x));

            let row = |bits: u64| vld1q_u64(TABLE.as_ptr().add((bits % 128) as usize) as *const u64);
            let (a, b) = (row(vgetq_lane_u64::<0>(bits)), row(vgetq_lane_u64::<1>(bits)));
            let tail = vreinterpretq_f64_u64(vzip1q_u64(a, b));
            let scale = vreinterpretq_f64_u64(vaddq_u64(vzip2q_u64(a, b), vshlq_n_u64::<45>(bits)));

            let r2 = vmulq_f64(r, r);
            let low = mul_add(mul_add(r, all(C3), all(C2)), r2, vaddq_f64(tail, r));
            let e = mul_add(vmulq_f64(r2, r2), mul_add(r, all(C5), all(C4)), low);
            let e = mul_add(scale, e, scale);

            let y = vmulq_f64(vaddq_f64(vld1q_f64(from.add(i)), all(s.epsilon)), e);
            let y = vsubq_f64(y, all(s.epsilon));
            vst1q_f64(out.add(i), vminq_f64(all(1.0), vmaxq_f64(all(0.0), y)));
            i += 2;
        }
        i
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::constants::*;
    use super::{ShortMemory, TABLE};
    use std::arch::x86_64::*;

    /// Does whole blocks of eight and returns how many entries are done.
    ///
    /// Safety: as `ShortMemory::run`; the CPU has AVX-512F and AVX2.
    #[target_feature(enable = "avx512f,avx2")]
    pub(super) unsafe fn avx512<const FUSED: bool>(
        s: &ShortMemory,
        out: *mut f64,
        from: *const f64,
        c: *const f64,
        n: usize,
    ) -> usize {
        let all = |x: f64| _mm512_set1_pd(x);
        // a·b + c
        let mul_add = |a: __m512d, b: __m512d, c: __m512d| {
            if FUSED { _mm512_fmadd_pd(a, b, c) } else { _mm512_add_pd(_mm512_mul_pd(a, b), c) }
        };
        let saturates = saturates(s);
        let mut i = 0;
        while i + 8 <= n {
            let mut x = _mm512_mul_pd(
                _mm512_mul_pd(all(s.beta), _mm512_sub_pd(_mm512_loadu_pd(c.add(i)), all(s.gamma))),
                all(s.dt),
            );
            if _mm512_cmp_pd_mask::<_CMP_LT_OQ>(_mm512_abs_pd(x), all(LARGE)) != 0xff {
                let y = _mm512_loadu_pd(from.add(i));
                let usual = _mm512_cmp_pd_mask::<_CMP_GE_OQ>(y, all(0.0))
                    & _mm512_cmp_pd_mask::<_CMP_LE_OQ>(y, all(1.0));
                if saturates && usual == 0xff {
                    // An exponent that is not a number passes through both.
                    x = _mm512_min_pd(all(CUT), _mm512_max_pd(all(-CUT), x));
                } else {
                    for k in i..i + 8 {
                        *out.add(k) = s.one(*from.add(k), *c.add(k));
                    }
                    i += 8;
                    continue;
                }
            }
            let shifted = mul_add(x, all(INV_LN2), all(SHIFT));
            let k = _mm512_sub_pd(shifted, all(SHIFT));
            let r = mul_add(k, all(NEG_LN2_LO), mul_add(k, all(NEG_LN2_HI), x));

            // Each lane's row of the table: two numbers side by side, one load.
            let bits = _mm512_castpd_si512(shifted);
            let mut at = [0u64; 8];
            _mm512_storeu_si512(at.as_mut_ptr() as *mut _, _mm512_and_si512(bits, _mm512_set1_epi64(127)));
            let row = |k: usize| _mm_loadu_si128(TABLE.as_ptr().add(at[k] as usize) as *const __m128i);
            let four = |k: usize| {
                let z = _mm512_inserti32x4::<1>(_mm512_castsi128_si512(row(k)), row(k + 2));
                _mm512_inserti32x4::<3>(_mm512_inserti32x4::<2>(z, row(k + 4)), row(k + 6))
            };
            let (even, odd) = (four(0), four(1));
            let tail = _mm512_castsi512_pd(_mm512_unpacklo_epi64(even, odd));
            let scale = _mm512_add_epi64(_mm512_unpackhi_epi64(even, odd), _mm512_slli_epi64::<45>(bits));
            let scale = _mm512_castsi512_pd(scale);

            let r2 = _mm512_mul_pd(r, r);
            let low = mul_add(mul_add(r, all(C3), all(C2)), r2, _mm512_add_pd(tail, r));
            let e = mul_add(_mm512_mul_pd(r2, r2), mul_add(r, all(C5), all(C4)), low);
            let e = mul_add(scale, e, scale);

            let y = _mm512_mul_pd(_mm512_add_pd(_mm512_loadu_pd(from.add(i)), all(s.epsilon)), e);
            let y = _mm512_sub_pd(y, all(s.epsilon));
            _mm512_storeu_pd(out.add(i), _mm512_min_pd(all(1.0), _mm512_max_pd(all(0.0), y)));
            i += 8;
        }
        i
    }

    /// Safety: as `ShortMemory::run`; the CPU has AVX2 and FMA.
    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn avx2_fused(
        s: &ShortMemory,
        out: *mut f64,
        from: *const f64,
        c: *const f64,
        n: usize,
    ) -> usize {
        avx2(s, out, from, c, n, |a, b, c| _mm256_fmadd_pd(a, b, c))
    }

    /// Safety: as `ShortMemory::run`; the CPU has AVX2.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn avx2_plain(
        s: &ShortMemory,
        out: *mut f64,
        from: *const f64,
        c: *const f64,
        n: usize,
    ) -> usize {
        avx2(s, out, from, c, n, |a, b, c| _mm256_add_pd(_mm256_mul_pd(a, b), c))
    }

    /// `avx512` in blocks of four.
    #[inline(always)]
    unsafe fn avx2(
        s: &ShortMemory,
        out: *mut f64,
        from: *const f64,
        c: *const f64,
        n: usize,
        mul_add: impl Fn(__m256d, __m256d, __m256d) -> __m256d,
    ) -> usize {
        let all = |x: f64| _mm256_set1_pd(x);
        let saturates = saturates(s);
        let mut i = 0;
        while i + 4 <= n {
            let mut x = _mm256_mul_pd(
                _mm256_mul_pd(all(s.beta), _mm256_sub_pd(_mm256_loadu_pd(c.add(i)), all(s.gamma))),
                all(s.dt),
            );
            let size = _mm256_andnot_pd(all(-0.0), x);
            if _mm256_movemask_pd(_mm256_cmp_pd::<_CMP_LT_OQ>(size, all(LARGE))) != 0xf {
                let y = _mm256_loadu_pd(from.add(i));
                let usual =
                    _mm256_and_pd(_mm256_cmp_pd::<_CMP_GE_OQ>(y, all(0.0)), _mm256_cmp_pd::<_CMP_LE_OQ>(y, all(1.0)));
                if saturates && _mm256_movemask_pd(usual) == 0xf {
                    x = _mm256_min_pd(all(CUT), _mm256_max_pd(all(-CUT), x));
                } else {
                    for k in i..i + 4 {
                        *out.add(k) = s.one(*from.add(k), *c.add(k));
                    }
                    i += 4;
                    continue;
                }
            }
            let shifted = mul_add(x, all(INV_LN2), all(SHIFT));
            let k = _mm256_sub_pd(shifted, all(SHIFT));
            let r = mul_add(k, all(NEG_LN2_LO), mul_add(k, all(NEG_LN2_HI), x));

            let bits = _mm256_castpd_si256(shifted);
            let mut at = [0u64; 4];
            _mm256_storeu_si256(at.as_mut_ptr() as *mut _, _mm256_and_si256(bits, _mm256_set1_epi64x(127)));
            let row = |k: usize| _mm_loadu_si128(TABLE.as_ptr().add(at[k] as usize) as *const __m128i);
            let even = _mm256_inserti128_si256::<1>(_mm256_castsi128_si256(row(0)), row(2));
            let odd = _mm256_inserti128_si256::<1>(_mm256_castsi128_si256(row(1)), row(3));
            let tail = _mm256_castsi256_pd(_mm256_unpacklo_epi64(even, odd));
            let scale = _mm256_add_epi64(_mm256_unpackhi_epi64(even, odd), _mm256_slli_epi64::<45>(bits));
            let scale = _mm256_castsi256_pd(scale);

            let r2 = _mm256_mul_pd(r, r);
            let low = mul_add(mul_add(r, all(C3), all(C2)), r2, _mm256_add_pd(tail, r));
            let e = mul_add(_mm256_mul_pd(r2, r2), mul_add(r, all(C5), all(C4)), low);
            let e = mul_add(scale, e, scale);

            let y = _mm256_mul_pd(_mm256_add_pd(_mm256_loadu_pd(from.add(i)), all(s.epsilon)), e);
            let y = _mm256_sub_pd(y, all(s.epsilon));
            _mm256_storeu_pd(out.add(i), _mm256_min_pd(all(1.0), _mm256_max_pd(all(0.0), y)));
            i += 4;
        }
        i
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn unit(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn wide_kernels() -> Vec<Kernel> {
        Kernel::available().into_iter().filter(|&k| k != Kernel::Scalar).collect()
    }

    /// How many of the results differ in any bit from one `exp` per clause.
    fn wrong(s: &ShortMemory, kernel: Kernel, way: Way, x: &[f64], c: &[f64]) -> usize {
        let mut got = vec![7.0; x.len()];
        assert!(x.len() == c.len() && way.runnable(kernel));
        // Safety: checked in the line above.
        unsafe { s.run(kernel, way, got.as_mut_ptr(), x.as_ptr(), c.as_ptr(), x.len()) };
        (0..x.len()).filter(|&i| got[i].to_bits() != s.one(x[i], c[i]).to_bits()).count()
    }

    #[test]
    fn a_vector_way_is_found_with_the_c_libraries_we_ship_with() {
        if cfg!(all(target_os = "linux", any(target_env = "gnu", target_env = "musl"))) {
            for kernel in wide_kernels() {
                assert_ne!(Way::best(kernel), Way::Library, "{}", kernel.name());
            }
        }
    }

    #[test]
    fn every_bit_is_that_of_the_library() {
        let mut rng = Rng(3);
        // From steps so small that e^x rounds to 1, to overflow and beyond.
        for dt in [1e-18, 1e-9, 1.0 / 128.0, 0.05, 0.3, 1.0, 7.0, 40.0, 60.0, 1000.0] {
            let s = ShortMemory { beta: 20.0, epsilon: 1e-3, gamma: 0.25, dt };
            for n in (0..20).chain([20_000]) {
                let mut x: Vec<f64> = (0..n).map(|_| rng.unit()).collect();
                let mut c: Vec<f64> = (0..n).map(|_| rng.unit()).collect();
                for i in (0..n).step_by(5) {
                    (x[i], c[i]) = [(0.0, 0.0), (1.0, 1.0), (0.0, 1.0), (1.0, 0.0), (0.5, 0.25)][i / 5 % 5];
                }
                for kernel in Kernel::available() {
                    assert_eq!(wrong(&s, kernel, Way::best(kernel), &x, &c), 0, "{} dt {dt} n {n}", kernel.name());
                    let mut out = vec![7.0; n];
                    s.update(kernel, &mut out, &x, &c);
                    let mut in_place = x.clone();
                    s.update_in_place(kernel, &mut in_place, &c);
                    for i in 0..n {
                        assert_eq!(out[i].to_bits(), s.one(x[i], c[i]).to_bits());
                        assert_eq!(out[i].to_bits(), in_place[i].to_bits());
                    }
                }
            }
        }
    }

    /// Exponents past the cut together with everything that forbids cutting.
    #[test]
    fn far_exponents_are_cut_only_where_that_changes_nothing() {
        let mut rng = Rng(6);
        for epsilon in [0.0, 1e-250, 1e-100, 1e-3, 1.0, 1e10] {
            for dt in [26.0, 40.0, 1000.0] {
                let s = ShortMemory { beta: 20.0, epsilon, gamma: 0.25, dt };
                for odd in [0.5, 0.0, -0.0, -0.5, 1e250, -1e-3, f64::INFINITY] {
                    let x: Vec<f64> = (0..400).map(|i| if i % 7 == 0 { odd } else { rng.unit() }).collect();
                    let c: Vec<f64> = (0..400).map(|_| 1.2 * rng.unit() - 0.1).collect();
                    for kernel in wide_kernels() {
                        let bad = wrong(&s, kernel, Way::best(kernel), &x, &c);
                        assert_eq!(bad, 0, "{} eps {epsilon} dt {dt} x {odd}", kernel.name());
                    }
                }
                // Not a number stays that; its payload is nobody's business.
                let mut x = [0.5; 16];
                let mut c = [0.5; 16];
                (x[3], c[10]) = (f64::NAN, f64::NAN);
                for kernel in Kernel::available() {
                    let mut out = [7.0; 16];
                    s.update(kernel, &mut out, &x, &c);
                    for i in 0..16 {
                        assert_eq!(out[i].is_nan(), i == 3 || i == 10, "{} entry {i}: {}", kernel.name(), out[i]);
                    }
                }
            }
        }
    }

    /// The bare exponential, without the clamp to hide anything below 1.
    #[test]
    fn the_exponential_itself_matches_over_its_whole_range() {
        let mut rng = Rng(9);
        let plain = ShortMemory { beta: 1.0, epsilon: 0.0, gamma: 0.0, dt: 1.0 };
        for low in [1.0, 40.0, 511.0, 800.0] {
            let c: Vec<f64> = (0..200_000).map(|_| -low * rng.unit()).collect();
            let x: Vec<f64> = (0..c.len()).map(|_| rng.unit()).collect();
            for kernel in wide_kernels() {
                assert_eq!(wrong(&plain, kernel, Way::best(kernel), &x, &c), 0, "{} to -{low}", kernel.name());
            }
        }
    }

    #[test]
    fn the_probe_can_tell_the_two_ways_apart() {
        for kernel in wide_kernels().into_iter().filter(|&k| Way::Fused.runnable(k)) {
            let both = [Way::Fused, Way::Plain].map(|way| way.matches_library(kernel));
            assert!(both != [true, true], "{}", kernel.name());
        }
    }

    /// The library's algorithm for one number, written out; `fused` picks the
    /// rounding. One of the two is checked against the linked `exp` above; this
    /// holds the other to the same source, whichever library is linked.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn written_out(x: f64, fused: bool) -> f64 {
        let f = f64::from_bits;
        let mul_add = |a: f64, b: f64, c: f64| if fused { a.mul_add(b, c) } else { a * b + c };
        let shift = f(0x4338000000000000);
        let shifted = mul_add(x, f(0x40671547652b82fe), shift);
        let k = shifted - shift;
        let r = mul_add(k, f(0xbd0cf79abc9e3b3a), mul_add(k, f(0xbf762e42fefa0000), x));
        let [tail, base] = TABLE[(shifted.to_bits() % 128) as usize];
        let scale = f(base.wrapping_add(shifted.to_bits() << 45));
        let r2 = r * r;
        let low = mul_add(mul_add(r, f(0x3fc555555555543c), f(0x3fdffffffffffdbd)), r2, f(tail) + r);
        let e = mul_add(r2 * r2, mul_add(r, f(0x3f81111167a4d017), f(0x3fa55555cf172b91)), low);
        mul_add(scale, e, scale)
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    #[test]
    fn both_ways_follow_the_algorithm_written_out() {
        let mut rng = Rng(5);
        let plain = ShortMemory { beta: 1.0, epsilon: 0.0, gamma: 0.0, dt: 1.0 };
        let c: Vec<f64> = (0..200_000).map(|_| -30.0 * rng.unit()).collect();
        let ones = vec![1.0; c.len()];
        for kernel in wide_kernels() {
            for (way, fused) in [(Way::Fused, true), (Way::Plain, false)] {
                if !way.runnable(kernel) {
                    continue;
                }
                let mut got = vec![7.0; c.len()];
                // Safety: buffers of one length, and `runnable` checked.
                unsafe { plain.run(kernel, way, got.as_mut_ptr(), ones.as_ptr(), c.as_ptr(), c.len()) };
                for (got, &c) in got.iter().zip(&c) {
                    let want = written_out(c, fused);
                    assert_eq!(got.to_bits(), want.to_bits(), "{} {way:?} exp({c})", kernel.name());
                }
            }
        }
    }
}
