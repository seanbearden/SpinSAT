# The derivative kernels

A solve spends over 90% of its time computing the right-hand side of the
equations of motion (`compute_derivatives`). `src/kernel.rs` holds four
versions of that computation and picks one when the solver starts:

| Kernel | Needs | Clauses at once |
|--------|-------|-----------------|
| `scalar` | nothing (any CPU, any architecture) | 1 |
| `neon` | 64-bit ARM (`src/kernel/neon.rs`) | 2 |
| `avx2` | x86-64 with AVX2 | 4 |
| `avx512` | x86-64 with AVX-512F | 8 |

The solver prints the one it uses, how it forms the sums and how it reads the
voltages: `c Kernel: avx512 (sums by clause, plain loads)`.

## Every kernel returns the same bits

The paper's measurements and the recorded benchmarks count integration steps.
A faster kernel that changed rounding would change trajectories, and with them
step counts and solve rates. So the rule for this file is: **the same
floating-point operations as the plain loop of v0.5.15, in the same order.**

Why that still leaves room to be faster:

1. **Clauses are independent.** `C_m`, `dx_s`, `dx_l` and a clause's terms
   depend only on that clause's three voltages and two memories. Doing eight
   clauses in one instruction performs the same eight operations.
2. **No reassociation, and no fused multiply-add unless it cannot matter.**
   `a * b + c` stays a rounded multiply followed by a rounded add. The one
   exception multiplies by a half, which is exact (see "Lean blocks").
3. **Polarity is a sign flip.** `q * x` with `q = ±1` is exact, and equals
   flipping the sign bit of `x` when `q = -1`. The kernels store each literal
   as `variable << 1 | negated` and flip bits instead of multiplying.
4. **The rigidity term goes to every literal, as itself or as -0.0.** Only the
   literal that attains the minimum gets a rigidity term. Adding `-0.0` to the
   others is exact for every `x`, including `x = +0.0` and `x = -0.0`, so the
   "which literal" branch becomes a select.
5. **Sums into `dv` keep their order.** This is the only place where order
   matters: `dv[n]` is a sum over the clauses that hold variable `n`, and
   floating-point addition is not associative. Each variable's terms are added
   in clause order, starting from `+0.0`, in every kernel.

A formula is stored as one flat list of literals. Stretches of consecutive
clauses that have exactly three literals on three different variables are
recorded as "runs", which the wide kernels work on directly. Other clauses are
taken eight at a time as well, as "padded blocks" (below). What is left goes
through the general one-clause code.

### Two ways to form the sums

* **By clause** (`SPINSAT_SUMS=clause`): walk the clauses and add each term to
  its variable, as the plain loop does. The wide kernels take the clauses in
  blocks of eight (AVX-512) or four (AVX2). In a block that names no variable
  twice there is no order to keep, because every term goes to a different
  entry of `dv`: the block reads its 24 (or 12) sums, adds the gradient terms,
  then the rigidity terms, and writes them back, all lanes at once. Only a
  block with a repeated variable adds its clauses one after another. Which
  blocks are free is worked out once per formula (`FreeBlocks`) and costs two
  bits per clause.
* **By variable** (`SPINSAT_SUMS=variable`): write every literal's gradient
  term and rigidity term (or -0.0) to a buffer, then walk the variables and add
  up each one's terms in clause order. Different variables do not interact, so
  eight of them are summed side by side.

Both give the same bits. The solver sums by clause, except where all four of
these hold: the kernel is `avx512`; the lean blocks with plain loads cannot be
used (the machine reads with gathers, or `--activity-threshold` is set); the
formula has at most 32,768 literals (`BY_VARIABLE_MAX_LITERALS`; beyond that
the buffer leaves the second-level cache); and few clauses are in free blocks
of eight: under 33% (`FREE_SHARE_MIN_LEAN`), or under 65% with
`--activity-threshold` (`FREE_SHARE_MIN`). The last happens in small
formulas and in formulas whose neighboring clauses share variables. Both
limits were set on one machine, with 2 MB of second-level cache per core;
neither has been measured on the competition's Xeon 8368, which has 1.25 MB.

### Lean blocks

A step is limited by the number of instructions, not by memory: on the Ice
Lake Xeon below, a block of eight clauses took about 118 clock cycles even
with everything in the first-level cache. `lean8` (AVX-512) and `lean4` (AVX2)
compute the same block in about 85 to 90 and 121 cycles (119 and about 170
before). Each shortcut returns the same bits:

* **`0.5 * (1 - q v)` is one fused operation**, `0.5 - (0.5 q) v`. Halving is
  exact in binary, so both forms round the same exact number once. AVX-512
  only: a CPU can have AVX2 without fused operations.
* **The minimum is always a literal's own.** The plain loop starts its search
  at 1. With voltages within [-1, 1] no literal's L is above 1, so the two
  smallest values come from plain minimum and maximum instructions.
* **The rigidity term needs no second look at the voltage.** For the literal
  that attains the minimum, `0.5 * (q - v)` is `q L`, and `L` is already there.
  Only the sign of a zero can differ, and no sum can show it: the sums start
  at `+0.0`, and adding any zero to `+0.0` gives `+0.0`.
* **Polarity is applied once per term, at the end**, and signs and addresses of
  a block's literals are worked out once per formula (`Block8`, 104 bytes for
  eight clauses).

The integrators clamp the voltages to [-1, 1] after every step and inner
stage. The kernel checks that each time (`max_abs`), and that clause skipping
is off; if either fails, the plain blocks run.

The solver also starts its arrays on cache lines (`src/aligned.rs`). `malloc`
gives 16-byte alignment, with which every 64-byte load or store touches two
lines; this makes the state update nearly twice as fast at 2,000 variables
(7.1 to 4.0 microseconds).

### Padded blocks: clauses of other widths

Eight consecutive clauses of any widths are computed together as if all were
as wide as the widest (`padded8`, and `padded4` twice with AVX2). A place that a
clause does not fill gets values that cannot change a bit:

* **its L is 1**, the value the plain loop starts its search with. A literal
  only becomes the minimum by being strictly smaller, so an empty place never
  does, and the second smallest starts at 1 in any case;
* **its term is -0.0**, for the variable of its clause's first literal. Adding
  -0.0 changes no number.

The sums follow the rule of the 3-literal blocks: all lanes at once where the
eight clauses (four, with AVX2) name no variable twice, otherwise clause after
clause. That order also covers a clause that names a variable twice.

`Plan` works out once per formula which clauses go where, in clause order:
whole blocks of eight inside runs of 3-literal clauses go to `Block8`; anything
between them is padded if the widest of the eight has at most 32 literals and
at least half of the places are filled; the rest is done one clause at a time.
A padded block takes 36 bytes per place of its widest clause. The same blocks
serve `clause_constraints`, which Strang calls. Like the lean blocks they need
voltages within [-1, 1] and no clause skipping, else the plain code runs.

Ordinary 3-SAT profits as well, because the solver's preprocessing leaves some
clauses of other widths, which used to break up the runs.

### ARM

`neon` is the lean and padded blocks for two clauses at once, for every 64-bit
ARM CPU: a Raspberry Pi 5, an Apple-silicon Mac, an ARM server. It has no other
blocks. With clause skipping, voltages outside [-1, 1] or
`SPINSAT_SUMS=variable` it runs the scalar code. ARM has no gather, so there is
one way to read voltages and `SPINSAT_READS` does nothing.

The exact memory update has a NEON version too. glibc on ARM rounds x to a
multiple of ln 2 / 128 with a dedicated instruction, and the fused version here
does the same. On macOS the library's `exp` is another algorithm; where neither
version matches it, the update calls `exp` one clause at a time as before.

The fast kernel has no NEON version; `--fast-kernel` runs its portable code.

### Two ways to read the voltages

A block of eight clauses needs eight voltages from eight places in memory. The
wide kernels can read them with one gather instruction, or with eight plain
loads. Both read the same numbers, so no bit of a result depends on it, but
the cost does:

| CPU | One gather of 8 doubles | 8 plain loads |
|-----|-------------------------|---------------|
| Ice Lake Xeon, 2.60 GHz, family 6, model 106 | 9.1 to 9.4 ns | 2.6 ns |

On the 2.30 GHz Xeon (family 6, model 167) that most tables below come from,
reading more with gathers made steps faster, so they must be much cheaper
there; the instruction itself was not timed on that machine. A likely reason
for the difference is Intel's 2023 microcode fix for
[gather data sampling](https://docs.kernel.org/admin-guide/hw-vuln/gather_data_sampling.html).
That is a guess: the virtual machine does not report whether it has the fix.

The model number does not tell whether a machine has the slow gathers, so the
solver times both ways when it starts, on a small built-in formula, and keeps
the faster one (`Reads`). That takes about 0.2 ms, and up to about 3 ms where
the two are close. `SPINSAT_READS=gather` or `loads` skips the timing. The
fast kernel uses the same choice. In 2,000 launches on the Ice Lake machine,
half of them with twice as many at once as it has cores, it chose plain loads
every time. (A first version that stopped after 15 rounds chose wrong in 3 of
40 launches with AVX-512: a core runs those instructions at a third of its
speed for its first 0.1 to 1.5 ms.)

The code reads through `read_volatile`, because the compiler otherwise
recognizes eight loads and turns them back into a gather.

### The exact memory update

All methods except Euler advance x_s by the exact solution for a frozen C_m,
`(x_s + ε)·exp(β(C_m - γ)·dt) - ε`. `src/exp.rs` computes it for eight clauses
(AVX-512) or four (AVX2) at once, with the bits that one call of the library's
`exp` per clause gives.

Two accurate versions of `exp` still differ in the last bit now and then, so
this needs the library's own algorithm. glibc and musl share one, from Arm's
Optimized Routines (S. Nagy, MIT license): with k = round(128 x / ln 2) and
r = x - k ln 2 / 128, e^x = 2^(k/128) · e^r, where the power comes from a table
of 128 entries and e^r - 1 from a polynomial of degree five. They round
differently:

* **glibc** uses fused multiply-adds on a CPU that has them;
* **musl**, which the released binary links, rounds each product.

So these methods have always given slightly different trajectories in a
`cargo build` and in the released binary. That is still so: before its first
use, the solver compares both versions with the linked `exp` on 32,768 values
(about 0.2 ms) and uses the one that agrees everywhere. The two differ in about
one value in 2,000. If neither agrees (another library), it calls `exp` one
clause at a time, as before. `scripts/gen_exp_table.py` makes the table.

The remaining loops of a step (`kernel::map`, `clause_constraints`) are the
plain ones, compiled once per kernel.

### How often a block is free

In random 3-SAT eight clauses rarely meet: they name 24 variables out of N, so
the chance that no two agree is about exp(-252/N) (252 pairs of literals in
different clauses). That is 0.36 at 250 variables, 0.60 at 500, 0.78 at 1,000
and 0.97 at 8,000.

## What is checked

`tests/bit_identical.rs` carries a copy of the v0.5.15 loop and compares, bit
for bit, on every kernel the test machine can run, both ways of summing and
both ways of reading:

* derivatives on random states, including clauses of width 0 to 70, repeated
  variables, unused variables, 3-literal stretches of every length up to 20,
  and blocks of eight clauses with one shared variable at every pair of
  places;
* whole trajectories of thousands of Euler steps under five parameter sets;
* the solver's own `euler_step`;
* state fingerprints recorded from the unchanged v0.5.15 library.

`tests/stages_bit_identical.rs` does the same for the other methods: it carries
the steps of v0.5.22 and follows them for up to 3,000 steps, with rejected BS3
steps, resets of the long-term memory, clause skipping and very large dt. The
tests in `src/exp.rs` compare more than a million values with the linked
library. They passed with glibc and, built separately, with musl. Of 41 errors
planted in this code, the tests catch 36. The five others change no result: the
last bit of the polynomial's smallest coefficient, a bound on ε the solver
never reaches, two checks for NaN that were redundant and are gone, and a
choice between two ways with equal results.

Clauses of other widths have their own cases there: every width from 1 to 12
and 31 to 33, mixtures, empty clauses, repeated variables, voltages exactly at
±1, and blocks with one shared variable at every pair of places. Of 51 errors
planted in the padded blocks, the tests catch 48. Two of the others change no
result (the sign of a zero, and the sign bit of an empty place); the third
needs a formula with 268 million variables.

The random states include voltages outside [-1, 1], where the lean blocks must
not run. Of 22 errors planted in the lean blocks and the code around them (a
lost sign, a tie given to the wrong literal, a block wrongly taken as free, a
missing guard), the tests catch all 22; one was missed until a test was fixed.

A deliberate change of rounding in any kernel (a fused multiply-add, a
regrouped product, `g + h` added before the running sum) fails these tests.

CI also runs the tests on an ARM machine (job `arm`), the only place where
`neon` is tested. To test it on an x86 machine, use an emulator: set the target
`aarch64-unknown-linux-gnu`, its cross compiler as linker, and
`qemu-aarch64 -L /usr/aarch64-linux-gnu` as runner. Tests that start the solver
as a second program fail there. Of 45 errors planted in the NEON code, the
tests catch 43. The other two concern a number exactly halfway between two
integers, or within its last bit of that, in the exponential.

GitHub's runners decide which kernels CI can run. A machine without AVX-512
tests only `scalar` and `avx2` (and, of the fast kernel, the portable and
AVX2 versions).

## Switches

| Environment variable | Values | Effect |
|----------------------|--------|--------|
| `SPINSAT_KERNEL` | `scalar`, `neon`, `avx2`, `avx512` | Use this kernel if the CPU supports it (otherwise the best available). With `--fast-kernel` it picks the fast kernel's version the same way (`scalar` = portable). |
| `SPINSAT_SUMS` | `clause`, `variable` | Force the way sums are formed. |
| `SPINSAT_READS` | `gather`, `loads` | Force the way voltages are read, in the default and the fast kernel. |

None of them changes any result. They exist for timing and for checking one kernel
against another.

## Measured speed

Machine: a cloud container with an Intel Xeon at 2.30 GHz (family 6, model
167, AVX-512), 4 virtual CPUs, one run at a time, Rust 1.100.1, release build.
This is not the competition's machine; seconds measured here say nothing about
its 5,000-second limit.

Method: the 20 files of `benchmarks/submission/` (planted 3-SAT, ratio 4.3),
default settings, seed 1, 8-second limit, every run twice. Old is v0.5.15;
the three new columns are the same new binary with `SPINSAT_KERNEL` set.
Speed is integration steps per second of CPU time over the whole run,
start-up and preprocessing included. Each cell is the median of 8 runs (4
files, 2 runs each) with the lowest and highest in brackets.

| Variables | v0.5.15 | scalar | avx2 | avx512 | Gain (scalar, avx2, avx512) |
|-----------|---------|--------|------|--------|------------------------------|
| 500 | 17,922 (16,005 to 18,779) | 27,912 (24,855 to 29,401) | 63,906 (49,021 to 67,467) | 87,309 (59,819 to 100,189) | 1.6x, 3.5x, 4.9x |
| 750 | 11,176 (10,827 to 11,382) | 17,237 (16,846 to 17,721) | 41,975 (38,076 to 45,730) | 58,459 (53,189 to 65,729) | 1.5x, 3.7x, 5.2x |
| 1,000 | 8,087 (7,960 to 8,380) | 12,223 (11,795 to 12,601) | 33,462 (32,546 to 34,419) | 47,767 (45,368 to 49,616) | 1.5x, 4.1x, 5.9x |
| 1,500 | 5,085 (4,917 to 5,148) | 7,400 (7,244 to 7,661) | 20,875 (20,568 to 21,343) | 30,528 (28,094 to 31,243) | 1.5x, 4.1x, 6.0x |
| 2,000 | 3,739 (3,677 to 3,789) | 5,355 (5,290 to 5,469) | 16,446 (16,234 to 16,535) | 25,781 (24,948 to 26,612) | 1.4x, 4.4x, 6.9x |

Over all 40 pairs of runs the gain is 5.9x with AVX-512 (lowest 3.6x, on a
0.3-second run where start-up counts; highest 7.1x), 4.1x with AVX2 (3.0x to
4.5x) and 1.5x with the scalar kernel (1.4x to 1.6x). Two runs of the same
file and kernel differ by about 1% (median; 7% at most).

Same results, checked on these files as well as in the tests:

* 10 of the 40 old runs solved within 8 seconds. The new binary, under each
  of the three kernels, printed the same model, step count, integration time,
  peak `x_l` and final step size in all 10.
* On every one of the 20 files, 100,000 Euler steps from the same start left
  the whole state (voltages, both memories, `alpha_m`, time) identical in every
  bit between the v0.5.15 library and each kernel with each way of summing.
* With `-m rk4`, `-m trapezoid`, `-m bs3`, `-m strang --activity-threshold
  0.01`, `--no-preprocess`, `--rigidity paper -z 0.003` and `--no-restart`,
  old and new printed the same model and step count on one file.

Time per clause in the derivative alone (3,187 clauses): 24 ns in v0.5.15,
16 ns scalar, 6.2 ns AVX2, 4.3 ns AVX-512. The clamped state update and the
maximum searches are vectorized too (5.3 to 1.6 microseconds per step at that
size).

On large formulas the gain is smaller, because memory traffic dominates: at
1.5 million variables (6.3 million clauses) the derivative takes 35 ns per
clause with AVX-512 and 51 ns with the scalar kernel. v0.5.15 was not timed at
that size.

This table and the next were measured where gathers are fast. See "Plain loads
instead of gathers" for a machine where they are slow.

### Summing free blocks at once (after v0.5.21)

**On a CPU with slow gathers this change alone made most steps slower**, which
was found only after it was merged; the next section has the numbers and the
fix. The gains below hold for the machine named here.

Up to v0.5.21 "by clause" always added one clause after another, and with
AVX-512 every formula above 32,768 literals (about 2,500 variables at ratio
4.3) was summed that way. Adding a free block's terms at once moves no bit and
makes AVX-512 steps 1.3 to 1.5 times faster at 3,000 to 50,000 variables.

Same machine as above. It was noisy that day (old and new whole runs, one
after the other, compared anywhere from 0.5x to 2.3x), so old and new were linked into one program
that takes turns: about a million clause-steps of the solver's Euler step with
one, then the same steps with the other, 100 turns each, comparing the CPU
time turn by turn. The gain is the median over the turns, averaged over two
rounds; the table gives the median file, lowest and highest in brackets. Times
are microseconds per step. Two rounds of one file differ by 1.6% (median; 25%
at worst). At the end of all 144 runs both sides held the same state, bit for
bit. Program, formulas and rows: `tools/free-blocks/`.

| Variables | Formulas | avx512, old to new | Gain | avx2, old to new | Gain |
|-----------|----------|--------------------|------|------------------|------|
| 500 | competition files, 4 | 11.2 to 11.6 | 0.98x (0.97 to 1.04) | 15.8 to 14.8 | 1.08x (1.06 to 1.09) |
| 750 | competition files, 4 | 18.4 to 17.9 | 1.05x (1.04 to 1.07) | 24.8 to 22.8 | 1.08x (1.06 to 1.09) |
| 1,000 | competition files, 4 | 24.0 to 21.7 | 1.11x (1.04 to 1.12) | 33.6 to 30.7 | 1.09x (1.06 to 1.09) |
| 1,500 | competition files, 4 | 38.1 to 32.8 | 1.14x (1.09 to 1.18) | 51.7 to 49.1 | 1.03x (0.96 to 1.09) |
| 2,000 | competition files, 4 | 55.3 to 45.2 | 1.19x (1.17 to 1.22) | 71.6 to 66.6 | 1.07x (1.05 to 1.11) |
| 300 | uniform, 1 | 6.1 to 6.2 | 1.00x | 10.4 to 9.8 | 1.05x |
| 3,000 | uniform, 2 | 115 to 89.5 | 1.33x (1.32 to 1.35) | 119 to 100 | 1.14x (1.09 to 1.19) |
| 5,000 | uniform, 2 | 192 to 123 | 1.48x (1.43 to 1.53) | 217 to 210 | 1.07x (1.05 to 1.09) |
| 8,000 | uniform, 2 | 286 to 197 | 1.46x (1.43 to 1.49) | 406 to 395 | 1.06x (1.05 to 1.08) |
| 20,000 | uniform, 2 | 879 to 636 | 1.35x (1.31 to 1.39) | 1,061 to 990 | 1.08x (1.08 to 1.09) |
| 50,000 | uniform, 2 | 2,484 to 1,714 | 1.46x (1.43 to 1.49) | 2,757 to 2,687 | 1.06x (1.03 to 1.09) |
| 300,000 | uniform, 1 | 51,114 to 41,605 | 1.24x | 72,931 to 47,025 | 1.56x |

* At 300 to 500 variables with AVX-512, and on two formulas built so that
  neighboring clauses share variables, the solver still sums by variable:
  0.98x to 1.01x, no change beyond the noise.
* The `scalar` kernel did not change, and measures 0.99x to 1.00x on four files.
* The cutoff `FREE_SHARE_MIN` was 0.5 in a first round, which made AVX-512
  steps 5% slower at 500 variables. It was raised to 0.65 (about 700
  variables) and checked on 27 formulas not used to pick it: medians 0.98x to
  1.01x from 500 to 750 variables, 1.07x to 1.09x from 800 to 1,000.
* Whole runs of the solver, old and new build in turn, 30 files, two kernels,
  three times: the same steps, integration time, peak `x_l` and final step
  size in all 180 pairs (with the cutoff at 0.5; the two ways of summing
  return the same bits, so the cutoff cannot change them).

### Plain loads instead of gathers

Machine: a cloud container with an Intel Xeon at 2.60 GHz (Ice Lake, family 6,
model 106, stepping 6, 1.25 MB of second-level cache per core, AVX-512), 4
virtual CPUs. That is the generation of the competition's Xeon Platinum 8368,
but not that machine, and whether gathers are slow there is not known.

Method as in the last section, with three versions taking turns in one
program: v0.5.21 (before free blocks), PR 95 (free blocks, gathers) and now
(free blocks, plain loads). 14 formulas: ten competition files, two of each
size to 2,000 variables, and one uniform formula of each larger size; 25 turns
each, two rounds. Times are microseconds per Euler step. All three ended every
run in the same state, bit for bit. The two rounds of one file differ by 1.6%
(median), 14% for one in ten, 21% at worst.

| Variables | avx512: v0.5.21, PR 95, now | Gain over each | avx2: v0.5.21, PR 95, now | Gain over each |
|---|---|---|---|---|
| 500 | 22.6, 22.6, 17.5 | 1.29x, 1.29x | 35.3, 51.1, 25.3 | 1.46x, 2.12x |
| 750 | 34.0, 41.4, 24.8 | 1.37x, 1.67x | 42.8, 64.1, 26.6 | 1.61x, 2.42x |
| 1,000 | 45.3, 56.5, 33.7 | 1.35x, 1.68x | 57.0, 86.6, 35.3 | 1.61x, 2.45x |
| 1,500 | 70.4, 86.4, 49.0 | 1.43x, 1.74x | 89.3, 132, 55.1 | 1.60x, 2.38x |
| 2,000 | 96.3, 115, 64.8 | 1.48x, 1.77x | 117, 175, 72.6 | 1.61x, 2.41x |
| 3,000 | 160, 175, 101 | 1.58x, 1.74x | 180, 265, 113 | 1.61x, 2.35x |
| 8,000 | 475, 513, 308 | 1.54x, 1.65x | 561, 797, 351 | 1.58x, 2.26x |
| 20,000 | 1,603, 1,620, 1,224 | 1.33x, 1.33x | 1,843, 2,344, 1,341 | 1.40x, 1.82x |
| 50,000 | 4,203, 3,905, 3,275 | 1.27x, 1.20x | 5,326, 6,069, 3,594 | 1.48x, 1.68x |

* PR 95 against v0.5.21, from the same rows: up to 1.5 times slower with AVX2,
  and 1.1 to 1.3 times slower with AVX-512 from 750 to 8,000 variables. Free
  blocks read the sums with gathers too, so they doubled the slow part.
* With plain loads the free blocks pay off here as well, and v0.5.21's own
  gathers are gone too, which is why the new version beats both.

The fast kernel (`--fast-kernel`), same machine, method and rows:

| Variables | avx512: v0.5.21, PR 95, now | Gain over each | avx2: v0.5.21, PR 95, now | Gain over each |
|---|---|---|---|---|
| 500 | 18.7, 19.9, 14.2 | 1.32x, 1.39x | 28.4, 30.2, 13.1 | 2.16x, 2.30x |
| 750 | 24.9, 25.2, 19.0 | 1.33x, 1.34x | 35.0, 34.9, 16.2 | 2.16x, 2.17x |
| 1,000 | 35.5, 35.9, 28.3 | 1.28x, 1.30x | 54.1, 54.3, 28.1 | 1.97x, 1.97x |
| 1,500 | 50.3, 50.9, 40.0 | 1.28x, 1.30x | 74.6, 74.1, 37.5 | 2.02x, 2.03x |
| 2,000 | 62.6, 64.1, 48.9 | 1.27x, 1.29x | 94.2, 94.3, 51.0 | 1.86x, 1.86x |
| 3,000 | 93.2, 92.5, 70.3 | 1.32x, 1.31x | 134, 134, 67.8 | 1.98x, 1.99x |
| 8,000 | 273, 275, 213 | 1.29x, 1.28x | 472, 473, 296 | 1.60x, 1.58x |
| 20,000 | 800, 810, 672 | 1.18x, 1.18x | 977, 990, 643 | 1.53x, 1.54x |
| 50,000 | 2,283, 2,276, 2,094 | 1.10x, 1.08x | 2,674, 2,650, 2,037 | 1.32x, 1.31x |

* Where gathers are fast, the solver keeps using them, through the same code
  as before. With `SPINSAT_READS=gather` on the Ice Lake machine, the new
  version runs at 0.99 to 1.03 times the speed of PR 95. The 2.30 GHz machine
  itself was not available to time again.

Program and rows: `tools/gather-cost/`.

### Lean blocks and aligned arrays

Same machine as in the last section (Ice Lake Xeon, family 6, model 106, 2.60
GHz) and same method: old is main at `6ea1346` (free blocks, plain loads), new
is this change, 31 turns each, two rounds. The 14 formulas are ten competition
files, two of each size to 2,000 variables, and one uniform formula of each
larger size. Times are microseconds per Euler step; the gain is the
median over files and rounds, lowest and highest in brackets. All runs ended
in the same state, bit for bit.

| Variables | avx512, old to new | Gain | avx2, old to new | Gain |
|---|---|---|---|---|
| 500 | 17.3 to 13.6 | 1.27x (1.26 to 1.31) | 17.4 to 13.4 | 1.30x (1.29 to 1.32) |
| 750 | 24.5 to 19.4 | 1.23x (1.22 to 1.33) | 26.3 to 19.7 | 1.33x (1.31 to 1.37) |
| 1,000 | 31.9 to 26.4 | 1.20x (1.16 to 1.24) | 36.2 to 27.1 | 1.33x (1.30 to 1.35) |
| 1,500 | 48.5 to 38.2 | 1.27x (1.22 to 1.31) | 53.6 to 40.8 | 1.33x (1.31 to 1.39) |
| 2,000 | 61.5 to 51.3 | 1.19x (1.14 to 1.25) | 71.9 to 54.3 | 1.33x (1.31 to 1.34) |
| 3,000 | 97.6 to 78.8 | 1.24x (1.24 to 1.25) | 112 to 84.3 | 1.33x (1.33 to 1.33) |
| 8,000 | 298 to 280 | 1.06x (1.05 to 1.07) | 339 to 276 | 1.24x (1.22 to 1.26) |
| 20,000 | 937 to 944 | 1.03x (1.02 to 1.04) | 1,026 to 921 | 1.15x (1.13 to 1.16) |
| 50,000 | 2,855 to 2,756 | 1.03x (0.99 to 1.07) | 3,533 to 2,877 | 1.23x (1.19 to 1.26) |

The two rounds of one file differ by 1.7% (median; 7.8% at worst).

* **Whole runs** (`-s 1 --max-steps 20000 --no-restart`, five files from 500
  to 2,000 variables, AVX-512, CPU time, best of five runs of each binary):
  1.23 to 1.30x with Euler, 1.05 to 1.09x with Strang and 1.08 to 1.12x with
  RK4, BS3 and trapezoid. Same steps, output and diagnostics in every pair. In
  a count of 5,000 or more evaluations each on one file, Strang, RK4 and BS3
  used the lean blocks every time; their smaller gain must come from the parts
  of their step that did not change.
* **Sums by variable** no longer pays with plain loads: by clause is 1.03 to
  1.27 times faster on 20 formulas from 100 to 2,000 variables, clustered ones
  included, and 2 to 3% slower at 60. (Two timings that said otherwise, 0.72
  and 0.78, fell in noisy moments; three repeats of one and two of the other
  gave 1.08 to 1.26.) With gathers it still pays.
* **With gathers** (`SPINSAT_READS=gather`) the lean blocks gain 1.03 to 1.15x
  on this machine. The 2.30 GHz machine, where gathers are fast, was not
  available, nor was an AMD machine.
* **The fast kernel** gains only from the alignment: 1.1x at 8,000 variables
  and nothing clear below (0.92 to 1.07x).
* **Tried and dropped:** each variable's voltage and running sum side by side,
  so that one load fetches both. No faster than lean blocks with plain loads,
  and 0.78 to 0.91x of the old speed at 50,000 variables.

Program and rows: `tools/lean-blocks/`.

On a third machine (Xeon at 2.10 GHz, family 6, model 207), where a gather and
eight plain loads cost about the same, this change gains 1.36 to 1.49x with
AVX2 up to 8,000 variables and 1.28 to 1.37x above; with AVX-512 1.02 to 1.05x
at 500 variables, 1.12 to 1.23x from 750 to 3,000 and 1.04 to 1.08x above.

### The other integration methods

Trapezoid, RK4, BS3 and Strang spent over half of each step on the exact
x_s update, one call of `exp` per clause and stage (see "The exact memory update").
Measured on a third machine, an Intel Xeon at 2.10 GHz (family 6, model 207),
2026-12-29. Old is main at `1666471`, new is this change; both are linked into
one program and take turns from the same state. Each cell is the mean of two
rounds of the median gain, and in brackets the new time per step in
microseconds. The state after every turn was the same, bit for bit.

AVX-512:

| Variables | Trapezoid | RK4 | BS3 | Strang |
|---|---|---|---|---|
| 500 | 1.94x (22) | 1.93x (45) | 1.91x (35) | 2.28x (58) |
| 1,000 | 1.92x (39) | 1.94x (79) | 1.90x (64) | 1.92x (103) |
| 2,000 | 1.92x (80) | 1.92x (160) | 1.95x (125) | 1.92x (206) |
| 8,000 | 1.65x (485) | 1.62x (958) | 1.64x (791) | 2.00x (1,171) |
| 20,000 | 1.48x (1,430) | 1.55x (2,790) | 1.52x (2,247) | 1.64x (3,415) |
| 50,000 | 1.46x (3,782) | 1.48x (7,920) | 1.46x (6,620) | 1.64x (9,802) |

AVX2:

| Variables | Trapezoid | RK4 | BS3 | Strang |
|---|---|---|---|---|
| 500 | 1.67x (26) | 1.71x (53) | 1.72x (41) | 1.95x (68) |
| 1,000 | 1.65x (52) | 1.71x (102) | 1.71x (79) | 1.65x (132) |
| 2,000 | 1.65x (105) | 1.65x (210) | 1.62x (167) | 1.63x (267) |
| 8,000 | 1.54x (521) | 1.54x (1,036) | 1.62x (811) | 1.85x (1,288) |
| 20,000 | 1.42x (1,478) | 1.48x (2,939) | 1.50x (2,325) | 1.56x (3,631) |
| 50,000 | 1.42x (4,077) | 1.42x (8,508) | 1.47x (6,822) | 1.50x (10,596) |

Euler does not use the exact update; its steps are unchanged (0.96 to 1.05x,
and 1.0 to 1.14x at 500 variables with AVX-512).

* **Strang at 500 variables** is a special case: that run reaches a solution,
  after which dt grows and the old code spent its time in the slow path of
  `exp` for huge exponents.
* **Wider or mixed clauses** gained less, because their derivatives still took
  the general one-clause code (see the next section): 1.04 to 1.08x on a 5-SAT formula, 1.36 to 1.46x on
  3-SAT with 30% two-literal clauses.
* **The scalar kernel** (no AVX2) gains nothing: 0.97 to 1.03x.
* **Whole runs** (`-s 1 --max-steps 6000 --no-restart`, five files from 500 to
  2,000 variables, AVX-512, CPU time, best of five): a median of 1.8x over the
  20 pairs of file and method, from 1.65 to 1.88x but for two (1.26 and
  1.56x). Same steps, output and diagnostics in all 125 pairs of runs, Euler
  included.
* **The released binary** links musl, whose rounding needs separate multiplies
  and adds. There the vector `exp` takes about 1.7 ns per clause with AVX-512
  and 2.1 with AVX2, against 1.5 and 1.9 with glibc and 4.8 one at a time. Its
  whole steps were not timed.

Program and rows: `tools/exact-memory/`.

### Clauses of other widths

Same machine as in the last section (Xeon at 2.10 GHz, family 6, model 207)
and same method, 2026-12-29. Old is main at `e39532a`, new is this change, 21
turns each, two rounds. Each cell is the mean of the two rounds' median gains,
and in brackets the new time per step in microseconds. All runs ended in the
same state, bit for bit. The machine was noisy: the two rounds of one cell
differ by 2.1% (median) and 66% at worst.

AVX-512:

| Formula, variables, clauses | Euler | Trapezoid | RK4 | BS3 | Strang |
|---|---|---|---|---|---|
| 4-SAT, 2,000, 18,000 | 6.48x (143) | 5.36x (348) | 5.62x (633) | 5.27x (437) | 5.51x (759) |
| 5-SAT, 400, 7,200 | 6.31x (54) | 5.62x (126) | 5.57x (251) | 5.05x (216) | 5.58x (326) |
| 5-SAT, 5,000, 90,000 | 5.67x (1,008) | 5.05x (1,957) | 5.13x (3,882) | 4.88x (3,200) | 5.51x (4,685) |
| 7-SAT, 150, 10,500 | 5.91x (115) | 5.55x (248) | 5.31x (513) | 5.01x (476) | 5.38x (663) |
| 2 and 3 literals (30% pairs), 1,500, 3,310 | 3.21x (21) | 2.78x (49) | 2.62x (84) | 2.57x (68) | 2.62x (107) |
| 2 and 3 literals (60% pairs), 1,500, 3,310 | 5.78x (15) | 4.46x (38) | 3.97x (75) | 4.21x (60) | 4.21x (94) |
| 2, 3 and 4 literals, 20,000, 60,000 | 4.40x (498) | 3.81x (1,229) | 3.73x (2,573) | 3.42x (2,107) | 3.86x (3,168) |
| graph coloring (90% pairs), 1,500, 5,150 | 4.25x (24) | 3.62x (56) | 3.47x (117) | 3.65x (88) | 3.48x (145) |
| 2 to 7 literals in groups, 1,200, 6,000 | 3.99x (40) | 3.59x (118) | 3.52x (228) | 3.41x (148) | 3.66x (225) |
| 3-SAT, 500, 2,150 | 1.01x | 1.04x | 1.00x | 1.00x | 1.04x |
| 3-SAT, 2,000, 8,600 | 1.00x | 1.00x | 1.01x | 0.98x | 1.02x |
| 3-SAT, 8,000, 34,400 | 1.00x | 0.99x | 0.99x | 1.00x | 0.98x |
| 3-SAT, 50,000, 215,000 | 0.99x | 0.96x | 1.00x | 1.04x | 0.99x |

AVX2:

| Formula, variables, clauses | Euler | Trapezoid | RK4 | BS3 | Strang |
|---|---|---|---|---|---|
| 4-SAT, 2,000, 18,000 | 3.95x (173) | 3.65x (401) | 3.55x (827) | 3.42x (661) | 3.69x (1,016) |
| 5-SAT, 400, 7,200 | 3.25x (113) | 3.02x (245) | 3.36x (423) | 3.34x (320) | 3.31x (545) |
| 5-SAT, 5,000, 90,000 | 3.23x (1,745) | 3.33x (2,865) | 3.48x (5,476) | 3.35x (4,385) | 3.50x (7,137) |
| 7-SAT, 150, 10,500 | 3.56x (188) | 3.38x (409) | 3.27x (833) | 3.19x (641) | 3.38x (1,047) |
| 2 and 3 literals (30% pairs), 1,500, 3,310 | 1.33x (26) | 1.33x (62) | 1.31x (126) | 1.31x (99) | 1.42x (158) |
| 2 and 3 literals (60% pairs), 1,500, 3,310 | 2.98x (26) | 2.46x (64) | 2.31x (127) | 2.10x (115) | 2.38x (157) |
| 2, 3 and 4 literals, 20,000, 60,000 | 2.99x (706) | 2.64x (1,756) | 2.54x (3,629) | 2.63x (2,805) | 2.69x (4,407) |
| graph coloring (90% pairs), 1,500, 5,150 | 1.63x (64) | 1.64x (124) | 1.50x (300) | 1.58x (231) | 1.52x (377) |
| 2 to 7 literals in groups, 1,200, 6,000 | 2.15x (62) | 2.02x (140) | 1.67x (329) | 1.90x (212) | 1.73x (405) |
| 3-SAT, 500, 2,150 | 0.99x | 1.00x | 0.99x | 0.99x | 1.00x |
| 3-SAT, 2,000, 8,600 | 1.01x | 1.02x | 0.99x | 0.99x | 0.99x |
| 3-SAT, 8,000, 34,400 | 0.99x | 1.01x | 1.00x | 1.01x | 0.99x |
| 3-SAT, 50,000, 215,000 | 1.00x | 1.03x | 1.00x | 1.04x | 1.02x |

* **AVX2 gains less on pairs and triples** (1.3 to 1.7x on the 30% mixture and
  on graph coloring): the sums of four short clauses are a larger part there.
* **3-SAT without preprocessing** (the last four rows) does not change.
* **Whole runs on the competition's 3-SAT files** do gain, because
  preprocessing leaves clauses of other widths in them: five files of
  `benchmarks/submission/`, 500 to 2,000 variables, default settings,
  `--no-restart --max-steps 20000`, AVX-512, CPU time, 15 pairs each: 1.10 to 1.17x
  (medians by file). All 75 pairs gave the same output, steps and final numbers.
* **Whole runs on wide and mixed formulas**: 126 of 126 pairs the same (seven
  formulas, five methods and `--preset wide`, three pairs each). 4-, 5- and
  7-SAT run 3.2 to 5.9x faster, except one run of 0.02 s where start-up counts
  (2.4x); mixed formulas 1.3 to 4.4x, the least on runs of 0.02 s. Two medians on plain 3-SAT showed a slowdown (0.73 and 0.85x, from three pairs);
  31 more pairs of each gave 1.10x and 1.01x, so those were noise.
* **Not timed:** a machine with slow gathers, an AMD machine, the
  competition's machine, and the released (musl) binary.

Program and rows: `tools/padded-blocks/`.

### NEON

Machine: an ARM Neoverse N2 (GitHub's standard ARM runner, 4 virtual CPUs),
2026-12-29. The `scalar` and `neon` kernels of one binary run whole solves in
turn, 11 turns, without preprocessing; `scalar` is what ARM ran before. Each
cell is the median of scalar/neon CPU time, and in brackets the time per step
with NEON in microseconds. The quartiles are within 0.02 of the median up to
8,000 variables, and within 0.08 at 50,000.

| Formula, variables | Euler | Trapezoid | RK4 | BS3 | Strang |
|---|---|---|---|---|---|
| 3-SAT, 500 | 1.58x (18) | 1.61x (49) | 1.60x (100) | 1.60x (76) | 1.66x (123) |
| 3-SAT, 2,000 | 1.58x (73) | 1.61x (199) | 1.60x (407) | 1.60x (309) | 1.66x (501) |
| 3-SAT, 8,000 | 1.44x (344) | 1.50x (900) | 1.49x (1,826) | 1.49x (1,432) | 1.55x (2,260) |
| 3-SAT, 50,000 | 1.12x (4,176) | 1.21x (9,778) | 1.22x (20,203) | 1.20x (17,091) | 1.21x (25,607) |
| 5-SAT, 400 | 2.15x (120) | 2.09x (284) | 2.07x (574) | 2.07x (434) | 2.07x (732) |
| 7-SAT, 150 | 2.02x (237) | 1.98x (539) | 1.96x (1,083) | 1.96x (829) | 1.95x (1,395) |
| 2 to 4 literals, 2,000 | 1.39x (81) | 1.44x (198) | 1.42x (404) | 1.43x (307) | 1.44x (508) |

* All 385 pairs of runs gave the same output, steps and final numbers.
* At 50,000 variables the time goes into waiting for memory, which a wider
  instruction does not shorten.
* **Not timed on a Raspberry Pi 5 or a Mac.** The Pi 5's Cortex-A76 is an older
  and smaller core, so its gain can differ. To measure it there:
  `python3 tools/neon/compare_kernels.py target/release/spinsat scalar neon`.

Program and rows: `tools/neon/`.

The comparisons with the fast kernel below were made before free blocks, plain
loads and lean blocks. Its lead over the default kernel is much smaller now.
On the Ice Lake machine it is about level at 500 variables, up to 1.2 times
ahead at 1,000 to 2,000 and about 1.4 times at 8,000, with either instruction
set. The two kernels did not take turns there, so those are rough.

## What is not done

* **A NEON version of the fast kernel.**
* **A fast kernel for the other methods, for `--ser`, for
  `--activity-threshold` and for the sparse engine.** The fast kernel below
  covers plain Euler only.

## The fast kernel (`--fast-kernel`, off by default)

Everything above keeps the bits of v0.5.15. The fast kernel (`src/fast.rs`)
does not. It takes the same Euler step with the same formulas, and gives up
the exact rounding for speed:

* **32-bit floats** instead of 64-bit, so one AVX-512 register holds sixteen
  clauses instead of eight values.
* **Clauses regrouped into blocks of sixteen that share no variable.** Then
  one instruction reads sixteen voltages and one adds sixteen terms into
  `dv`, with no two terms of a block landing on the same variable. Clauses of
  one to three literals go into one kind of block, clauses of four to six
  literals (preprocessing's variable elimination makes them) into another.
  Wider clauses, and clauses that name a variable twice, are done one at a
  time.
* **Sums into `dv` in block order**, not in clause order.
* **The state update in the same pass** as the search for the largest
  derivative, and the count of unsatisfied clauses taken from the compare
  masks of the step itself.

So the trajectory of a run differs from the default kernel's from the first
steps on: same formula, same seed, another step count. Nothing recorded with
the default kernel (the paper's step counts, the benchmark database) can be
compared step for step with a run under this switch. That is why it is off
unless asked for, and why `tests/fast_kernel.rs` checks that it is off.

What it keeps:

* **The same bits on every machine.** There is no fused multiply-add, and
  the three versions of the step perform the same operations in the same
  order: AVX-512 (a block of sixteen clauses at once), AVX2 (a block as two
  halves of eight, which is safe because a block's clauses share no
  variable; AVX2 has no scatter instruction, so the sums are written back
  one by one) and portable code for everything else. A test runs the
  portable code against each of the other two for 3,000 steps and compares
  every bit; five errors planted in the AVX2 code were each caught by it.
  The portable code is slower than the default kernel, so the switch is
  only worth setting on a machine with AVX2 or AVX-512.
* **The equations.** One step agrees with the default kernel to single
  precision (tested to a relative 1e-4 on five formulas, three parameter
  sets, seven states each). The `alpha_m` clock, restarts, the finisher and
  the solution check run unchanged: at each of them the 32-bit state is
  written back into the solver's 64-bit state.

It is used only for plain Euler (`-m euler`, the default), without `--ser`,
`--sparse-engine` or `--activity-threshold`. With any of those the solver
says so and runs the default kernel.

`--max-steps <n>` ends a run after `n` integration steps in total, over all
restarts, and prints `s UNKNOWN`. It exists so that two kernels can be
compared at the same amount of work on any machine.

### Measured speed

Same machine as above (Intel Xeon at 2.30 GHz, family 6, model 167, AVX-512,
4 virtual CPUs, one run at a time). Not the competition's machine.

Method: the 20 files of `benchmarks/submission/`, default settings, seed 1.
Each file is run to 20,000 steps and to 120,000 steps (`--max-steps`), and
the speed is the 100,000 steps between them over the CPU time between them,
so start-up and preprocessing cancel; twice per file. Files that are solved
before 120,000 steps use 2,000 and 12,000 steps instead, six times. Each
cell is the median over the runs of the four files of that size, lowest and
highest in brackets. "Portable" is the fast kernel's code for machines
without AVX2 or AVX-512 (when this table was measured there was no AVX2
version yet, and `SPINSAT_KERNEL=avx2` ran the portable code; now
`SPINSAT_KERNEL=scalar` does).

| Variables | Default kernel (avx512) | Fast kernel (avx512) | Fast kernel (portable) | Gain of the fast kernel, per file |
|-----------|-------------------------|----------------------|------------------------|-----------------------------------|
| 500 | 100,636 (92,302 to 123,341) | 171,952 (153,822 to 211,754) | 29,574 (28,534 to 32,128) | 1.8x (1.6 to 1.8) |
| 750 | 67,592 (43,280 to 73,617) | 134,767 (121,104 to 610,799) | 19,432 (16,910 to 20,613) | 2.0x (1.8 to 2.1) |
| 1,000 | 49,884 (47,742 to 51,451) | 99,290 (96,730 to 108,536) | 13,807 (11,750 to 13,908) | 2.0x (1.9 to 2.1) |
| 1,500 | 32,903 (32,179 to 35,116) | 66,409 (64,155 to 70,187) | 9,082 (8,927 to 9,323) | 2.0x (1.9 to 2.2) |
| 2,000 | 25,412 (24,473 to 26,158) | 50,647 (48,641 to 53,235) | 6,782 (6,607 to 6,896) | 2.0x (2.0 to 2.0) |

Over the 20 files the fast kernel takes 1.98 times as many steps per second
as the default kernel (median; 1.61 to 2.16). A single run lies within 1% of
its cell's median (median; within 4% for nine runs in ten). The 610,799 is
one 10,000-step measurement whose time difference was too small to trust;
it does not move a median.

The portable code reaches 0.27 times the default AVX-512 kernel's speed
(0.25 to 0.31), about what the default `scalar` kernel reaches. So without
AVX2 or AVX-512 the switch costs speed and should be left off.

#### With AVX2 only

Most desktop and laptop CPUs have AVX2 and no AVX-512. Measured on the same
machine by setting `SPINSAT_KERNEL=avx2`, which picks the AVX2 version of
both kernels; same method, 2026-12-28, the whole measurement done twice
(`tools/fast-kernel/speed_avx2_run1.jsonl` and `_run2.jsonl`). Steps per CPU
second, median over the four files of a size and both measurements:

| Variables | Default kernel (avx2) | Fast kernel (avx2) | Gain, per file | Fast kernel (avx512) | Fast kernel (portable) |
|-----------|-----------------------|--------------------|----------------|----------------------|------------------------|
| 500 | 68,956 | 155,112 | 2.3x (1.9 to 2.6) | 169,662 | 26,982 |
| 750 | 45,838 | 123,902 | 2.7x (2.6 to 2.8) | 133,354 | 19,416 |
| 1,000 | 33,984 | 92,048 | 2.7x (2.6 to 2.7) | 97,302 | 14,388 |
| 1,500 | 22,624 | 63,460 | 2.8x (2.7 to 3.0) | 67,794 | 9,581 |
| 2,000 | 16,793 | 49,067 | 2.9x (2.6 to 5.9) | 51,104 | 7,183 |

Over the 20 files the AVX2 fast kernel takes 2.7 times as many steps per
second as the default AVX2 kernel (median; 2.72 in the first measurement,
2.73 in the second). It reaches 0.94 of the AVX-512 fast kernel and 1.8
times the default AVX-512 kernel: the default kernel computes in 64-bit
numbers, four to a 256-bit register, and the fast one in 32-bit numbers,
eight to a register, with the blocks and the fused update on top.

Two cautions. The machine was noisier that day than for the table above:
half the runs lie within 1.1% of their file's median, but one in ten is more
than 15% off, and a few differences of two short runs came out absurd (the
5.9 is one such file). The medians agree between the two measurements; the
ranges should not be leaned on. And this is an Intel CPU that also has
AVX-512: the AVX2 code leaned on the gather instruction, which is slower on
some AMD CPUs (Zen 2 and Zen 3); it now reads with plain loads where those are
faster. It was not run on an AMD machine or on a
CPU without AVX-512.

The default kernel's speeds here are not the ones in the table further up
(49,884 against 47,767 at 1,000 variables): that table divides by the whole
run's CPU time, start-up included, and its 8-second limit cuts preprocessing
short (preprocessing may use a tenth of the limit), so the dynamics there
ran on a slightly different formula. To compare kernels, use `--max-steps`
and a long time limit, as here.

Per clause and step, whole step included: 2.3 ns with the fast kernel and
4.6 ns with the default kernel at 2,000 variables (8,549 clauses after
preprocessing, 50,647 and 25,412 steps per second).

### Limits

* A 32-bit float cannot add an increment smaller than about 6e-8 of its
  value. Long-term memory `x_l` may grow to 10,000 times the number of
  clauses; once a clause's `x_l` is above about 1.7e7, a small step's
  increment is lost for that clause. Runs long enough to get there were not
  tested.
* The solve-rate test below covers planted 3-SAT at 500 and 1,000 variables.
  Uniform formulas, wide clauses and competition instances were not tested.

### Do solve rates hold? Not shown by the test set for it; no sign that they drop

The question: with different rounding, does a run still need the same number
of steps, in distribution? The plan was written down before the kernel
existed, with the margins that would count as "the same". The plan, every
row and the scripts are in `tools/fast-kernel/`.

Formulas: planted 3-SAT from `scripts/gen_benchmarks.py` (ratio 4.3, p0 =
0.08), new seeds. Each formula was run with solver seeds 1, 2 and 3 under
both kernels, with the same cap on steps (`--max-steps`; the caps came from a
pilot of the default kernel alone, on other formulas). Two numbers per arm,
each with a 90% interval from 10,000 resamples of the formulas:

* D, the share solved by the fast kernel minus the share solved by the
  default kernel. Margin fixed in advance: the interval inside -0.10 to +0.10.
* R, the fast kernel's step count over the default kernel's, at the median
  run, or at the 25th percentile where fewer than 60% were solved. Margin: the
  interval inside 0.67 to 1.50.

| Arm | Pairs | Solved, default | Solved, fast | D (90%) | R (90%) | By the rule |
|-----|-------|-----------------|--------------|---------|---------|-------------|
| 500 variables, default settings, cap 250,000 | 300 | 69.3% | 67.0% | -0.023 (-0.067 to +0.020) | 0.76 (0.62 to 1.12) | undecided: R reaches below 0.67 |
| 1,000 variables, default settings, cap 1,000,000 | 300 | 40.0% | 47.0% | +0.070 (+0.020 to +0.120) | 0.95 (0.78 to 1.15) | undecided: D reaches above +0.10 |
| 1,000 variables, `--preset planted`, cap 250,000 | 150 | 58.0% | 57.3% | -0.007 (-0.060 to +0.047) | 0.89 (0.65 to 1.25) | undecided: R reaches below 0.67 |

**So the test did not show that solve rates hold.** Its rule needed the two
arms with default settings to pass, and neither did. No arm failed either:
every miss is on the side of the fast kernel doing better (fewer steps, or
more formulas solved), and every interval includes "no difference" or sits
next to it. All 428 models the fast kernel printed in these arms satisfy
their formula (as do the 137 of the repeat below).

Two things measured afterwards, to read those misses. Their rules were
written down before their runs, but after the table above was known:

* **A repeat at 1,000 variables on 100 other formulas** (300 pairs), because
  the first run there had the fast kernel solving more (47% against 40%).
  The repeat: 45.7% against 45.7%, D = 0.000 (-0.043 to +0.040), R = 1.12
  (0.79 to 1.42), inside both margins. The excess in the first run was
  chance. Over all 600 pairs at this size D = +0.035 (+0.003 to +0.067) and
  R = 1.00 (0.82 to 1.16).
* **A yardstick: the default kernel against itself with other seeds** (seeds
  11 to 13 against seeds 1 to 3, same formulas). At 500 variables this gave
  D = +0.017 (-0.027 to +0.060) and R = 0.82 (0.68 to 1.08): a change of
  seed alone moves R nearly to the edge of the margin. At 1,000
  variables it gave D = +0.080 (+0.030 to +0.130) and R = 0.87 (0.71 to
  1.12): by the same rule the default kernel is "undecided" against itself,
  with the same miss as the fast kernel's first run there. Seeds 1 to 3 of
  the default kernel happened to solve few of those 100 formulas (40%, where
  its other seeds solved 48% and the fast kernel 47%).

What this supports: on planted 3-SAT of 500 and 1,000 variables, the fast
kernel's step counts differ from the default kernel's about as much as
another seed's do, and nothing points to fewer solves. What it does not
support: a claim of equal solve rates with these margins (the intervals of R
are wider than the plan assumed, so 300 pairs could not settle it), or any
claim about other formula families, larger sizes, or longer runs.
