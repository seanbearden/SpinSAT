"""Draw the MaxSAT Evaluation test and practice files from the benchmark database and
write them in old-format WCNF (which NuWLS reads). Draw rule: PLAN.md."""
import json
import lzma
import os
import random
import sqlite3
import subprocess

from gen import write_wcnf

HERE = os.path.dirname(os.path.abspath(__file__))
meta = sqlite3.connect(os.path.join(HERE, "gbd/wcnf_meta.db"))
base = sqlite3.connect(os.path.join(HERE, "gbd/wcnf_base.db"))
local = sqlite3.connect(os.path.join(HERE, "gbd/wcnf_local.db"))


def hashes(track, family=None, max_clauses=None):
    q = "select f.hash from features f join track t on t.hash=f.hash where t.value=?"
    args = [track]
    if family:
        q += " and f.family=?"
        args.append(family)
    out = sorted(r[0] for r in meta.execute(q, args))
    if max_clauses:
        keep = []
        for h in out:
            r = base.execute("select h_clauses, s_clauses from features where hash=?", (h,)).fetchone()
            if r and r[0].isdigit() and r[1].isdigit() and int(r[0]) + int(r[1]) <= max_clauses:
                keep.append(h)
        out = keep
    return out


def parse(text):
    """Either WCNF format -> (nvars, [(weight or None for hard, lits)])."""
    clauses, nvars, top, old = [], 0, None, False
    for line in text.splitlines():
        line = line.strip()
        if not line or line[0] == "c":
            continue
        tok = line.split()
        if tok[0] == "p":
            old = True
            top = int(tok[4]) if len(tok) > 4 else None
            continue
        if tok[0] == "h":
            w = None
        else:
            w = int(tok[0])
            if old and top is not None and w >= top:
                w = None
        lits = [int(x) for x in tok[1:] if x != "0"]
        for l in lits:
            nvars = max(nvars, abs(l))
        clauses.append((w, lits))
    return nvars, clauses


def fetch(h, out):
    raw = os.path.join(HERE, "raw", h + ".xz")
    os.makedirs(os.path.dirname(raw), exist_ok=True)
    for attempt in range(4):
        if os.path.exists(raw) and open(raw, "rb").read(6) == b"\xfd7zXZ\x00":
            break
        subprocess.run(["curl", "-s", "-m", "300", "-o", raw,
                        f"https://benchmark-database.de/file/{h}?context=wcnf"], check=True)
    if open(raw, "rb").read(6) != b"\xfd7zXZ\x00":
        return None  # the database lists the hash but does not serve the file
    nvars, clauses = parse(lzma.open(raw, "rt").read())
    soft_sum = sum(w for w, _ in clauses if w is not None)
    top = soft_sum + 1
    with open(out, "w") as f:
        f.write(f"p wcnf {nvars} {len(clauses)} {top}\n")
        for w, lits in clauses:
            f.write(f"{top if w is None else w} {' '.join(map(str, lits))} 0\n")
    return nvars, len(clauses), sum(1 for w, _ in clauses if w is None)


rng = random.Random(20261228)
groups = [
    ("A-random", hashes("maxsat-random-2016"), 16, 2),
    ("A-maxcut", hashes("maxsat-crafted-2016", "maxcut"), 8, 1),
    ("A-setcover", hashes("incomplete-unweighted-2022", "set-covering"), 6, 1),
    ("B-anytime24", hashes("anytime-unweighted-2024", max_clauses=1_000_000), 16, 2),
]
manifest = []
for name, pool, n_test, n_practice in groups:
    rng.shuffle(pool)
    idx = 0
    for h in pool:
        if idx >= n_test + n_practice:
            break
        role = "test" if idx < n_test else "practice"
        fn = local.execute("select value from filename where hash=?", (h,)).fetchone()
        out = os.path.join(HERE, "files", f"{name}-{h[:8]}.wcnf")
        os.makedirs(os.path.dirname(out), exist_ok=True)
        got = fetch(h, out)
        if got is None:
            print(name, "NOT SERVED, skipped", h, flush=True)
            continue
        nv, nc, nh = got
        idx += 1
        manifest.append(dict(set=name, role=role, hash=h, name=fn[0] if fn else "", file=out,
                             vars=nv, clauses=nc, hard=nh, pool=len(pool)))
        print(name, role, h[:8], fn[0] if fn else "", nv, nc, nh, flush=True)
json.dump(manifest, open(os.path.join(HERE, "manifest_gbd.json"), "w"), indent=1)
