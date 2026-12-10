#!/usr/bin/env python3
"""Examples for the analysis of difficulty runs: diagnostics with their code, errors per round, sample programs.

Usage: examples.py RESULT_DIR... prints JSON to standard output and writes nothing."""
import collections
import json
import sys

from analyze import load_runs


def diags(h):
    out = []
    for line in (h.get("feedback") or "").splitlines():
        if line.startswith("{"):
            try:
                out.append(json.loads(line))
            except ValueError:
                pass
    return out


def add_examples(ex, seen, m, task, h, ds):
    """Up to two new (model, diagnostic id) examples of a round, at most 6 per model."""
    code = (h.get("code") or "").splitlines()
    for d in ds[:2]:
        key = (m, d.get("id"))
        if key in seen or len(ex[m]) >= 6:
            continue
        seen.add(key)
        n = d.get("line", 0)
        ctx = "\n".join(code[max(0, n - 3):n + 1])
        ex[m].append({"task": task, "round": h["round"], "id": d.get("id"), "message": d.get("message"),
                      "hint": d.get("hint"), "fix": d.get("fix"), "line": n, "code": ctx})


def collect(runs):
    ex = collections.defaultdict(list)
    per_round = collections.defaultdict(lambda: collections.defaultdict(list))
    seen = set()
    for r in runs:
        if r["lang"] != "dif":
            continue
        m = r["model"].replace("local:", "").replace(":nothink", " (no reasoning)")
        for h in r["history"]:
            ds = diags(h)
            per_round[m][h["round"]].append(len(ds))
            add_examples(ex, seen, m, r["task"], h, ds)
    good, bad = {}, {}
    for r in runs:
        if r["lang"] != "dif" or r["task"] != "wordcount" or not r["history"]:
            continue
        first = r["history"][0]
        if r["pass1"] and r["model"] in ("sonnet", "haiku") and r["model"] not in good:
            good[r["model"]] = first.get("code")
        if r["model"].startswith("local:") and r["model"] not in bad:
            bad[r["model"]] = {"code": first.get("code"), "feedback": (first.get("feedback") or "")[:1500]}
    return {"examples": ex,
            "errors_per_round": {m: {k: round(sum(v) / len(v), 1) for k, v in sorted(rs.items())} for m, rs in per_round.items()},
            "wordcount_ok": good, "wordcount_local_first": bad}


if __name__ == "__main__":
    print(json.dumps(collect(load_runs(sys.argv[1:])), indent=1, ensure_ascii=False))
