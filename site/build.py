"""Builds the web pages: runs every example, checks its output, writes the pages.

    python3 site/build.py --dif target/release/dif

The pages show only what the tools print here. An example whose result changes stops the build.
"""
import argparse
import os
import re
import shlex
import shutil
import subprocess
import tempfile
from pathlib import Path

import tutorial
from listing import numbered, terminal

SITE = Path(__file__).resolve().parent
EXAMPLES = SITE / "examples"
MEASUREMENTS = SITE.parent / "docs" / "measurements.md"
SOURCE = "https://github.com/DerDaehne/difficulty"
COPIED = ["site.css", "palette.css", "icon.svg", "rekta"]

ROBOT_OUTPUT = "at 4\nat 9\nneeds 3, has 1"

# name: (command, exit code, text the output must contain)
RUNS = {
    "opening": ("dif run opening.dif", 0, "Rob is at 4, battery 10"),
    "lost": ("dif check lost.dif", 1, "error[R6]: `spare.battery` is changed but never read afterwards"),
    "lost_json": ("dif check --json lost.dif", 1, '"id":"R6.dead_change"'),
    "errors": ("dif run errors.dif", 0, 'err(PlanErr.NotANumber("three"))'),
    "overflow": ("dif run overflow.dif", 2, "panic: integer overflow in +: 9223372036854775807 + 1"),
    "index": ("dif run index.dif", 2, "panic: index 3 out of bounds for length 3"),
    "switch": ("dif check switch.dif", 1, "error[R10]: switch does not handle State.Charging"),
    "tests": ("dif test tests.dif", 1, "battery_after(10, steps) = -2"),
    "fix": ("dif fix fix.dif", 0, "fixed 4 in fix.dif"),
    "fixed": ("dif run fix.dif", 0, "battery: 8"),
    "gives": ("dif run gives.dif", 0, "[4, 7]"),
    "robot": ("dif run robot.dif", 0, ROBOT_OUTPUT),
    "build": ("dif build robot.dif -o robot", 0, ""),
    "built": ("./robot", 0, ROBOT_OUTPUT),
    "messy": ("cat messy.dif", 0, "return n/2"),
    "fmt": ("dif fmt messy.dif", 0, "formatted messy.dif"),
    "formatted": ("cat messy.dif", 0, "int half(int n): n / 2"),
    "c_build": ("gcc -std=c11 -Wall -Wextra -Werror -O2 robot.c -o robot_c", 0, ""),
    "c": ("./robot_c", 0, ROBOT_OUTPUT),
    "rust_build": ("rustc -D warnings -O robot.rs -o robot_rs", 0, ""),
    "rust": ("./robot_rs", 0, ROBOT_OUTPUT),
}

# what, goal, measured, met, text that docs/measurements.md must still contain
NUMBERS = [
    ("Hello world, size of the program", "16 KB or less", "14,512 bytes", True, "`examples/hello.dif` | 14 512 B | 14 512 B"),
    ("Check 10,922 lines in one file", "under 100 ms", "28 ms", True, "`dif check` | 29 | 28"),
    ("Compile and run hello world", "under 300 ms", "74 ms", True, "< 300 ms | 74 ms"),
    ("Add 1,000,000 numbers to a list", "under 50 ms", "7.2 ms", True, "< 50 ms | 7,2 ms"),
    ("Count words in 10 MB, against Python", "half the time or less", "0.26 times", True, "Python 0,26×"),
    ("Count words in 10 MB, against C", "2 times C or less", "2.3 to 2.7 times", False, "2,3 bis 2,7× C"),
    ("fib(38), against C without overflow checks", "1.5 times C or less", "1.7 times (77 ms, C 46 ms)", False, "77 ms gegen 46 ms = 1,7×"),
]

LANGUAGES = {".dif": "dif", ".c": "c", ".rs": "rust"}


def arguments():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dif", type=Path, required=True, help="the compiler")
    parser.add_argument("--out", type=Path, default=SITE / "out", help="folder for the finished page")
    parser.add_argument("--work", type=Path, help="folder for the programs (default: a temporary one)")
    parser.add_argument("--wrap", default="", help="command that runs the programs, {work} is their folder")
    return parser.parse_args()


def run_examples(work, wrapper):
    """Runs all commands in one shell, so that a wrapper starts only once."""
    script = ['cd "$(dirname "$0")"', 'export PATH="$PWD:$PATH" TMPDIR="$PWD" CC=gcc']
    for name, (command, _, _) in RUNS.items():
        script.append(f"{command} > {name}.stdout 2>&1 < /dev/null; echo $? > {name}.status")
    script += tutorial.prepare(work)
    (work / "run.sh").write_text("\n".join(script) + "\n")
    wrap = shlex.split(wrapper.replace("{work}", str(work)))
    subprocess.run([*wrap, "bash", str(work / "run.sh")], check=True)
    return {name: checked_output(work, name) for name in RUNS}


def checked_output(work, name):
    command, status, expected = RUNS[name]
    output = (work / f"{name}.stdout").read_text().rstrip("\n")
    found = int((work / f"{name}.status").read_text())
    if found != status or expected not in output:
        raise SystemExit(f"EXAMPLE_CHANGED: `{command}` ended with {found}, expected {status} and {expected!r}; "
                         f"change the example or the entry in RUNS. Its output:\n{output}")
    return output


def code(name, message=None):
    path = EXAMPLES / name
    return numbered(name, path.read_text().splitlines(), LANGUAGES[path.suffix], message)


def check_measurements():
    source = " ".join(MEASUREMENTS.read_text().split())
    for quote in [row[-1] for row in NUMBERS]:
        if quote not in source:
            raise SystemExit(f"NUMBER_CHANGED: docs/measurements.md no longer says {quote!r}; "
                             "update NUMBERS and the page")


def numbers_table():
    rows = []
    for what, goal, measured, met, _ in NUMBERS:
        verdict = "met" if met else "<strong>missed</strong>"
        rows.append(f'<tr role="row"><th role="rowheader" scope="row">{what}</th><td role="cell" data-label="goal">{goal}</td>'
                    f'<td role="cell" data-label="measured">{measured}</td><td role="cell" data-label="result">{verdict}</td></tr>')
    return "\n".join(rows)


def page(template, root, outputs, lessons):
    """Replaces each {{kind argument…}} in a template; `root` leads from the page to the start folder."""
    values = {
        "part": lambda name: page(f"parts/{name}", root, outputs, lessons),
        "root": lambda: root,
        "source": lambda: SOURCE,
        "numbers": numbers_table,
        "code": lambda name, message=None: code(name, outputs.get(message)),
        "terminal": lambda *names: terminal([(RUNS[name][0], outputs[name]) for name in names]),
        **lessons,
    }

    def value(match):
        kind, *names = match[1].split()
        return values[kind](*names)

    return re.sub(r"\{\{([^}]+)\}\}", value, (SITE / template).read_text().rstrip("\n"))


def write_site(out, pages):
    for name, content in pages.items():
        (out / name).parent.mkdir(parents=True, exist_ok=True)
        (out / name).write_text(content + "\n")
    for name in COPIED:
        source = SITE / name
        if source.is_dir():
            shutil.copytree(source, out / name, dirs_exist_ok=True)
        else:
            shutil.copy(source, out / name)


def build(options, work):
    check_measurements()
    shutil.copytree(EXAMPLES, work, dirs_exist_ok=True)
    shutil.copy(options.dif, work / "dif")
    outputs = run_examples(work, options.wrap)
    lessons = tutorial.values(work)
    write_site(options.out, {
        "index.html": page("template.html", "", outputs, lessons),
        "tutorial/index.html": page("tutorial.html", "../", outputs, lessons),
    })
    print(f"{len(RUNS) + len(tutorial.RUNS)} commands checked, pages written to {os.path.relpath(options.out)}")


def main():
    options = arguments()
    if options.work:
        options.work.mkdir(parents=True, exist_ok=True)
        build(options, options.work.resolve())
        return
    with tempfile.TemporaryDirectory() as work:
        build(options, Path(work))


if __name__ == "__main__":
    main()
