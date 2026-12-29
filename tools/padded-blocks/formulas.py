"""Satisfiable random formulas with clauses of given widths: python3 formulas.py <directory>"""

import random
import sys
from pathlib import Path

rng = random.Random(5)
hidden = [0] + [rng.choice((1, -1)) for _ in range(20001)]


def write(name: str, variables: int, widths: list[int], clauses: int) -> None:
    """Random clauses that the hidden assignment satisfies."""
    lines: list[str] = []
    while len(lines) < clauses:
        chosen = rng.sample(range(1, variables + 1), rng.choice(widths))
        clause = [v * rng.choice((1, -1)) for v in chosen]
        if any((lit > 0) == (hidden[abs(lit)] > 0) for lit in clause):
            lines.append(" ".join(map(str, clause)) + " 0")
    text = f"p cnf {variables} {clauses}\n" + "\n".join(lines) + "\n"
    (Path(sys.argv[1]) / name).write_text(text)


write("k5-n5000-r18.cnf", 5000, [5], 90000)
write("mixed-n20000.cnf", 20000, [2, 2, 3, 3, 3, 4], 60000)
write("k4-n2000-r9.cnf", 2000, [4], 18000)
