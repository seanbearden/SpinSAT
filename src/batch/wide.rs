//! Eight doubles, one of each run, with the few operations a step needs.
//!
//! The step is written once, over this trait, and compiled for each kernel.
//! Every operation is the plain one on each of the eight values, so all
//! versions return the same bits. The compiler does not find these vectors
//! by itself in loops over arrays: that was ten times slower.
//!
//! Safety: the methods of a type may only run on a CPU that has its
//! instructions, and only inside a function compiled for them.

use super::{Lanes, LANES};

pub(in crate::batch) trait Wide: Copy {
    type Mask: Copy;
    unsafe fn splat(x: f64) -> Self;
    unsafe fn load(x: &Lanes) -> Self;
    unsafe fn store(self, to: &mut Lanes);
    unsafe fn add(self, b: Self) -> Self;
    unsafe fn sub(self, b: Self) -> Self;
    unsafe fn mul(self, b: Self) -> Self;
    /// Flip the bits of `b` in `self`.
    unsafe fn xor(self, b: Self) -> Self;
    unsafe fn lt(self, b: Self) -> Self::Mask;
    /// `yes` where the mask holds, else `no`.
    unsafe fn pick(m: Self::Mask, yes: Self, no: Self) -> Self;
    /// `if self > b { self } else { b }`.
    unsafe fn max(self, b: Self) -> Self;
    /// `if self < b { self } else { b }`.
    unsafe fn min(self, b: Self) -> Self;
    /// Where the first mask holds and the second does not.
    unsafe fn and_not(m: Self::Mask, not: Self::Mask) -> Self::Mask;
    /// `f64::clamp` of each value.
    #[inline(always)]
    unsafe fn clamp(self, lo: Self, hi: Self) -> Self {
        hi.min(lo.max(self))
    }
}

/// Plain arrays, for any CPU.
#[derive(Clone, Copy)]
pub(super) struct Plain([f64; LANES]);

macro_rules! lanewise {
    ($j:ident => $e:expr) => {{
        let mut out = [Default::default(); LANES];
        let mut $j = 0;
        while $j < LANES {
            out[$j] = $e;
            $j += 1;
        }
        out
    }};
}

impl Wide for Plain {
    type Mask = [bool; LANES];
    #[inline(always)]
    unsafe fn splat(x: f64) -> Self {
        Plain([x; LANES])
    }
    #[inline(always)]
    unsafe fn load(x: &Lanes) -> Self {
        Plain(x.0)
    }
    #[inline(always)]
    unsafe fn store(self, to: &mut Lanes) {
        to.0 = self.0;
    }
    #[inline(always)]
    unsafe fn add(self, b: Self) -> Self {
        Plain(lanewise!(j => self.0[j] + b.0[j]))
    }
    #[inline(always)]
    unsafe fn sub(self, b: Self) -> Self {
        Plain(lanewise!(j => self.0[j] - b.0[j]))
    }
    #[inline(always)]
    unsafe fn mul(self, b: Self) -> Self {
        Plain(lanewise!(j => self.0[j] * b.0[j]))
    }
    #[inline(always)]
    unsafe fn xor(self, b: Self) -> Self {
        Plain(lanewise!(j => f64::from_bits(self.0[j].to_bits() ^ b.0[j].to_bits())))
    }
    #[inline(always)]
    unsafe fn lt(self, b: Self) -> Self::Mask {
        lanewise!(j => self.0[j] < b.0[j])
    }
    #[inline(always)]
    unsafe fn max(self, b: Self) -> Self {
        Plain(lanewise!(j => if self.0[j] > b.0[j] { self.0[j] } else { b.0[j] }))
    }
    #[inline(always)]
    unsafe fn min(self, b: Self) -> Self {
        Plain(lanewise!(j => if self.0[j] < b.0[j] { self.0[j] } else { b.0[j] }))
    }
    #[inline(always)]
    unsafe fn and_not(m: Self::Mask, not: Self::Mask) -> Self::Mask {
        lanewise!(j => m[j] & !not[j])
    }
    #[inline(always)]
    unsafe fn pick(m: Self::Mask, yes: Self, no: Self) -> Self {
        Plain(lanewise!(j => if m[j] { yes.0[j] } else { no.0[j] }))
    }
}

/// `Wide` for `$n` vectors of `$w` doubles in a row.
macro_rules! wide {
    ($name:ident, $n:literal x $w:literal of $v:ty, mask $m:ty,
     $splat:expr, $load:expr, $store:expr, $add:expr, $sub:expr, $mul:expr, $xor:expr,
     $lt:expr, $and_not:expr, $pick:expr, $max:expr, $min:expr) => {
        #[derive(Clone, Copy)]
        pub(in crate::batch) struct $name([$v; $n]);

        impl $name {
            #[inline(always)]
            unsafe fn both(a: Self, b: Self, f: impl Fn($v, $v) -> $v) -> Self {
                let mut out = a.0;
                let mut i = 0;
                while i < $n {
                    out[i] = f(a.0[i], b.0[i]);
                    i += 1;
                }
                $name(out)
            }
            #[inline(always)]
            unsafe fn test(a: Self, b: Self, f: impl Fn($v, $v) -> $m) -> [$m; $n] {
                let mut out = [f(a.0[0], b.0[0]); $n];
                let mut i = 1;
                while i < $n {
                    out[i] = f(a.0[i], b.0[i]);
                    i += 1;
                }
                out
            }
        }

        impl Wide for $name {
            type Mask = [$m; $n];
            #[inline(always)]
            unsafe fn splat(x: f64) -> Self {
                $name([$splat(x); $n])
            }
            #[inline(always)]
            unsafe fn load(x: &Lanes) -> Self {
                let p = x.0.as_ptr();
                let mut out = [$load(p); $n];
                let mut i = 1;
                while i < $n {
                    out[i] = $load(p.add(i * $w));
                    i += 1;
                }
                $name(out)
            }
            #[inline(always)]
            unsafe fn store(self, to: &mut Lanes) {
                let p = to.0.as_mut_ptr();
                let mut i = 0;
                while i < $n {
                    $store(p.add(i * $w), self.0[i]);
                    i += 1;
                }
            }
            #[inline(always)]
            unsafe fn add(self, b: Self) -> Self {
                Self::both(self, b, |a, b| $add(a, b))
            }
            #[inline(always)]
            unsafe fn sub(self, b: Self) -> Self {
                Self::both(self, b, |a, b| $sub(a, b))
            }
            #[inline(always)]
            unsafe fn mul(self, b: Self) -> Self {
                Self::both(self, b, |a, b| $mul(a, b))
            }
            #[inline(always)]
            unsafe fn xor(self, b: Self) -> Self {
                Self::both(self, b, |a, b| $xor(a, b))
            }
            #[inline(always)]
            unsafe fn lt(self, b: Self) -> Self::Mask {
                Self::test(self, b, |a, b| $lt(a, b))
            }
            #[inline(always)]
            unsafe fn max(self, b: Self) -> Self {
                Self::both(self, b, |a, b| $max(a, b))
            }
            #[inline(always)]
            unsafe fn min(self, b: Self) -> Self {
                Self::both(self, b, |a, b| $min(a, b))
            }
            #[inline(always)]
            unsafe fn and_not(m: Self::Mask, not: Self::Mask) -> Self::Mask {
                let mut out = m;
                let mut i = 0;
                while i < $n {
                    out[i] = $and_not(m[i], not[i]);
                    i += 1;
                }
                out
            }
            #[inline(always)]
            unsafe fn pick(m: Self::Mask, yes: Self, no: Self) -> Self {
                let mut out = no.0;
                let mut i = 0;
                while i < $n {
                    out[i] = $pick(m[i], yes.0[i], no.0[i]);
                    i += 1;
                }
                $name(out)
            }
        }
    };
}

#[cfg(target_arch = "x86_64")]
pub(in crate::batch) use x86::{Avx2, Avx512};

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::*;
    use std::arch::x86_64::*;

    wide!(Avx512, 1 x 8 of __m512d, mask __mmask8,
        _mm512_set1_pd, _mm512_loadu_pd, _mm512_storeu_pd, _mm512_add_pd, _mm512_sub_pd, _mm512_mul_pd,
        |a, b| _mm512_castsi512_pd(_mm512_xor_si512(_mm512_castpd_si512(a), _mm512_castpd_si512(b))),
        _mm512_cmp_pd_mask::<_CMP_LT_OQ>, |m: __mmask8, not: __mmask8| m & !not,
        |m, yes, no| _mm512_mask_blend_pd(m, no, yes), _mm512_max_pd, _mm512_min_pd);

    wide!(Avx2, 2 x 4 of __m256d, mask __m256d,
        _mm256_set1_pd, _mm256_loadu_pd, _mm256_storeu_pd, _mm256_add_pd, _mm256_sub_pd, _mm256_mul_pd,
        _mm256_xor_pd, _mm256_cmp_pd::<_CMP_LT_OQ>, |m, not| _mm256_andnot_pd(not, m),
        |m, yes, no| _mm256_blendv_pd(no, yes, m), _mm256_max_pd, _mm256_min_pd);
}

#[cfg(target_arch = "aarch64")]
pub(in crate::batch) use arm::Neon;

#[cfg(target_arch = "aarch64")]
mod arm {
    use super::*;
    use std::arch::aarch64::*;

    wide!(Neon, 4 x 2 of float64x2_t, mask uint64x2_t,
        vdupq_n_f64, vld1q_f64, vst1q_f64, vaddq_f64, vsubq_f64, vmulq_f64,
        |a, b| vreinterpretq_f64_u64(veorq_u64(vreinterpretq_u64_f64(a), vreinterpretq_u64_f64(b))),
        vcltq_f64, vbicq_u64, |m, yes, no| vbslq_f64(m, yes, no),
        // Not `vmaxq_f64`, which has its own rule for zeros of two signs.
        |a, b| vbslq_f64(vcgtq_f64(a, b), a, b), |a, b| vbslq_f64(vcltq_f64(a, b), a, b));
}
