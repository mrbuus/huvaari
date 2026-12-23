"""Generated schools of growing size: time to a valid timetable, then quality.

    cargo build --release
    python bench/school_bench.py [--time 20] [--markdown FILE]
"""
import argparse, csv, os, re, subprocess, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HUVAARI = os.path.join(ROOT, "target", "release", "huvaari")


def rows(folder, name):
    with open(os.path.join(folder, name), encoding="utf-8-sig") as f:
        return list(csv.DictReader(f))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--time", type=float, default=20)
    ap.add_argument("--classes", default="8,16,24,36,48,70")
    ap.add_argument("--markdown")
    a = ap.parse_args()
    text = ("| classes | teachers | lesson hours a week | first valid timetable | its score | "
            f"score after {a.time:g} s more | student gaps left |\n|---:|---:|---:|---:|---:|---:|---:|\n")
    for n in a.classes.split(","):
        with tempfile.TemporaryDirectory() as d:
            subprocess.run([HUVAARI, "example", d, "--classes", n], check=True, capture_output=True)
            r = subprocess.run([HUVAARI, "solve", d, "--time", str(a.time)], check=True, capture_output=True, text=True)
            t, first = re.search(r"([\d.]+) s  first valid timetable, (\d+)", r.stderr).groups()
            total = r.stdout.split()[-1]
            gaps = re.search(r"gaps for students +(\d+)", r.stdout).group(1)
            hours = sum(int(x["hours"]) for x in rows(d, "lessons.csv"))
            text += f"| {n} | {len(rows(d, 'teachers.csv'))} | {hours} | {t} s | {first} | {total} | {gaps} |\n"
            print(text.splitlines()[-1], flush=True)
    print("\n" + text)
    if a.markdown:
        with open(a.markdown, "w") as f:
            f.write(text)


if __name__ == "__main__":
    main()
