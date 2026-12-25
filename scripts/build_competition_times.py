#!/usr/bin/env python3
"""Work out the best official time per puzzle for the SAT 2017/2018 random tracks.

Reads the per-solver results the competitions published and writes
docs/dashboard-data/random_track_best.csv, which the dashboard build loads.
Only runs the organizers marked SAT-VERIFIED count. 2017 published CPU time and
2018 published wall-clock time; both had a 5000 s limit.

Sources:
    https://satcompetition.github.io/2017/results/random.csv
    https://satcompetition.github.io/2018/results/random.csv

Usage:
    python3 scripts/build_competition_times.py benchmarks.db 2017.csv 2018.csv
"""

from __future__ import annotations

import argparse
import csv
import re
import sqlite3
from contextlib import closing
from pathlib import Path

OUTPUT = Path(__file__).parent.parent / "docs" / "dashboard-data" / "random_track_best.csv"
TIME_COLUMNS = {2017: "cpu time", 2018: "wallclock time"}


def stem(name: str) -> str:
    """`RandomSat/x.cnf.bz2` -> `x`."""
    return re.sub(r"(\.cnf|\.bz2|\.xz|\.gz)+$", "", name.rsplit("/", 1)[-1]).lower()


def track_hashes(conn: sqlite3.Connection, year: int) -> dict[str, str]:
    """Map puzzle name to GBD hash within one year's random track.

    Names repeat across years for different files, so the year matters.
    """
    found: dict[str, str] = {}
    for gbd_hash, name in conn.execute(
        "SELECT f.hash, f.value FROM instance_files f JOIN instance_tracks t USING (hash)"
        " WHERE t.value = ?",
        (f"random_{year}",),
    ):
        if found.setdefault(stem(name), gbd_hash) != gbd_hash:
            raise ValueError(f"{name} names two files in random_{year}")
    return found


def best_times(path: Path, year: int, hashes: dict[str, str]) -> list[tuple[str, str, str, str, float]]:
    best: dict[str, tuple[float, str]] = {}
    unknown = set()
    with path.open(newline="") as handle:
        for row in csv.DictReader(handle):
            name = stem(row["benchmark"])
            if name not in hashes:
                unknown.add(name)
            elif row["result"] == "SAT-VERIFIED":
                entry = (float(row[TIME_COLUMNS[year]]), row["solver"])
                best[name] = min(best.get(name, entry), entry)
    print(f"{year}: {len(best)} puzzles solved, {len(unknown)} not in the instance database")
    return [
        (hashes[name], name, f"random_{year}", solver, time_s)
        for name, (time_s, solver) in sorted(best.items())
    ]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("database", type=Path)
    parser.add_argument("csv_2017", type=Path)
    parser.add_argument("csv_2018", type=Path)
    args = parser.parse_args()
    with closing(sqlite3.connect(args.database)) as conn:
        rows = [
            row
            for year, path in ((2017, args.csv_2017), (2018, args.csv_2018))
            for row in best_times(path, year, track_hashes(conn, year))
        ]
    OUTPUT.parent.mkdir(exist_ok=True)
    with OUTPUT.open("w", newline="") as handle:
        writer = csv.writer(handle, lineterminator="\n")
        writer.writerow(("instance_hash", "benchmark", "competition", "best_solver", "best_time_s"))
        writer.writerows(rows)


if __name__ == "__main__":
    main()
