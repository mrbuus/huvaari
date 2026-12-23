# Huvaari

Huvaari (Mongolian *хуваарь*, "timetable") builds weekly timetables for schools
and university departments. You describe classes, teachers, rooms and lessons in
CSV files; it writes a printable timetable for every class, teacher and room. When
no timetable is possible, it tells you which of your own requirements contradict
each other.

Underneath is a SAT solver written from scratch in this repository, with
machine-checkable proofs. Rust, no dependencies, no `unsafe`.
[Монголоор](README.mn.md)

![Timetable of one class](docs/timetable.png)

## Quick start

```sh
cargo build --release
./target/release/huvaari example myschool --classes 8   # writes example CSV files
./target/release/huvaari solve myschool --time 20       # writes myschool/out/timetable.html and .csv
```

Edit the CSV files in a spreadsheet (see [docs/input.md](docs/input.md)) and run
`solve` again. Mistakes are reported with file, line and a suggestion:

```text
lessons.csv line 2: teacher 'Smith-l' is not in teachers.csv - did you mean 'Smith-1'?
teachers.csv line 2: 'Tue:5-2': the first period is after the last
```

It handles two shifts, split classes, joint lectures, team teaching, double
lessons, room types and capacity, unavailable times, daily limits and fixed
lessons. It then reduces gaps, late starts, crowded subjects, unwanted hours and
room changes, and prints the score of each goal. Output is in English or Mongolian.

### When it is impossible

`huvaari solve examples/impossible --lang en` (the names are Mongolian subjects):

```text
Conflict 3: These requirements cannot all be met at the same time.
  - 7а, Хими: 2 hours a week, including 1 double lesson, teacher Хими 1, room лаборатори [lessons.csv line 8]
  - 8б, Биологи: 3 hours a week, including 1 double lesson, teacher Биологи 1, room лаборатори [lessons.csv line 11]
  - 7а, Хими (teacher Хими 1) is fixed on Wednesday, period 3 [fixed.csv line 2]
  - 8б, Биологи (teacher Биологи 1) is fixed on Wednesday, period 3 [fixed.csv line 3]
  - Only one room suits: Лаб 1
  Relaxing any one of these resolves this conflict.
```

### When something changes

```sh
huvaari solve myschool --keep myschool/out/timetable.csv --out new   # move as little as possible
huvaari check myschool edited.csv                                     # verify a timetable edited by hand
```

### The SAT solver alone

```sh
huvaari sat formula.cnf --proof proof.lrat   # DIMACS in; exit code 10 = SAT, 20 = UNSAT; DRAT or LRAT out
```

## How it works

```mermaid
flowchart LR
  A[CSV] --> B[validate] --> C[SAT: valid times] --> D[matching: rooms] --> E[annealing: better times] --> F[independent check] --> G[HTML, CSV]
  D -- rooms do not fit --> C
  C -- impossible --> H[small set of conflicting requirements]
```

Main decisions, explained in [docs/design.md](docs/design.md):

* SAT decides *whether* a timetable exists, exactly. Local search makes it
  *good*. Each does what it is best at.
* Rooms are counted in the SAT problem and assigned afterwards; failures come
  back as new clauses.
* Explanations combine counting arguments (maximum flow) with unsatisfiable
  cores, reduced until every listed requirement is needed.
* The final check shares no code with the solver and runs before any file is
  written.

## Results

Measured on a shared 4-core virtual machine (Intel Xeon, 2.3 GHz) with other
work running, one thread, so times vary. The scripts are in `bench/`.

**Generated schools** (`bench/school_bench.py`; score 0 is perfect):

| classes | teachers | lesson hours a week | first valid timetable | its score | score after 20 s more | student gaps left |
|---:|---:|---:|---:|---:|---:|---:|
| 8 | 19 | 280 | 0.2 s | 1392 | 0 | 0 |
| 16 | 33 | 558 | 0.7 s | 2552 | 14 | 0 |
| 24 | 49 | 838 | 1.1 s | 3868 | 22 | 0 |
| 36 | 68 | 1256 | 2.2 s | 5601 | 2 | 0 |
| 48 | 89 | 1674 | 8.3 s | 7124 | 47 | 0 |
| 70 | 127 | 2440 | 10.6 s | 10442 | 105 | 0 |

These schools have some slack by construction. A tighter real one will be harder.

**ITC-2007 track 3**, real instances from the University of Udine
(`bench/itc_bench.py --time 20 --seeds 3`), checked by a separate validator in
Python; lower is better:

| instance | courses | best | median | worst | ITC-2007 winner, average | best known in 2011 |
|---|---:|---:|---:|---:|---:|---:|
| comp01 | 30 | 5 | 5 | 5 | 5.0 | 5 |
| comp02 | 82 | 33 | 39 | 44 | 61.3 | 24 |
| comp03 | 72 | 70 | 74 | 80 | 94.8 | 66 |
| comp04 | 79 | 40 | 41 | 41 | 42.8 |  |
| comp05 | 54 | 325 | 327 | 354 |  | 291 |
| comp06 | 108 | 38 | 45 | 48 |  |  |
| comp07 | 131 | 12 | 17 | 18 |  |  |
| comp08 | 86 | 39 | 41 | 41 |  |  |
| comp09 | 76 | 105 | 105 | 110 |  |  |
| comp10 | 115 | 16 | 18 | 19 |  |  |
| comp11 | 30 | 0 | 0 | 0 |  |  |
| comp12 | 88 | 329 | 334 | 363 |  |  |
| comp13 | 82 | 63 | 69 | 75 | 73.9 |  |
| comp14 | 85 | 54 | 55 | 55 | 61.8 |  |

The published figures come from Geiger (arXiv 0809.0757, 2008) and from Hao and
Benlic (EJOR, 2011). I saw them in summaries of those papers, not in the papers
themselves, and left the other cells empty. The winner ran on 2007 hardware, so
this is context, not a race. Against the best known results huvaari loses clearly:
33 against 24 on comp02 and 325 against 291 on comp05. Annealing temperatures were
chosen on generated schools and on comp02, comp05 and comp12, which are also in
this table.

**SAT solver** (`bench/sat_bench.py --timeout 20`), instances solved and total
time, through the PyPI package `python-sat`:

| family | huvaari | CaDiCaL 1.9.5 | Glucose 4.2 | MiniSat 2.2 |
|---|---:|---:|---:|---:|
| random 3-SAT, ratio 4.26, 250 vars | 8/8, 31.0 s | 8/8, 16.8 s | 8/8, 18.1 s | 8/8, 17.8 s |
| random 3-SAT, ratio 4.8, 250 vars (unsat) | 5/5, 3.0 s | 5/5, 3.2 s | 5/5, 4.3 s | 5/5, 2.1 s |
| planted 3-SAT, ratio 4.2, 500 vars | 4/4, 0.4 s | 4/4, 1.3 s | 4/4, 1.7 s | 4/4, 3.6 s |
| parity chains 24-36 | 4/4, 2.4 s | 4/4, 20.8 s | 4/4, 2.3 s | 4/4, 12.8 s |
| quasigroup with holes, order 33 | 5/5, 3.6 s | 5/5, 6.9 s | 5/5, 4.0 s | 5/5, 4.6 s |
| primality 13-15 bits (unsat) | 3/3, 1.2 s | 3/3, 1.4 s | 3/3, 1.5 s | 3/3, 1.0 s |
| random 5-SAT, ratio 21, 60 vars | 5/5, 45.0 s | 5/5, 17.8 s | 5/5, 25.0 s | 5/5, 23.8 s |
| pigeonhole 8-10 | 2/3, 26.5 s | 2/3, 23.5 s | 2/3, 38.6 s | 2/3, 23.2 s |
| 5-colouring, 250 nodes, degree 10.5-12 | 4/4, 15.0 s | 4/4, 0.6 s | 3/4, 20.5 s | 3/4, 20.0 s |
| multiplier equivalence 6-8 bits | 3/3, 12.3 s | 3/3, 8.3 s | 3/3, 9.7 s | 3/3, 18.5 s |
| factoring 18-20 bits | 3/3, 14.8 s | 3/3, 14.7 s | 3/3, 9.8 s | 3/3, 4.5 s |

It keeps up on these small formulas and loses on random 5-SAT, on random 3-SAT
at the threshold, on multiplier equivalence, on factoring (14.8 s against 4.5 s for
MiniSat), and badly to CaDiCaL on colouring.
These families are small and generated. On large industrial formulas CaDiCaL's
preprocessing should put it far ahead; that was not measured.

## Tests

```sh
cargo test
```

* 12,000 small formulas against brute force; every UNSAT answer has its LRAT or
  DRAT proof checked by checkers written separately in `tests/common`.
* Over 2,000 tiny random schools against exhaustive search: feasibility, score,
  and for each impossible one that every reported conflict is real and has no
  unnecessary member.
* 4,000 damaged input folders, which must never crash the reader.
* Exact command line output in both languages.

## Limitations

* The score has no lower bound: you see how good a timetable is, not how far
  from the best possible.
* A school that is impossible for a subtle global reason may end as "not
  decided" (exit code 3) instead of being explained.
* A reported conflict is minimal, but not always the smallest that exists.
* One weekly plan only: no alternating weeks, no travel time between buildings,
  no lunch break rule, no lessons longer than two periods.
* No graphical editor; input is CSV.
* Tried on invented schools and the Udine data, not yet in a real Mongolian school.
* The proofs have been checked only by the checkers in this repository, not by
  an external tool such as `drat-trim`.
* The SAT solver has no preprocessing and is not meant to replace CaDiCaL.

## Licence

MIT. The example schools are invented. The ITC-2007 data is downloaded by the
benchmark script and is not part of this repository.
