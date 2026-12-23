# Design

Huvaari has two halves: a general SAT solver, and a timetabling program that
uses it. This note says what was chosen and why.

```mermaid
flowchart LR
  CSV[CSV files] --> V[input: validate] --> P[problem: courses, people, requirements]
  P --> C{counting check}
  C -- too many hours --> X[explain]
  C -- fine --> E[encode to SAT] --> S[CDCL solver]
  S -- times --> R[rooms per day]
  R -- impossible: new clause --> S
  S -- no solution --> X
  R -- valid timetable --> A[annealing]
  A --> K[independent check] --> O[HTML and CSV]
  X --> T[conflicts in plain words]
```

## The SAT solver (`src/sat`)

Conflict-driven clause learning in the MiniSat line, with choices that later
solvers (Glucose, CaDiCaL, Kissat) showed to work well.

| part | choice |
|---|---|
| clause memory | one `Vec<u32>`, compacted when a fifth is wasted; no `unsafe` |
| propagation | two watched literals with blocking literals; binary clauses are handled from the watch alone |
| learning | first UIP, recursive minimisation |
| decisions | two modes that alternate and get equal propagation effort: VMTF queue with fast restarts, and VSIDS heap with rare restarts and target phases |
| restarts | LBD moving averages in the first mode, reluctant doubling in the second |
| phases | saving, plus periodic resets to the initial, inverted, random and best assignment |
| clause database | LBD <= 2 is kept for good, LBD <= 6 survives two rounds without use, of the unused rest three quarters go |
| inprocessing | vivification of good learnt clauses, about a tenth of the effort |
| incremental use | clauses can be added between calls; assumptions with cores |

There is no variable elimination, subsumption or other preprocessing. It would
help on large industrial formulas; the timetabling formulas are solved without.

**Proofs.** Each derived clause is written with the ids of the clauses that
justify it. The hints are not collected during conflict analysis but recomputed
afterwards by one walk back from the conflict, stopping at the literals of the
finished clause. Sorted by trail position they are in propagation order. This
costs a little time when proofs are on and nothing when they are off, and the
same routine serves learning, vivification and the empty clause. Variables
fixed at level 0 get their own unit clause in the proof, so hints stay short.

## The timetabling model

A row of `lessons.csv` is a *course*: `h` hours, of which `d` pairs are double
lessons. A *person* is a teacher or a kind of student. If a class is split into
English groups 1/2 and sports groups a/b, it has four kinds of student. Two
lessons clash exactly when some person attends both, so this one notion covers
whole classes, groups, joint lectures and team teaching.

Variables per course `c` and period `t`: a single hour starts, a double lesson
starts, `c` is taught at `t`. Hours of the same course are not distinguished,
which removes a large symmetry.

| rule | encoding |
|---|---|
| exactly `h - 2d` singles, `d` doubles | sequential counter in both directions |
| a person attends at most one lesson at a time | pairwise up to 5, else sequential counter |
| at most `k` periods a day | "busy" signal per period, sequential counter |
| lessons confined to a set of rooms never outnumber them | one signal per teacher, sequential counter |
| unavailable, outside the shift | the variable is not created |

**Rooms** are not encoded one by one. The SAT problem only counts them; rooms
are then handed out day by day with bipartite matching, or a small SAT call when
double lessons couple two periods. If that fails, the set of rooms that is
overrun (a Hall violator), or the group of lessons that cannot be served, becomes
a new clause and the search continues. This is the two-stage idea of Lach and
Lübbecke, with cuts added on demand, and it stays exact.

**Improving.** Simulated annealing from the first valid timetable. Every state is valid.
The main move takes a lesson to another time and exchanges whatever is in the
way along a Kempe chain, with rooms chosen again for all that moved; the second
move changes or swaps rooms. The temperature follows the time budget, so any
budget gives a complete run. `--threads` runs independent attempts.

**Keeping the old timetable.** The old hours are passed as assumptions. Each
unsatisfiable core removes some; afterwards every removed hour is tried again.
The kept set can then not be extended by any single hour (subset-maximal, not
necessarily the largest). Annealing goes on with a price on every moved hour.

## Explaining failure

1. *Counting.* For each teacher, class and set of rooms, a maximum flow (lesson
   -> period -> day) tells whether the hours fit at all. SAT solvers based on
   resolution are weak at such pigeonhole arguments, and the numbers make a good
   explanation: "need 19 hours, at most 18 can be placed".
2. *Search.* A second encoding has one switch per requirement of the user: per
   lesson, per entry of an `unavailable` list, per limit, per fixed hour, per
   set of rooms. The core of the switches is a conflict.
3. *Minimising.* Every member is left out once. If the rest still conflicts it
   is dropped. This is done with SAT for the counting result too, because a
   smaller reason may exist outside the one teacher that was counted.
4. Up to three separate conflicts are reported; the requirements of the first
   are left out when looking for the next.

A minimal conflict means that relaxing any one member resolves *that* conflict.
It need not be the smallest one that exists.

## Trust

* The solver is compared with brute force and every refutation is checked by a
  separate LRAT or DRAT checker in the tests.
* `check` works on the user's data with plain loops and shares no code with
  encoder or optimiser. `solve` runs it before writing anything and refuses to
  hand out a timetable that fails. It found a real bug during development: a
  double lesson moving by one period could be placed on top of another lesson.
* Random tiny schools are solved exhaustively, using only the checker to judge.
  The answer, the score bound, and for impossible schools every reported
  conflict and the need for each of its members are compared.

## Sources

Ideas come from these works; no code was copied. Several could not be opened
from the machine this was built on, so they are cited as origins of well-known
techniques, not as text that was followed line by line.

* Eén, Sörensson: An Extensible SAT-solver (MiniSat), 2003.
* Moskewicz et al.: Chaff, 2001 (watched literals, VSIDS).
* Audemard, Simon: Predicting Learnt Clauses Quality (Glucose, LBD), 2009.
* Biere, Fröhlich: Evaluating CDCL Variable Scoring Schemes, 2015 (VMTF, EVSIDS).
* Biere et al.: CaDiCaL 2.0, CAV 2024; Pollitt, Fleury, Biere: LRAT in CaDiCaL, SAT 2023.
* Cruz-Filipe et al.: Efficient Certified RAT Verification (LRAT), 2017.
* Harder, J.: Varisat, a CDCL solver in Rust.
* Sinz: Towards an Optimal CNF Encoding of Boolean Cardinality Constraints, 2005.
* Di Gaspero, McCollum, Schaerf: ITC-2007 curriculum-based track, 2007.
* Asín Achá, Nieuwenhuis: Curriculum-based course timetabling with SAT and MaxSAT, 2014.
* Lach, Lübbecke: Curriculum based course timetabling: new solutions to Udine instances, 2012.
* Bellio et al.: Feature-based tuning of simulated annealing for CB-CTT, 2016.
* Demirović, Musliu: MaxSAT-based large neighborhood search for high school timetabling, 2017.
