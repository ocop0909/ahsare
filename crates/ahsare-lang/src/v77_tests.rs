//! Tests for docs/DESIGN_V77.md: Python's dates (kept as texts) in built programs:
//! `strftime`, `strptime`, `date`, `datetime`, `timedelta`, `isocalendar`, as the
//! interpreter has them.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn out(src: &str) -> Vec<String> {
    crate::run_source(src).stdout
}

const BUILT: &[&str] = &[
    // Reading, writing and moving dates and times.
    "from datetime import datetime, timedelta, date\nd = datetime.strptime(\"2026-03-01 10:30:00\", \"%Y-%m-%d %H:%M:%S\")\nprint(d + timedelta(days=30, hours=5))\nprint((date(2026, 12, 31) - date(2026, 1, 1)).days)\nprint(d.strftime(\"%d/%m/%Y\"), d.isoformat(), d.weekday())\nprint(datetime.fromisoformat(\"2026-01-02T03:04:05\").year)\n",
    // Every code of strftime, `%-d`, and f-strings with a date format.
    "from datetime import datetime\nd = datetime(2024, 2, 29, 21, 5, 7, 120)\nprint(d.strftime(\"%a %A %b %B %c %d %-d %f %H %I %j %-j %m %M %p %S %U %w %W %y %Y %G %V %u %F %T %D %R %x %X %%\"))\nprint(f\"{d:%Y/%m/%d %H:%M}\", f\"{d.date():%d.%m.%Y}\")\n",
    // strptime's codes, twelve-hour clocks, days of the year, offsets, and its errors.
    "from datetime import datetime\nfor text, form in [(\"01/03/26 9PM\", \"%d/%m/%y %I%p\"), (\"3 mar 2024\", \"%d %b %Y\"), (\"2024-060\", \"%Y-%j\"), (\"12:30:45.5\", \"%H:%M:%S.%f\"), (\"2024-01-01T10:00:00+0300\", \"%Y-%m-%dT%H:%M:%S%z\"), (\"2024-02-30\", \"%Y-%m-%d\"), (\"2024-01-01 x\", \"%Y-%m-%d\"), (\"13\", \"%m\")]:\n    try:\n        print(datetime.strptime(text, form))\n    except ValueError as e:\n        print(\"E\", e)\n",
    // The ISO calendar, dates at both ends of the calendar, and a bad text.
    "from datetime import date, datetime\nprint(date(2024, 12, 30).isocalendar()[1], date(2021, 1, 3).isocalendar()[1], date(1, 1, 1), date(9999, 12, 31))\ntry:\n    datetime.fromisoformat(\"2024-13-01\")\nexcept ValueError as e:\n    print(\"E\", e)\n",
];

#[test]
fn built_programs_handle_dates_as_the_interpreter_does() {
    if !native_toolchain_ready() {
        return;
    }
    for src in BUILT {
        assert_same_run(&python(src));
    }
}

#[test]
fn the_interpreter_prints_what_python_prints() {
    assert_eq!(
        out(&python(BUILT[0])),
        [
            "2026-03-31 15:30:00",
            "364",
            "01/03/2026 2026-03-01T10:30:00 6",
            "2026",
        ]
    );
    assert_eq!(
        out(&python(BUILT[2])),
        [
            "2026-03-01 21:00:00",
            "2024-03-03 00:00:00",
            "2024-02-29 00:00:00",
            "1900-01-01 12:30:45.500000",
            "2024-01-01 10:00:00+03:00",
            "E day is out of range for month",
            "E unconverted data remains:  x",
            "E time data '13' does not match format '%m'",
        ]
    );
}
