"""Turns programs, compiler messages and terminal output into the listings of the pages."""
import html
import re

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


class Html(str):
    """Text that needs no escaping."""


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


def numbered(label, lines, language, message=None, first=1, fresh=None):
    """A listing with line numbers; a message with a position hangs below its line, at its column.

    `fresh` holds the numbers of the lines to mark as new; None leaves no room for the mark."""
    place = POSITION.search(message or "")
    rows = []
    for number, line in enumerate(lines, first):
        hit = place and number == int(place[1])
        marks = "line" + (" hit" if hit else "") + (" new" if number in (fresh or ()) else "")
        indent = len(line.expandtabs(4)) - len(line.lstrip())
        rows.append(f'<span class="{marks}" style="--indent:{indent}">{painted(line, language)}\n</span>')
        if hit:
            before = line[:int(place[2]) - 1].expandtabs(4)
            rows.append(f'<span class="message" style="--column:{len(before)}">{html.escape(message, quote=False)}\n</span>')
    start = f' style="counter-reset: line {first - 1}"' if first > 1 else ""
    return listing(label, "".join(rows), "code" if fresh is None else "code marked", start)


def listing(label, content, kind, attributes=""):
    return f'<pre class="{kind}" role="group" aria-label="{html.escape(label)}"{attributes}><code lang="en">{content}</code></pre>'


def terminal(steps, words):
    """Commands with what they printed, `words` are the labels in the language of the page; an output that is already HTML comes as Html."""
    rows = []
    for command, output in steps:
        rows.append(f'<span class="command">{html.escape(command, quote=False)}\n</span>')
        if output:
            rows.append(output if isinstance(output, Html) else html.escape(output + "\n", quote=False))
    shown = listing(f"{words['terminal']}: {steps[0][0]}", "".join(rows), "terminal")
    return f'<div class="output"><p class="rk-kicker">{words["output"]}</p>{shown}</div>'
