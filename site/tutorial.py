"""Runs the programs of the tutorial and turns them into its listings.

Each chapter is a folder in tutorial/ with one program, what the reader types and what it prints.
tests/tutorial.rs runs the same files.
"""
import html
import shutil
from difflib import SequenceMatcher
from pathlib import Path

from listing import POSITION, Html, numbered, terminal

CHAPTERS = Path(__file__).resolve().parent / "tutorial"
PROGRAM = "robot.dif"

# name: (chapter, command, file with the expected output)
PRINTED = {f"run{n}": (n, f"dif run {PROGRAM}", "expected.txt") for n in "123"}
# name: (chapter, command, file with the lines typed, file with the expected output)
SESSIONS = {
    "talk4": ("4", f"dif run {PROGRAM}", "typed.txt", "expected.txt"),
    "talk6": ("6", "./robot", "typed.txt", "expected.txt"),
    "again6": ("6", "./robot", "typed-again.txt", "expected-again.txt"),
    "ask7": ("7", f"dif run {PROGRAM}", "typed.txt", "expected.txt"),
    "ask8": ("8", f"dif run {PROGRAM}", "typed.txt", "expected.txt"),
    "refused9": ("9", f"ROB_KEY=wrong dif run {PROGRAM}", "typed.txt", "expected-refused.txt"),
    "offline9": ("9", f"ROB_ADDRESS=https://nowhere.example/v1/chat/completions dif run {PROGRAM}", "typed.txt",
                 "expected-offline.txt"),
}
# What the reader sets before the robot asks. The programs here ask tutorial/curl, which takes the place of curl.
SETTINGS = {
    "address8": "export ROB_ADDRESS=https://ai.example/v1/chat/completions",
    "model8": "export ROB_MODEL=name-of-the-model",
}
# name: (chapter, text to replace in its program, replacement, command, exit code, text the output must contain)
MISTAKES = {
    "no_type": ("1", "\tRobot rob =", "\trob =", "check", 1, "declare it with a type: Robot rob"),
    "no_mut": ("2", "charge(mut self)", "charge()", "check", 1, "the change to `self.battery` is lost: `self` is a copy"),
    "no_case": ("3", "\tcase Memory: return self.recall()\n", "", "check", 1, "switch does not handle Command.Memory"),
    "no_try": ("4", "\t\ttry self.move(steps)", "\t\tself.move(steps)", "check", 1, "result of `self.move(steps)` is never used"),
    "no_abs": ("5", "steps.abs()", "steps", "test", 1, "rob.battery = 7"),
    "no_file": ("6", "try load_memory()", "io.read_lines(MEMORY_FILE)", "check", 1, "expected []str, found []str|io.Err"),
    "no_or": ("7", "json.decode(text) or UnclearAnswer", "json.decode(text)", "check", 1, "json.Err"),
    "no_unit": ("8", "60s", "60", "check", 1, "`60` is 60 nanoseconds here"),
    "no_quotes": ("9", "{json.encode(value)}", "{value}", "test", 1, "a value cannot add an option for curl"),
}
# name: (folder, command, exit code, text the output must contain), in the order they run
RUNS = {
    **{name: (n, command, 0, (CHAPTERS / n / file).read_text().rstrip("\n")) for name, (n, command, file) in PRINTED.items()},
    **{name: (name, f"dif {command} {PROGRAM}", status, text) for name, (_, _, _, command, status, text) in MISTAKES.items()},
    "tests5": ("5", "dif test --all", 0, "5 passed, 0 failed (1 example)"),
    "build6": ("6", f"dif build {PROGRAM} -o robot", 0, ""),
    "talk4": ("4", SESSIONS["talk4"][1], 0, None),
    "talk6": ("6", SESSIONS["talk6"][1], 0, None),
    "file6": ("6", "cat memory.txt", 0, "the door is locked"),
    "again6": ("6", SESSIONS["again6"][1], 0, None),
    **{name: ("8", command, 0, "") for name, command in SETTINGS.items()},
    "tests9": ("9", "dif test", 0, "9 passed, 0 failed (1 example)"),
    **{name: (SESSIONS[name][0], SESSIONS[name][1], 0, None) for name in ("ask7", "ask8", "refused9", "offline9")},
}


def prepare(work):
    """Copies the programs into the work folder and returns the shell lines that run them."""
    shutil.copytree(CHAPTERS, work / "tutorial")
    for name, (chapter, old, new, *_) in MISTAKES.items():
        (work / "tutorial" / name).mkdir()
        (work / "tutorial" / name / PROGRAM).write_text(with_mistake(chapter, old, new))
    return ["cd tutorial", 'export PATH="$PWD:$PATH"', *SETTINGS.values(), *(line for name in RUNS for line in run_lines(name)), "cd .."]


def with_mistake(chapter, old, new):
    program = (CHAPTERS / chapter / PROGRAM).read_text()
    if program.count(old) != 1:
        raise SystemExit(f"MISTAKE_CHANGED: chapter {chapter} no longer has {old!r} exactly once; change MISTAKES")
    return program.replace(old, new)


def run_lines(name):
    folder, command, *_ = RUNS[name]
    if name not in SESSIONS:
        return [f"(cd {folder} && {command}) > {name}.0.stdout 2>&1 < /dev/null; echo $? > {name}.0.status"]
    # One run per typed line, each from the same start: what a run prints more than the one before is the answer.
    typed = SESSIONS[name][2]
    count = len((CHAPTERS / folder / typed).read_text().splitlines())
    lines = [f"cp -r {folder} {name}.start"]
    for n in range(count + 1):
        lines += [f"cp -r {name}.start {name}.{n}",
                  f"(cd {name}.{n} && head -n {n} {typed} | {command}) > {name}.{n}.stdout 2>&1; echo $? > {name}.{n}.status"]
    return [*lines, f"cp -r {name}.{count}/. {folder}"]


def printed(work, name, step=0):
    _, command, status, expected = RUNS[name]
    output = (work / "tutorial" / f"{name}.{step}.stdout").read_text()
    found = int((work / "tutorial" / f"{name}.{step}.status").read_text())
    if found != status or (expected or "") not in output:
        raise SystemExit(f"TUTORIAL_CHANGED: `{command}` ({name}) ended with {found}, expected {status} and {expected!r}; "
                         f"change the program or the entry in tutorial.py. Its output:\n{output}")
    return output


def session(work, name):
    """The lines the reader typed, each followed by the answer to it."""
    chapter, _, typed, expected = SESSIONS[name]
    lines = (CHAPTERS / chapter / typed).read_text().splitlines()
    outputs = [printed(work, name, step) for step in range(len(lines) + 1)]
    if outputs[-1] != (CHAPTERS / chapter / expected).read_text():
        raise SystemExit(f"TUTORIAL_CHANGED: {name} no longer prints {chapter}/{expected}, but:\n{outputs[-1]}")
    rows = [html.escape(outputs[0], quote=False)]
    for line, before, after in zip(lines, outputs, outputs[1:]):
        answer = after.removeprefix(before)
        rows.append(f'<kbd class="typed">{html.escape(line, quote=False)}\n</kbd>{html.escape(answer, quote=False)}')
    return Html("".join(rows))


def program(chapter, words):
    """The whole program; lines that the chapter before did not have are marked, empty ones not."""
    lines = (CHAPTERS / chapter / PROGRAM).read_text().splitlines()
    before = CHAPTERS / str(int(chapter) - 1) / PROGRAM
    fresh = set()
    if before.exists():
        for tag, _, _, start, end in SequenceMatcher(None, before.read_text().splitlines(), lines, False).get_opcodes():
            if tag != "equal":
                fresh.update(number for number in range(start + 1, end + 1) if lines[number - 1])
    return numbered(f"{PROGRAM}, {words['chapter']} {chapter}", lines, "dif", fresh=fresh)


def mistake(work, name, words):
    """The part of the program between two empty lines that holds the mistake, with the message."""
    message = printed(work, name).rstrip("\n")
    lines = with_mistake(*MISTAKES[name][:3]).splitlines()
    hit = int(POSITION.search(message)[1])
    first = max((n for n, line in enumerate(lines[:hit], 1) if not line), default=0) + 1
    last = next((n for n, line in enumerate(lines, 1) if n > hit and not line), len(lines) + 1)
    return numbered(f"{PROGRAM} {words['mistake']}", lines[first - 1:last - 1], "dif", message, first, fresh=set())


def values(work, words):
    def shown(*names):
        steps = [(RUNS[name][1], session(work, name) if name in SESSIONS else printed(work, name).rstrip("\n")) for name in names]
        return terminal(steps, words)

    return {
        "program": lambda chapter: program(chapter, words),
        "mistake": lambda name: mistake(work, name, words),
        "shown": shown,
        "length": lambda chapter: str(len((CHAPTERS / chapter / PROGRAM).read_text().splitlines())),
    }
