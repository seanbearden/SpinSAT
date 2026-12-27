# Smallest time step (`--dt-min`), tested 2026-12-27

SpinSAT's Euler step is adaptive: `dt = clamp(1 / max|dv|, dt_min, dt_max)` with `dt_min = 2^-7`.
An outside run with its own fixed-step solver found that a step of 2^-4 fails on planted 3-SAT at
M/N = 7, p0 = 0.20, and that 2^-6 to 2^-8 rescues it. On those formulas SpinSAT's step does sit at
the 2^-7 floor, so `--dt-min` was added to test a lower floor.

Paired test, plan fixed before running, every model checked (Barthel planted 3-SAT, auto zeta 0.1,
default restarts, seed 42, 300 s, 24 formulas per size):

| N | default (2^-7) | `--dt-min 2^-9` | discordant | sign test |
|---|---|---|---|---|
| 500 | 21 | 23 | 2-0 | p = 0.5 |
| 700 | 8 | 8 | 3-3 | p = 1 |

No difference shown, so the default stays at 2^-7. Where both solved at N = 700, the lower floor
took a median 1.6x longer. The fixed-step failure does not carry over to SpinSAT: its adaptive step
already stays small enough.
