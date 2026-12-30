#!/usr/bin/env python3
"""Run from scripts/: python3 -m unittest test_planted_threshold"""

import itertools
import math
import os
import random
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import planted_threshold as pt
from gen_benchmarks import gen_planted_3sat


class Threshold(unittest.TestCase):
    def test_barthel_has_no_bias_and_the_published_threshold(self):
        for p0 in (0, 0.03, 0.08, 0.12, 0.16, 0.24):
            bias, lam = pt.measures(*pt.barthel(p0))
            self.assertAlmostEqual(bias, 0)
            self.assertAlmostEqual(lam, (4 * p0 - 1) / 3)
            self.assertAlmostEqual(pt.threshold(pt.barthel(p0)), 3 / (2 * (1 - 4 * p0) ** 2))

    def test_xor_carries_no_pair_signal(self):
        self.assertEqual(pt.threshold(pt.barthel(0.25)), math.inf)

    def test_unbiased_q_hidden_is_barthels_tricritical_family(self):
        three, two, one = pt.q_hidden((math.sqrt(5) - 1) / 2)
        self.assertAlmostEqual(pt.measures(three, two, one)[0], 0)
        self.assertAlmostEqual(three, (7 - 3 * math.sqrt(5)) / 4)

    def test_families_we_benchmark(self):
        for p0, ratio, k in ((0.08, 4.3, 1.33), (0.08, 5.0, 1.54), (0.12, 4.3, 0.78), (0.16, 5.0, 0.43)):
            self.assertAlmostEqual(pt.kappa(pt.barthel(p0), ratio), k, places=2)

    def test_the_generator_makes_the_family_it_names(self):
        n, m, clauses = gen_planted_3sat(3000, 20, 0.08, 7)
        # The generator draws the hidden solution first, so the same seed gives it back.
        rng = random.Random(7)
        hidden = [rng.random() < 0.5 for _ in range(n)]
        t = [[1 if hidden[abs(x) - 1] == (x > 0) else -1 for x in c] for c in clauses]
        pairs = [a * b for c in t for a, b in itertools.combinations(c, 2)]
        bias, lam = pt.measures(*pt.barthel(0.08))
        self.assertAlmostEqual(sum(map(sum, t)) / (3 * m), bias, delta=0.01)
        self.assertAlmostEqual(sum(pairs) / len(pairs), lam, delta=0.01)

    def test_a_biased_family_is_not_judged_by_the_threshold(self):
        self.assertIn("biased", pt.side(pt.q_hidden(1), 4.3))

    def test_bad_input(self):
        for bad in (lambda: pt.barthel(0.3), lambda: pt.q_hidden(0), lambda: pt.measures(0.5, 0.5, 0.5)):
            self.assertRaises(ValueError, bad)


if __name__ == "__main__":
    unittest.main()
