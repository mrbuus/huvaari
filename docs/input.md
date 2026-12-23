# Input files

A school is a folder of CSV files. Any spreadsheet program can edit them; save
as **CSV UTF-8**. Comma, semicolon and tab all work as separators. Lines
starting with `#` are ignored. Column names may be English or Mongolian, in any
order, and optional columns can be left out. `huvaari example DIR` writes a
complete set to start from.

### lessons.csv (required)

| column | Mongolian | meaning |
|---|---|---|
| class | анги | `10a`; a group: `10a/1`; several classes together: `10a+10b` |
| subject | хичээл | |
| teacher | багш | several with `+`; may be empty |
| hours | цаг | per week |
| doubles | давхар | how many pairs of the hours are taught as double lessons |
| room | өрөө | room names or room types, alternatives with `\|`; empty: the home room of the class, else any room without a type; `-`: no room needed |
| unwanted | тааламжгүй | times to avoid, e.g. `*:7` |

Groups with the same division have no students in common: `10a/1` and `10a/2`
can be taught at once. If a class is split in two different ways, name the
divisions: `10a/eng:1`, `10a/eng:2`, `10a/sport:a`, `10a/sport:b`. Groups of
different divisions may share students and never run at once. List every group: a
division with a single group counts as the whole class.

### classes.csv (required)

`class`/`анги`, `students`/`сурагч`, `first_period`/`эхний_цаг` and
`last_period`/`сүүлийн_цаг` (the shift), `max_per_day`/`өдөрт_дээд`,
`home_room`/`үндсэн_өрөө`.

### teachers.csv, rooms.csv, fixed.csv (optional)

* `teacher`/`багш`, `unavailable`/`боломжгүй` (hard), `unwanted`/`тааламжгүй`
  (soft), `max_per_day`/`өдөрт_дээд`. Without this file teachers are taken from
  lessons.csv; with it, unknown names are reported as mistakes.
* `room`/`өрөө`, `type`/`төрөл`, `capacity`/`багтаамж`. A room without a
  type is an ordinary classroom.
* `class`, `subject`, `teacher` (only if needed to tell lessons apart),
  `day`/`өдөр`, `period`/`цаг`: this hour takes place then.

Times are written `Mon` (whole day), `Mon:3`, `Mon:1-3`, `*:7` (every day),
several separated by `;`. Days may be English or Mongolian, short or full.

### settings.csv (optional)

| key | Mongolian | default |
|---|---|---|
| school | сургууль | |
| language | хэл | `en` or `mn` |
| days, periods | өдөр, цаг | 5, 8 |
| period_times | цагийн_хуваарь | `08:00-08:40\|08:45-09:25\|...` |
| weight_student_gap | жин_сурагчийн_цонх | 10 per free period between lessons |
| weight_late_start | жин_хожуу_эхлэх | 5 per free period before the first lesson |
| weight_teacher_gap | жин_багшийн_цонх | 2 |
| weight_spread | жин_тархалт | 5 per day a subject falls short of being spread out |
| weight_unwanted | жин_тааламжгүй | 3 per hour |
| weight_room_change | жин_өрөө_солих | 1 per extra room of a lesson |
| weight_moved | жин_зөөсөн | 20 per hour moved, with `--keep` |

Student goals are counted per kind of student: in a class with two groups, a
gap for everybody counts twice.
