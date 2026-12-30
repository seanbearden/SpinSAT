#!/usr/bin/env python3
"""On which side of the Kesten-Stigum threshold does a planted 3-SAT family lie?

A family is given by the chance that the hidden solution makes 3, 2 or 1 literals of a clause true.
    bias   = mean of one literal (true +1, false -1); not zero: single literals point to the solution
    lam    = mean product of two literals of a clause
    kappa  = 6 * ratio * lam^2
With bias 0, kappa > 1 means that spectral methods and belief propagation can find an assignment that
correlates with the hidden one. For kappa < 1, low-degree estimators do no better than a constant.
Sources and limits: docs/planted-threshold.md.

    python3 scripts/planted_threshold.py --p0 0.08 --ratio 4.3
    python3 scripts/planted_threshold.py --q 0.618 --ratio 5.5
    python3 scripts/planted_threshold.py --p0 0.13 --kappa 0.9      # which ratio gives that kappa
"""

import argparse


def barthel(p0):
    """Barthel et al. (2002): one parameter, no bias of single literals."""
    if not 0 <= p0 <= 0.25:
        raise ValueError("p0 must lie between 0 and 1/4")
    return p0, (1 - 4 * p0) / 2, (1 + 2 * p0) / 2


def q_hidden(q):
    """Jia, Moore and Strain (2005): a pattern with t true literals has weight q^t."""
    if q <= 0:
        raise ValueError("q must be positive")
    w = (q**3, 3 * q**2, 3 * q)
    return tuple(x / sum(w) for x in w)


def measures(three, two, one):
    """(bias, lam) of a family, from the chances of 3, 2 and 1 true literals."""
    if min(three, two, one) < 0 or abs(three + two + one - 1) > 1e-9:
        raise ValueError("the three chances must be at least 0 and add up to 1")
    return three + (two - one) / 3, three - (two + one) / 3


def kappa(family, ratio):
    return 6 * ratio * measures(*family)[1] ** 2


def threshold(family):
    """The clause-to-variable ratio at which kappa is 1."""
    lam = measures(*family)[1]
    return float("inf") if lam == 0 else 1 / (6 * lam**2)


def side(family, ratio):
    if abs(measures(*family)[0]) > 5e-3:
        return "single literals are biased, so the threshold alone does not decide"
    k = kappa(family, ratio)
    return "above the threshold" if k > 1 else "below the threshold" if k < 1 else "at the threshold"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    what = p.add_mutually_exclusive_group(required=True)
    what.add_argument("--p0", type=float, help="Barthel et al.'s parameter")
    what.add_argument("--q", type=float, help="q of a q-hidden family")
    what.add_argument("--true", type=float, nargs=3, metavar=("P3", "P2", "P1"),
                      help="chances of 3, 2 and 1 true literals")
    where = p.add_mutually_exclusive_group(required=True)
    where.add_argument("--ratio", type=float, help="clauses per variable")
    where.add_argument("--kappa", type=float, help="print the ratio that gives this kappa")
    a = p.parse_args()
    try:
        family = barthel(a.p0) if a.p0 is not None else q_hidden(a.q) if a.q is not None else tuple(a.true)
        bias, lam = measures(*family)
    except ValueError as e:
        p.error(str(e))
    ratio = a.ratio if a.ratio is not None else a.kappa * threshold(family)
    print(f"bias {bias:+.4f}  lam {lam:+.4f}  threshold at ratio {threshold(family):.3f}")
    print(f"ratio {ratio:.3f}: kappa {kappa(family, ratio):.3f}, {side(family, ratio)}")


if __name__ == "__main__":
    main()
