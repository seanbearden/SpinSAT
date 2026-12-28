"""Write the formulas timed here that are not in benchmarks/submission/.

python3 gen.py <empty folder>
"""
import random
import sys


def write(folder, name, n, clauses):
    with open(f"{folder}/{name}.cnf", "w") as f:
        f.write(f"p cnf {n} {len(clauses)}\n")
        for c in clauses:
            f.write(" ".join(map(str, c)) + " 0\n")


def main(folder):
    # Uniform random 3-SAT, ratio 4.3.
    for n, seeds in [(300, (21,)), (300000, (21,))] + [(n, (21, 22)) for n in (3000, 5000, 8000, 20000, 50000)]:
        for seed in seeds:
            # The five middle sizes share one stream per seed, in this order.
            if n in (300, 300000):
                rng = random.Random(seed)
            elif n == 3000:
                rng = streams[seed] = random.Random(seed)
            else:
                rng = streams[seed]
            clauses = [
                [v if rng.random() < 0.5 else -v for v in rng.sample(range(1, n + 1), 3)]
                for _ in range(int(n * 4.3))
            ]
            write(folder, f"uniform-n{n}-s{seed}", n, clauses)

    # Planted 3-SAT, ratio 4.3, around the size where the cutoff falls.
    for n in (500, 550, 600, 650, 700, 750, 800, 900, 1000):
        for seed in (31, 32, 33):
            rng = random.Random(1000 * seed + n)
            hidden = [0] + [rng.choice((1, -1)) for _ in range(n)]
            clauses = []
            while len(clauses) < int(4.3 * n):
                c = [v * rng.choice((1, -1)) for v in rng.sample(range(1, n + 1), 3)]
                if any(lit * hidden[abs(lit)] > 0 for lit in c):
                    clauses.append(c)
            write(folder, f"fresh-n{n}-s{seed}", n, clauses)

    # Neighboring clauses share variables: sorted by smallest variable (s-), or
    # each clause drawn from a window of `win` variables that moves along (l-).
    rng = random.Random(5)
    for n in (300, 1000, 2000):
        m = int(4.3 * n)
        clauses = [[v if rng.random() < 0.5 else -v for v in rng.sample(range(1, n + 1), 3)] for _ in range(m)]
        write(folder, f"s-n{n}", n, sorted(clauses, key=lambda c: min(map(abs, c))))
        for win in (30, 60, 120):
            clauses = []
            for i in range(m):
                b = int(i / (4.3 * n) * (n - win))
                clauses.append([v if rng.random() < 0.5 else -v for v in rng.sample(range(b + 1, b + win + 1), 3)])
            write(folder, f"l{win}-n{n}", n, clauses)


streams = {}
if __name__ == "__main__":
    main(sys.argv[1])
