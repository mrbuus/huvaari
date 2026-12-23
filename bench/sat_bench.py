"""Compare `huvaari sat` with established solvers on generated families.

    pip install python-sat
    cargo build --release
    python bench/sat_bench.py [--timeout 30] [--markdown FILE]

Every formula is generated here from a fixed seed, so runs are repeatable.
All solvers run one at a time in a child process with the same time limit.
For the other solvers only loading the clauses and solving is timed, not the
start of Python or its reading of the file; for huvaari the whole process is
timed. Answers are compared between solvers.
"""
import argparse, itertools, math, os, random, subprocess, sys, tempfile, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HUVAARI = os.path.join(ROOT, "target", "release", "huvaari")
OTHERS = {"CaDiCaL 1.9.5": "cadical195", "Glucose 4.2": "glucose42", "MiniSat 2.2": "minisat22"}


class Cnf:
    def __init__(self):
        self.n, self.clauses = 0, []

    def var(self):
        self.n += 1
        return self.n

    def add(self, *lits):
        self.clauses.append(lits)

    def xor3(self, a, b, c):  # c = a xor b
        self.add(-a, -b, -c), self.add(a, b, -c), self.add(a, -b, c), self.add(-a, b, c)

    def and2(self, a, b):
        c = self.var()
        self.add(-a, -b, c), self.add(a, -c), self.add(b, -c)
        return c

    def xor2(self, a, b):
        c = self.var()
        self.xor3(a, b, c)
        return c

    def or2(self, a, b):
        return -self.and2(-a, -b)

    def full_adder(self, a, b, c):
        t = self.xor2(a, b)
        return self.xor2(t, c), self.or2(self.and2(a, b), self.and2(t, c))

    def write(self, path):
        with open(path, "w") as f:
            f.write(f"p cnf {self.n} {len(self.clauses)}\n")
            for c in self.clauses:
                f.write(" ".join(map(str, c)) + " 0\n")


def ksat(rng, n, ratio, k=3, planted=False):
    f = Cnf()
    f.n = n
    hidden = [rng.random() < 0.5 for _ in range(n)]
    while len(f.clauses) < round(n * ratio):
        c = [v if rng.random() < 0.5 else -v for v in rng.sample(range(1, n + 1), k)]
        if not planted or any((l > 0) == hidden[abs(l) - 1] for l in c):
            f.add(*c)
    return f


def pigeonhole(_, holes):
    f = Cnf()
    x = [[f.var() for _ in range(holes)] for _ in range(holes + 1)]
    for row in x:
        f.add(*row)
    for h in range(holes):
        for a, b in itertools.combinations(x, 2):
            f.add(-a[h], -b[h])
    return f


def parity(rng, n):
    """Two contradictory chains over the same variables in different orders."""
    f = Cnf()
    xs = [f.var() for _ in range(n)]
    ends = []
    for _ in range(2):
        rng.shuffle(xs)
        t = xs[0]
        for x in xs[1:]:
            t = f.xor2(t, x)
        ends.append(t)
    f.add(ends[0]), f.add(-ends[1])
    return f


def quasigroup(rng, n, holes):
    """Complete a Latin square with `holes` erased cells (satisfiable)."""
    f = Cnf()
    x = [[[f.var() for _ in range(n)] for _ in range(n)] for _ in range(n)]
    perms = [rng.sample(range(n), n) for _ in range(3)]
    for a, b in itertools.product(range(n), repeat=2):
        for line in (x[a][b], [x[a][c][b] for c in range(n)], [x[c][a][b] for c in range(n)]):
            f.add(*line)
            for p, q in itertools.combinations(line, 2):
                f.add(-p, -q)
    cells = list(itertools.product(range(n), repeat=2))
    for a, b in rng.sample(cells, n * n - holes):
        f.add(x[a][b][perms[2][(perms[0][a] + perms[1][b]) % n]])
    return f


def colouring(rng, n, degree, k):
    f = Cnf()
    x = [[f.var() for _ in range(k)] for _ in range(n)]
    for v in x:
        f.add(*v)
    edges = set()
    while len(edges) < n * degree / 2:
        edges.add(tuple(sorted(rng.sample(range(n), 2))))
    for a, b in sorted(edges):
        for c in range(k):
            f.add(-x[a][c], -x[b][c])
    return f


def multiply(f, a, b, rows):
    """Array multiplier; `rows` fixes the order in which rows are added."""
    zero = f.var()
    f.add(-zero)
    acc = [zero] * (len(a) + len(b))
    for i in rows:
        carry = zero
        for j in range(len(b)):
            acc[i + j], carry = f.full_adder(acc[i + j], f.and2(a[i], b[j]), carry)
        for j in range(i + len(b), len(acc)):
            acc[j], carry = f.full_adder(acc[j], zero, carry)
    return acc


def miter(_, bits):
    """a*b == b*a for two array multipliers (unsatisfiable equivalence check)."""
    f = Cnf()
    a, b = [f.var() for _ in range(bits)], [f.var() for _ in range(bits)]
    p, q = multiply(f, a, b, range(bits)), multiply(f, b, a, range(bits))
    f.add(*[f.xor2(x, y) for x, y in zip(p, q)])
    return f


def is_prime(n):
    return n > 1 and all(n % d for d in range(2, math.isqrt(n) + 1))


def factor(rng, bits, prime=False):
    f = Cnf()
    a, b = [f.var() for _ in range(bits)], [f.var() for _ in range(bits)]
    p = multiply(f, a, b, range(bits))
    pick = lambda lo, hi: next(n for n in iter(lambda: rng.randrange(lo, hi) | 1, 0) if is_prime(n))
    n = pick(1 << 2 * bits - 3, 1 << 2 * bits - 2) if prime else pick(1 << bits - 1, 1 << bits) * pick(1 << bits - 1, 1 << bits)
    for i, v in enumerate(p):
        f.add(v if n >> i & 1 else -v)
    f.add(*a[1:]), f.add(*b[1:])  # neither factor is 1
    return f


FAMILIES = [
    ("random 3-SAT, ratio 4.26, 250 vars", ksat, [(250, 4.26)] * 8),
    ("random 3-SAT, ratio 4.8, 250 vars (unsat)", ksat, [(250, 4.8)] * 5),
    ("random 5-SAT, ratio 21, 60 vars", ksat, [(60, 21, 5)] * 5),
    ("planted 3-SAT, ratio 4.2, 500 vars", ksat, [(500, 4.2, 3, True)] * 4),
    ("pigeonhole 8-10", pigeonhole, [(8,), (9,), (10,)]),
    ("parity chains 24-36", parity, [(24,), (28,), (32,), (36,)]),
    ("quasigroup with holes, order 33", quasigroup, [(33, 420)] * 5),
    ("5-colouring, 250 nodes, degree 10.5-12", colouring, [(250, d, 5) for d in (10.5, 11, 11.5, 12)]),
    ("multiplier equivalence 6-8 bits", miter, [(6,), (7,), (8,)]),
    ("factoring 18-20 bits", factor, [(b,) for b in (18, 19, 20)]),
    ("primality 13-15 bits (unsat)", factor, [(b, True) for b in (13, 14, 15)]),
]

CHILD = """
import os, sys, time
from pysat.formula import CNF
from pysat.solvers import Solver
cnf = CNF(from_file=sys.argv[1])
t = time.perf_counter()
s = Solver(name=sys.argv[2], bootstrap_with=cnf)
r = s.solve()
print("SAT" if r else "UNSAT", time.perf_counter() - t, flush=True)
os._exit(0)
"""


def run(cmd, timeout):
    t = time.time()
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return None, timeout
    return r, time.time() - t


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--timeout", type=float, default=30)
    ap.add_argument("--only", default="", help="run families whose name contains one of these comma separated texts")
    ap.add_argument("--solvers", default="", help="comma separated subset of the other solvers")
    ap.add_argument("--markdown")
    ap.add_argument("--keep", help="write the formulas to this directory and keep them")
    a = ap.parse_args()
    others = {k: v for k, v in OTHERS.items() if not a.solvers or v in a.solvers.split(",")}
    if a.solvers == "none":
        others = {}
    names = ["huvaari", *others]
    rows, bad = [], 0
    tmp = a.keep or tempfile.mkdtemp()
    os.makedirs(tmp, exist_ok=True)
    for title, gen, params in FAMILIES:
        if not any(t in title for t in a.only.split(",")):
            continue
        solved, total = dict.fromkeys(names, 0), dict.fromkeys(names, 0.0)
        for i, p in enumerate(params):
            f = gen(random.Random(f"{title}/{i}"), *p)
            path = os.path.join(tmp, f"{title.split(',')[0].replace(' ', '_')}_{i}.cnf")
            f.write(path)
            answers = {}
            for name in names:
                if name == "huvaari":
                    r, t = run([HUVAARI, "sat", path, "--quiet"], a.timeout)
                    ans = {10: "SAT", 20: "UNSAT"}.get(r.returncode, "error") if r else None
                else:
                    r, t = run([sys.executable, "-c", CHILD, path, others[name]], a.timeout)
                    ans = None
                    if r:
                        ans, t = (r.stdout.split() or ["error", t])[:2]
                        t = float(t)
                total[name] += t
                solved[name] += ans is not None
                if ans:
                    answers[name] = ans
                print(f"{title:45} #{i} {name:14} {ans or 'timeout':7} {t:7.2f}s", flush=True)
            if len(set(answers.values())) > 1 or "error" in answers.values():
                bad += 1
                print("!!! ANSWERS DIFFER", answers)
            if not a.keep:
                os.remove(path)
        rows.append((title, len(params), solved, total))
    head = "| family | " + " | ".join(names) + " |\n|---|" + "---:|" * len(names) + "\n"
    body = "".join(
        f"| {t} | " + " | ".join(f"{s[n]}/{k}, {tot[n]:.1f} s" for n in names) + " |\n"
        for t, k, s, tot in rows
    )
    print("\nsolved / total, summed time (a timeout counts as the limit)\n\n" + head + body)
    if a.markdown:
        new = not os.path.exists(a.markdown)
        with open(a.markdown, "a") as f:  # parts of a long run add up
            f.write(head * new + body)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
