# Ahsare 0.4: Python's dates in built programs

> **Türkçe özet:** `datetime`, `date`, `timedelta`, `strftime`, `strptime`, `fromisoformat` ve `isocalendar` kullanan Python programları artık makine koduna çevriliyor; önceden hepsi yorumlayıcıda kalıyordu.
> - 100.000 zamanı yazıp geri okuyan bir program (`bench/pyspeed/dates.py`): yorumlayıcı 420 ms, derlenmiş program 134 ms; Python 778 ms.
> - 4.400 rastgele tarih, biçim ve okuma işleminde (hatalar dahil) derlenmiş program yorumlayıcıyla aynı.
> - **Sınır:** `datetime.now()` ve `time.time()` gibi saati soran çağrılar yine yorumlayıcıda.

Not released yet: in `main` after 0.4.0-alpha.10.

## Why

Logs, reports and schedules are full of dates. Python's library in Ahsare keeps a date as the text Python's `str` gives (`2026-03-01`, `2026-03-01 10:30:00`) and works on it with `__py_lib("moment" | "moment_text" | "days" | "strftime" | "strptime" | "isocalendar")`, which only the interpreter had. A program with one `strftime` stayed in the interpreter.

## What

- The native runtime reads and writes those texts as pyfmt.rs and pysys.rs do (`py_moment_read`, `py_moment_text`), with the same calendar arithmetic (days since 1970 for any year from 1 to 9999) and the same errors (`Invalid isoformat string`, `day is out of range for month`, `time data .. does not match format ..`, `unconverted data remains`).
- `strftime` has every code the interpreter has, `%-d` included; an unknown code is found before anything is written. `f"{d:%d.%m.%Y}"` on a date text goes to it (DESIGN_V76 left it to the interpreter).
- `strptime` has the interpreter's codes, twelve-hour clocks, days of the year and offsets; white space in the format takes any run of white space, as Rust's `char::is_whitespace` sees it.
- `%s` and naive timestamps ask the C library for the local offset.

Still interpreter only: the clock (`now_us`), which a portable C99 program cannot read to the microsecond.

## Measured

`bench/pyspeed/dates.py` (100,000 `strftime` and `strptime` calls and a count by day), median of 5, ms: Python 3.13 778; interpreter 420; built binary 134.

## Checked

- 4,400 random date texts (valid, invalid, with times, fractions and offsets) under random `strftime` formats, with `moment` and `isocalendar`, plus `strptime` cases, `moment_text` at both ends of the calendar and `days`: interpreter and built program give the same lines.
- Habit and everyday programs that build: 219 of 247 (216 with DESIGN_V76). The three everyday programs that use dates (`08_datetime.py`, `30_dates.py`, `edge_dt.py`) build and print what the interpreter prints.
- `v77_tests.rs`; the crate's tests, clippy, `scripts/native_equivalence.py`.
