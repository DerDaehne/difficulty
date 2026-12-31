"""Builds the web page: runs every example, checks its output, writes the page.

    python3 site/build.py --dif target/release/dif

The page shows only what the tools print here. An example whose result changes stops the build.
"""
import argparse
import html
import os
import re
import shlex
import shutil
import subprocess
import tempfile
from pathlib import Path

SITE = Path(__file__).resolve().parent
EXAMPLES = SITE / "examples"
MEASUREMENTS = SITE.parent / "docs" / "measurements.md"
SOURCE = "https://github.com/DerDaehne/difficulty"
COPIED = ["site.css", "icon.svg", "rekta"]
PALETTES = ["cream", "rekta"]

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

# sentences of the template that rest on docs/measurements.md
MODEL_RUNS = ["| difficulty | Haiku | 4/5 |", "| difficulty | Sonnet | 4/5 |", "| Python | Haiku | 4/5 |",
              "| Python | Sonnet | 5/5 |", "| difficulty | Haiku | 5/5 |", "| difficulty | Sonnet | 3/5 |"]

KEYWORDS = {
    "dif": "break case const continue default defer else enum err extern for if in mut none ok or pub return self some struct switch test true false try typedef use while",
    "c": "break case const continue default else enum false for if return sizeof static struct switch true typedef while include",
    "rust": "as break const else enum fn for if impl in let match mut pub return self struct use while",
}
TYPES = {
    "dif": "int bool str void f64 rune map",
    "c": "bool char int int64_t long size_t void",
    "rust": "i64 str Self",
}
TOKEN = re.compile(r'(?P<comment>//.*)|(?P<literal>"(?:\\.|[^"\\])*"|<\w+\.h>|\b\d[\d_]*\b)|(?P<word>[A-Za-z_]\w*)')
POSITION = re.compile(r"\b\w+\.dif:(\d+):(\d+)")


def arguments():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dif", type=Path, required=True, help="the compiler")
    parser.add_argument("--out", type=Path, default=SITE / "out", help="folder for the finished page")
    parser.add_argument("--work", type=Path, help="folder for the programs (default: a temporary one)")
    parser.add_argument("--wrap", default="", help="command that runs the programs, {work} is their folder")
    parser.add_argument("--palette", choices=PALETTES, default=PALETTES[0], help="the page's colours")
    return parser.parse_args()


def run_examples(work, wrapper):
    """Runs all commands in one shell, so that a wrapper starts only once."""
    script = ['cd "$(dirname "$0")"', 'export PATH="$PWD:$PATH" TMPDIR="$PWD" CC=gcc']
    for name, (command, _, _) in RUNS.items():
        script.append(f"{command} > {name}.stdout 2>&1 < /dev/null; echo $? > {name}.status")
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


def highlight(line, language):
    def paint(match):
        kind, text = match.lastgroup, html.escape(match.group(), quote=False)
        if kind == "word":
            kind = word_kind(match.group(), language)
        return f'<span class="{kind}">{text}</span>' if kind else text

    parts, end = [], 0
    for match in TOKEN.finditer(line):
        parts += [html.escape(line[end:match.start()], quote=False), paint(match)]
        end = match.end()
    return "".join(parts) + html.escape(line[end:], quote=False)


def painted(line, language):
    """Leading tabs get a fixed width, because tab stops move when a long line hangs."""
    text = line.lstrip("\t")
    return '<span class="tab">\t</span>' * (len(line) - len(text)) + highlight(text, language)


def word_kind(word, language):
    if word in KEYWORDS[language].split():
        return "keyword"
    if word in TYPES[language].split() or word[0].isupper():
        return "type"
    return None


def code(name, message=None):
    """A listing; a message with a position hangs below its line, at its column."""
    path = EXAMPLES / name
    language = {".dif": "dif", ".c": "c", ".rs": "rust"}[path.suffix]
    place = POSITION.search(message or "")
    rows = []
    for number, line in enumerate(path.read_text().splitlines(), 1):
        hit = place and number == int(place[1])
        indent = len(line.expandtabs(4)) - len(line.lstrip())
        rows.append(f'<span class="line{" hit" if hit else ""}" style="--indent:{indent}">{painted(line, language)}\n</span>')
        if hit:
            before = line[:int(place[2]) - 1].expandtabs(4)
            rows.append(f'<span class="message" style="--column:{len(before)}">{html.escape(message, quote=False)}\n</span>')
    return listing(name, "".join(rows), "code")


def listing(label, content, kind):
    return f'<pre class="{kind}" role="group" aria-label="{html.escape(label)}"><code>{content}</code></pre>'


def terminal(*names, outputs):
    rows = []
    for name in names:
        command = RUNS[name][0]
        rows.append(f'<span class="command">{html.escape(command, quote=False)}\n</span>')
        rows.append(html.escape(outputs[name] + "\n", quote=False) if outputs[name] else "")
    return '<p class="rk-kicker">output</p>' + listing(f"Terminal: {RUNS[names[0]][0]}", "".join(rows), "terminal")


def check_measurements():
    source = " ".join(MEASUREMENTS.read_text().split())
    for quote in [row[-1] for row in NUMBERS] + MODEL_RUNS:
        if quote not in source:
            raise SystemExit(f"NUMBER_CHANGED: docs/measurements.md no longer says {quote!r}; "
                             "update NUMBERS or MODEL_RUNS and the page")


def numbers_table():
    rows = []
    for what, goal, measured, met, _ in NUMBERS:
        verdict = "met" if met else "<strong>missed</strong>"
        rows.append(f'<tr role="row"><th role="rowheader" scope="row">{what}</th><td role="cell" data-label="goal">{goal}</td>'
                    f'<td role="cell" data-label="measured">{measured}</td><td role="cell" data-label="result">{verdict}</td></tr>')
    return "\n".join(rows)


def fill(template, outputs):
    """Replaces {{code file [output]}}, {{terminal run…}}, {{numbers}} and {{source}}."""
    def value(match):
        kind, *names = match[1].split()
        if kind == "code":
            return code(names[0], outputs[names[1]] if len(names) > 1 else None)
        if kind == "terminal":
            return terminal(*names, outputs=outputs)
        return {"numbers": numbers_table, "source": lambda: SOURCE}[kind]()

    return re.sub(r"\{\{([^}]+)\}\}", value, template)


def write_site(out, page, palette):
    out.mkdir(parents=True, exist_ok=True)
    (out / "index.html").write_text(page)
    shutil.copy(SITE / f"palette-{palette}.css", out / "palette.css")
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
    write_site(options.out, fill((SITE / "template.html").read_text(), outputs), options.palette)
    print(f"{len(RUNS)} commands checked, page written to {os.path.relpath(options.out)}")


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
