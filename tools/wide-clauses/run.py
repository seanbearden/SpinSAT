"""Run SpinSAT, Kissat and probSAT on 24 satisfiable puzzles with long clauses (docs/wide-clauses.md).

    KISSAT=... PROBSAT=... python3 tools/wide-clauses/run.py out.jsonl

Writes the puzzles to $PUZZLES (default ./wide-puzzles), then runs 3 seeds of every solver, 30 s each,
3 at a time on cores 0 to 2. Every solution is checked against the clauses.
"""

import itertools, json, random, subprocess, sys, time, threading, queue, os

H = os.environ.get("PUZZLES", "wide-puzzles")
os.makedirs(H, exist_ok=True)


def ap(n, k):
    return [
        [a + i * d for i in range(k)]
        for d in range(1, n)
        for a in range(1, n - (k - 1) * d + 1)
    ]


I = {}
for s, t, n in [
    (3, 7, 45),
    (3, 8, 57),
    (3, 9, 76),
    (3, 10, 96),
    (3, 11, 113),
    (4, 4, 34),
    (4, 5, 54),
    (4, 6, 72),
    (5, 5, 150),
    (5, 5, 177),
]:
    I[f"vdw_{s}_{t}_{n}"] = (n, [[-x for x in c] for c in ap(n, s)] + ap(n, t))
for k, n, r in [(5, 200, 18), (5, 200, 20), (7, 100, 72), (7, 100, 80)]:
    for j in (1, 2):
        R = random.Random(f"{k}{n}{r}{j}")
        I[f"rand_{k}_{n}_{r}_{j}"] = (
            n,
            [
                [v * R.choice((1, -1)) for v in R.sample(range(1, n + 1), k)]
                for _ in range(n * r)
            ],
        )
for k, n, r in [(5, 150, 9), (6, 120, 18), (7, 100, 38)]:
    for j in (1, 2):
        R = random.Random(f"nae{k}{n}{r}{j}")
        C = [R.sample(range(1, n + 1), k) for _ in range(n * r)]
        I[f"nae_{k}_{n}_{r}_{j}"] = (n, C + [[-x for x in c] for c in C])
for m, (n, C) in I.items():
    open(f"{H}/{m}.cnf", "w").write(
        f"p cnf {n} {len(C)}\n" + "".join(" ".join(map(str, c)) + " 0\n" for c in C)
    )


def run(sv, m, seed, core):
    n, C = I[m]
    f = f"{H}/{m}.cnf"
    S = os.environ.get("SPINSAT", "target/release/spinsat")
    spinsat = [S, "-t", "30", "-s", str(seed), f]
    cmd = {
        "default": spinsat,
        "wide": spinsat + ["--preset", "wide"],
        "equations": spinsat + ["--no-preprocess", "--rigidity", "paper", "-z", "1"],
        "default+fin": spinsat + ["--no-preprocess", "--finisher-k", "10"],
        "kissat": [
            os.environ.get("KISSAT", "kissat"),
            f"--seed={seed}",
            "--time=30",
            f,
        ],
        "probsat": [os.environ.get("PROBSAT", "probSAT"), "-a", f, str(seed)],
    }[sv]
    t = time.time()
    p = subprocess.run(
        ["timeout", "-s", "KILL", "32", "taskset", "-c", str(core)] + cmd,
        capture_output=True,
        text=True,
    )
    t = time.time() - t
    st = [l for l in p.stdout.splitlines() if l.startswith("s ")]
    T = {
        int(x)
        for l in p.stdout.splitlines()
        if l.startswith("v")
        for x in l[1:].split()
        if x != "0"
    }
    ok = None
    if st == ["s SATISFIABLE"]:
        ok = all(any(x in T for x in c) for c in C) and not any(-x in T for x in T)
    return dict(
        solver=sv,
        puzzle=m,
        seed=seed,
        status=st[0] if st else None,
        valid=ok,
        time=round(t, 3),
        rc=p.returncode,
    )


q = queue.Queue()
lk = threading.Lock()
out = open(sys.argv[1], "w")
J = [
    (s, m, d)
    for m in I
    for d in (1, 2, 3)
    for s in ("default", "wide", "equations", "default+fin", "kissat", "probsat")
]
random.Random(7).shuffle(J)
[q.put(j) for j in J]


def w(c):
    while 1:
        try:
            j = q.get_nowait()
        except queue.Empty:
            return
        r = run(*j, c)
        with lk:
            out.write(json.dumps(r) + "\n")
            out.flush()


T = [threading.Thread(target=w, args=(c,)) for c in (0, 1, 2)]
[x.start() for x in T]
[x.join() for x in T]
print("ALLDONE")
