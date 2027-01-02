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
import tomllib
from pathlib import Path

import tutorial
from listing import numbered, terminal

SITE = Path(__file__).resolve().parent
EXAMPLES = SITE / "examples"
MEASUREMENTS = SITE.parent / "docs" / "measurements.md"
SOURCE = "https://github.com/DerDaehne/difficulty"
ADDRESS = "https://derdaehne.github.io/difficulty/"
# language: (its name, its folder)
TRANSLATIONS = {"en": ("English", ""), "de": ("Deutsch", "de/")}
# address below the folder of the language: template
PAGES = {"": "template.html", "tutorial/": "tutorial.html", "tutorial/ask/": "ask.html"}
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
    "web": ("dif run web.dif", 0, "Rob has battery 7"),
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

# met, text that docs/measurements.md must still contain; what was measured stands in text/, in the same order
NUMBERS = [
    (True, "`examples/hello.dif` | 14 512 B | 14 512 B"),
    (True, "`dif check` | 29 | 28"),
    (True, "< 300 ms | 74 ms"),
    (True, "< 50 ms | 7,2 ms"),
    (True, "Python 0,26×"),
    (False, "2,3 bis 2,7× C"),
    (False, "21 ms gegen 41 ms = 0,5×"),
]

# Starts the stand-in for a service and waits until it listens, at most ten seconds.
SERVICE = """python3 tutorial/service.py 2> service.log &
service=$!
trap 'kill $service' EXIT
for _ in {1..100}; do (: < /dev/tcp/127.0.0.1/8642) 2> /dev/null && break; sleep 0.1; done
kill -0 $service || { echo "SERVICE_MISSING: tutorial/service.py does not run; is port 8642 in use?"; cat service.log; exit 1; }"""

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
    script = ['cd "$(dirname "$0")"', 'export PATH="$PWD:$PATH" TMPDIR="$PWD" CC=gcc', SERVICE]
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
    for _, quote in NUMBERS:
        if quote not in source:
            raise SystemExit(f"NUMBER_CHANGED: docs/measurements.md no longer says {quote!r}; "
                             "update NUMBERS and the texts")


def read_texts():
    """The texts of each language by their full key, such as `front.head.title`."""
    texts = {}
    for language in TRANSLATIONS:
        tables = tomllib.loads((SITE / "text" / f"{language}.toml").read_text())
        texts[language] = dict(flat(tables))
    known = set().union(*texts.values())
    for language, text in texts.items():
        missing = sorted(known - text.keys())
        if missing:
            raise SystemExit(f"TEXT_MISSING: site/text/{language}.toml has no {', '.join(missing)}; write it there")
    return texts


def flat(table, prefix=""):
    for key, value in table.items():
        if isinstance(value, dict):
            yield from flat(value, f"{prefix}{key}.")
        else:
            yield prefix + key, value


def numbers_table(text):
    goal_label, measured_label, result_label = (text[f"front.numbers.th{n}"] for n in (2, 3, 4))
    rows = []
    for (what, goal, measured), (met, _) in zip(text["front.numbers.rows"], NUMBERS, strict=True):
        verdict = text["front.numbers.met"] if met else f"<strong>{text['front.numbers.missed']}</strong>"
        rows.append(f'<tr role="row"><th role="rowheader" scope="row">{what}</th><td role="cell" data-label="{goal_label}">{goal}</td>'
                    f'<td role="cell" data-label="{measured_label}">{measured}</td><td role="cell" data-label="{result_label}">{verdict}</td></tr>')
    return "\n".join(rows)


def page(language, path, text, outputs, work):
    """The page at `path` below the folder of its language."""
    folder = TRANSLATIONS[language][1]
    root = "../" * (folder + path).count("/")
    other = next(name for name in TRANSLATIONS if name != language)
    words = {name: text[f"listing.{name}"] for name in ("output", "terminal", "chapter", "mistake")}

    def written(key):
        if key not in text:
            raise SystemExit(f"TEXT_MISSING: a template asks for {key}; write it in each file of site/text")
        return filled(text[key], values)

    values = {
        "part": lambda name: template(f"parts/{name}", values),
        "text": written,
        "root": lambda: root,
        "source": lambda: SOURCE,
        "language": lambda: language,
        "address": lambda name=language: ADDRESS + TRANSLATIONS[name][1] + path,
        "other_page": lambda: root + TRANSLATIONS[other][1] + path,
        "other_language": lambda: other,
        "other_name": lambda: TRANSLATIONS[other][0],
        "numbers": lambda: numbers_table(text),
        "code": lambda name, message=None: code(name, outputs.get(message)),
        "terminal": lambda *names: terminal([(RUNS[name][0], outputs[name]) for name in names], words),
        **tutorial.values(work, words),
    }
    return template(PAGES[path], values)


def template(name, values):
    return filled((SITE / name).read_text().rstrip("\n"), values)


def filled(source, values):
    """Replaces each {{kind argument…}} by what `values` gives for it."""
    def value(match):
        kind, *names = match[1].split()
        return values[kind](*names)

    return re.sub(r"\{\{([^}]+)\}\}", value, source)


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
    texts = read_texts()
    shutil.copytree(EXAMPLES, work, dirs_exist_ok=True)
    shutil.copy(options.dif, work / "dif")
    outputs = run_examples(work, options.wrap)
    write_site(options.out, {
        f"{folder}{path}index.html": page(language, path, texts[language], outputs, work)
        for language, (_, folder) in TRANSLATIONS.items() for path in PAGES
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
