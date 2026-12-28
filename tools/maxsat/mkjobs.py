"""Write test.jobs: every test file x {spinsat0, spinsat1, nuwls, cpsat} at 20 s, RC2 on sets A and D.
usage: mkjobs.py <S1 extra args...>"""
import glob, json, os, random, sys
s1 = sys.argv[1:]
HERE = os.path.dirname(os.path.abspath(__file__))
man = json.load(open(os.path.join(HERE, "manifest_gbd.json")))
files = ([os.path.join(HERE, "files", m["file"]) for m in man if m["role"] == "test"]
         + sorted(glob.glob(os.path.join(HERE, "files/C-*.wcnf"))) + sorted(glob.glob(os.path.join(HERE, "files/D-*.wcnf"))))
assert len(files) == 67, len(files)
jobs = []
for f in files:
    jobs.append(["spinsat0", f, "20", "test.jsonl"])
    jobs.append(["spinsat1", f, "20", "test.jsonl"] + s1)
    jobs.append(["nuwls", f, "20", "test.jsonl"])
    jobs.append(["cpsat", f, "20", "test.jsonl"])
    name = f.split("/")[-1]
    if name[0] in "AD":
        jobs.append(["rc2", f, "20", "test.jsonl"])
random.Random(1).shuffle(jobs)
open("test.jobs", "w").write("".join(" ".join(j) + "\n" for j in jobs))
print(len(jobs), "jobs,", sum(float(j[2]) for j in jobs) / 3 / 60, "minutes at most")
