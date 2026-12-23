"""Solve ITC-2007 track 3 (curriculum-based course timetabling) instances.

    cargo build --release
    python bench/itc_bench.py [--time 60] [--seeds 3] [--markdown FILE]

The instances are real data from the University of Udine. They are downloaded
from the OptaPlanner repository (Apache licence 2.0) into bench/data and are
not part of this repository. The validator below is written from the problem
description (Di Gaspero, McCollum, Schaerf 2007) and shares nothing with the
Rust code; the cost it computes must equal the cost huvaari reports.
"""
import argparse, collections, os, statistics, subprocess, sys, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HUVAARI = os.path.join(ROOT, "target", "release", "huvaari")
DATA = os.path.join(ROOT, "bench", "data")
URL = ("https://raw.githubusercontent.com/apache/incubator-kie-optaplanner/main/"
       "optaplanner-examples/data/curriculumcourse/import/{}.ctt")
# Average costs of the competition winner (T. Mueller), as reprinted by Geiger
# (arXiv 0809.0757), again only where the figure could be confirmed.
WINNER = {"comp01": 5.0, "comp02": 61.3, "comp03": 94.8, "comp04": 42.8, "comp13": 73.9, "comp14": 61.8}
# Best known costs as listed by Hao and Benlic (EJOR 2011) for the instances
# where the figure could be confirmed; later work may have improved them.
BEST_2011 = {"comp01": 5, "comp02": 24, "comp03": 66, "comp05": 291}


def fetch(name):
    path = os.path.join(DATA, name + ".ctt")
    if not os.path.exists(path):
        os.makedirs(DATA, exist_ok=True)
        with urllib.request.urlopen(URL.format(name), timeout=60) as r:
            body = r.read()
        with open(path, "wb") as f:
            f.write(body)
    return path


def read(path):
    parts, cur = collections.defaultdict(list), "head"
    for line in open(path):
        w = line.split()
        if not w or w == ["END."]:
            continue
        if len(w) == 1 and w[0].endswith(":"):
            cur = w[0][:-1]
        else:
            parts[cur].append(w)
    return parts


def validate(inst, solution):
    """Returns (hard violations, cost)."""
    head = {k.rstrip(":"): v for k, v in inst["head"]}
    course = {c[0]: (c[1], int(c[2]), int(c[3]), int(c[4])) for c in inst["COURSES"]}
    cap = {r[0]: int(r[1]) for r in inst["ROOMS"]}
    curricula = [set(q[2:]) for q in inst["CURRICULA"]]
    off = {(c, int(d), int(p)) for c, d, p in inst["UNAVAILABILITY_CONSTRAINTS"]}
    days, periods = int(head["Days"]), int(head["Periods_per_day"])
    rows = [(c, r, int(d), int(p)) for c, r, d, p in (l.split() for l in solution.split("\n") if l)]
    hard = cost = 0
    by_course, at = collections.defaultdict(list), collections.defaultdict(list)
    for c, r, d, p in rows:
        by_course[c].append((r, d, p))
        at[d, p].append((c, r))
        hard += (c, d, p) in off or not (0 <= d < days and 0 <= p < periods) or r not in cap
        cost += max(0, course[c][3] - cap[r])
    for c, (_, lectures, min_days, _) in course.items():
        own = by_course[c]
        hard += abs(lectures - len(own)) + len(own) - len({(d, p) for _, d, p in own})
        cost += 5 * max(0, min_days - len({d for _, d, _ in own}))
        cost += len({r for r, _, _ in own}) - 1
    for here in at.values():
        hard += len(here) - len({r for _, r in here})
        for i, (a, _) in enumerate(here):
            for b, _ in here[:i]:
                hard += course[a][0] == course[b][0] or any(a in q and b in q for q in curricula)
    for q in curricula:
        busy = {(d, p) for c in q for _, d, p in by_course[c]}
        cost += 2 * sum((d, p - 1) not in busy and (d, p + 1) not in busy for d, p in busy)
    return hard, cost


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--time", type=float, default=60)
    ap.add_argument("--seeds", type=int, default=3)
    ap.add_argument("--instances", default="01,02,03,04,05,06,07,08,09,10,11,12,13,14")
    ap.add_argument("--markdown")
    a = ap.parse_args()
    rows = []
    for n in a.instances.split(","):
        name = "comp" + n
        path = fetch(name)
        inst, costs = read(path), []
        for seed in range(1, a.seeds + 1):
            out = os.path.join(DATA, f"{name}.{seed}.sol")
            r = subprocess.run([HUVAARI, "itc", path, "--time", str(a.time), "--seed", str(seed),
                                "--out", out, "--quiet"], capture_output=True, text=True)
            hard, cost = validate(inst, open(out).read())
            if hard or r.stdout.strip() != f"cost {cost}":
                sys.exit(f"{name}: {hard} violations, cost {cost}, program said {r.stdout!r}")
            costs.append(cost)
        rows.append((name, len(inst["COURSES"]), min(costs), statistics.median(costs), max(costs)))
        print(rows[-1], flush=True)
    text = "| instance | courses | best | median | worst | ITC-2007 winner, average | best known in 2011 |\n|---|---:|---:|---:|---:|---:|---:|\n"
    text += "".join(f"| {n} | {c} | {lo} | {mid:g} | {hi} | {WINNER.get(n, '')} | {BEST_2011.get(n, '')} |\n" for n, c, lo, mid, hi in rows)
    print("\n" + text)
    if a.markdown:
        open(a.markdown, "w").write(text)


if __name__ == "__main__":
    main()
