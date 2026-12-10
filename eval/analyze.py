#!/usr/bin/env python3
"""Summarise eval result directories: pass rates, failure kinds, diagnostic ids, tokens, time."""
import glob
import json
import re
import sys
from collections import Counter, defaultdict

def load_runs(dirs):
    """All run results in the directories; other JSON files (such as a speed test) are skipped."""
    runs = []
    for d in dirs:
        for f in sorted(glob.glob(d + "/*.json")):
            with open(f) as fh:
                j = json.load(fh)
            if isinstance(j, dict) and "history" in j:
                runs.append(j)
    return runs


def kind(h):
    if h.get("error"):
        return "call failed"
    fb = h.get("feedback") or ""
    if h.get("ok"):
        return "ok"
    if fb.startswith("No fenced"):
        return "no code block"
    if fb.startswith("dif check"):
        return "compile error (check)"
    if fb.startswith("dif build"):
        return "compile error (build)"
    if "no result after" in fb:
        return "timeout"
    if "exit code" in fb:
        return "runtime error / exit code"
    if "output differs" in fb:
        return "wrong output"
    if "Traceback" in fb or "Error" in fb:
        return "runtime error / exit code"
    return "other"


def ids(h):
    out = []
    for line in (h.get("feedback") or "").splitlines():
        if line.startswith("{"):
            try:
                j = json.loads(line)
                out.append((j.get("id") or j.get("code"), j.get("message", "")))
            except ValueError:
                pass
    return out


def summarise(runs):
    groups = defaultdict(list)
    for r in runs:
        groups[(r["model"], r["lang"])].append(r)

    summary = []
    for (model, lang), g in sorted(groups.items()):
        hs = [h for r in g for h in r["history"]]
        tin = sum(r["tokens"].get("input", 0) + r["tokens"].get("cache_read", 0) + r["tokens"].get("cache_creation", 0) for r in g)
        tout = sum(r["tokens"].get("output", 0) for r in g)
        secs = [h.get("seconds", 0) for h in hs]
        first = Counter(kind(r["history"][0]) for r in g)
        allk = Counter(kind(h) for h in hs)
        diag = Counter(i for h in hs for i, _ in ids(h))
        per_task = defaultdict(lambda: [0, 0, 0])
        for r in g:
            t = per_task[r["task"]]
            t[0] += r["pass1"]; t[1] += r["pass5"]; t[2] += 1
        lines = [len((h.get("code") or "").splitlines()) for r in g for h in r["history"] if h.get("ok")]
        summary.append({
            "model": model, "lang": lang, "runs": len(g),
            "pass1": sum(r["pass1"] for r in g), "pass5": sum(r["pass5"] for r in g),
            "rounds_mean": round(sum(r["rounds"] for r in g) / len(g), 2),
            "calls": len(hs), "tokens_in": tin, "tokens_out": tout,
            "seconds_total": round(sum(secs)), "seconds_per_call": round(sum(secs) / max(1, len(secs)), 1),
            "first_round": dict(first), "all_rounds": dict(allk), "diag_ids": dict(diag.most_common()),
            "per_task": {k: v for k, v in sorted(per_task.items())},
            "ok_lines_mean": round(sum(lines) / max(1, len(lines)), 1),
            "repaired_after": dict(Counter(kind(r["history"][i - 1]) for r in g for i, h in enumerate(r["history"]) if h.get("ok") and i > 0)),
        })
    return summary


if __name__ == "__main__":
    print(json.dumps(summarise(load_runs(sys.argv[1:])), indent=1, ensure_ascii=False))
