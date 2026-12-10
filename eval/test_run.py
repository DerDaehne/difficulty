import argparse, contextlib, io, json, os, stat, subprocess, sys, tempfile, unittest
from pathlib import Path
import examples
import run


def fake(body):
    d = tempfile.mkdtemp()
    p = Path(d) / "claude"
    p.write_text("#!/bin/sh\ncat >/dev/null\n" + body + "\n")
    p.chmod(p.stat().st_mode | stat.S_IEXEC)
    return str(p)


class AskModel(unittest.TestCase):
    def ask(self, body):
        return run.ask_model("haiku", "x", ".", claude=fake(body))

    def test_ok(self):
        a, t, e = self.ask("""echo '{"result":"hi","usage":{"input_tokens":3,"output_tokens":2}}'""")
        self.assertEqual((a, t["input"], t["output"], e), ("hi", 3, 2, None))

    def test_failures_are_rounds_not_crashes(self):
        for body in ["echo not json", """echo '{"is_error":true,"result":"x"}'""", "exit 3", "echo '[1]'"]:
            self.assertIsNotNone(self.ask(body)[2], body)

    def test_missing_command_and_timeout(self):
        self.assertIsNotNone(run.ask_model("haiku", "x", ".", claude="/nonexistent/claude")[2])
        old, run.MODEL_TIMEOUT = run.MODEL_TIMEOUT, 0.2
        try:
            self.assertIn("Timeout", self.ask("sleep 5")[2])
        finally:
            run.MODEL_TIMEOUT = old


class AskLocal(unittest.TestCase):
    def serve(self, reply):
        import http.server, threading

        bodies = self.bodies = []

        class H(http.server.BaseHTTPRequestHandler):
            def do_POST(self):
                bodies.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
                self.send_response(200)
                self.end_headers()
                self.wfile.write(reply.encode())

            def log_message(self, *a):
                pass

        srv = http.server.HTTPServer(("127.0.0.1", 0), H)
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        self.addCleanup(srv.shutdown)
        return f"http://127.0.0.1:{srv.server_port}"

    def test_ok_strips_thinking(self):
        url = self.serve('{"choices":[{"message":{"content":"<think>hm</think>hi","reasoning_content":"x"}}],'
                         '"usage":{"prompt_tokens":10,"completion_tokens":4,"prompt_tokens_details":{"cached_tokens":6}}}')
        a, t, e = run.ask("local:m", "x", ".", url)
        self.assertEqual((a, t["input"], t["cache_read"], t["output"], e), ("hi", 4, 6, 4, None))

    def test_failures_are_rounds_not_crashes(self):
        for reply in ["not json", '{"choices":[]}', "[1]", '{"choices":[{"message":"hi"}]}']:
            self.assertIsNotNone(run.ask("local:m", "x", ".", self.serve(reply))[2], reply)
        self.assertIsNotNone(run.ask("local:m", "x", ".", "http://127.0.0.1:9")[2])

    def test_missing_or_null_usage_keeps_the_answer(self):
        for usage in ["", ',"usage":null']:
            reply = '{"choices":[{"message":{"content":"hi"}}]' + usage + "}"
            a, t, e = run.ask("local:m", "x", ".", self.serve(reply))
            self.assertEqual((a, sum(t.values()), e), ("hi", 0, None), reply)

    OK = '{"choices":[{"message":{"content":"hi"}}],"usage":{"prompt_tokens":1,"completion_tokens":4}}'

    def test_nothink_and_max_tokens_reach_the_server(self):
        run.ask("local:m:nothink", "x", ".", self.serve(self.OK), max_tokens=7)
        body = self.bodies[0]
        self.assertEqual((body["model"], body["chat_template_kwargs"], body["max_tokens"]),
                         ("m", {"enable_thinking": False}, 7))

    def test_plain_model_keeps_the_template_and_the_default_limit(self):
        run.ask("local:m", "x", ".", self.serve(self.OK))
        body = self.bodies[0]
        self.assertEqual((body["model"], body["max_tokens"]), ("m", run.LOCAL_MAX_TOKENS))
        self.assertNotIn("chat_template_kwargs", body)

    def test_round_records_code_time_tokens_and_limit(self):
        ref = (run.EVAL / "tasks" / "wordcount" / "ref.py").read_text()
        url = self.serve(json.dumps({"choices": [{"message": {"content": "```\n" + ref + "```"}}],
                                     "usage": {"prompt_tokens": 1, "completion_tokens": 4}}))
        args = argparse.Namespace(dry_run=False, rounds=1, endpoint=url, max_tokens=5, dif="")
        h = run.one_run("python", "local:m", "wordcount", args)["history"][0]
        self.assertEqual((h["ok"], h["output_tokens"], h["code"]), (True, 4, ref))
        self.assertIsInstance(h["seconds"], float)
        self.assertEqual(self.bodies[0]["max_tokens"], 5)

    def test_failed_round_records_the_time(self):
        args = argparse.Namespace(dry_run=False, rounds=1, endpoint="http://127.0.0.1:9", max_tokens=5, dif="")
        h = run.one_run("python", "local:m", "wordcount", args)["history"][0]
        self.assertIn("error", h)
        self.assertIsInstance(h["seconds"], float)


class Main(unittest.TestCase):
    def files(self, *extra):
        out = Path(tempfile.mkdtemp()) / "o"
        argv = ["run.py", "--dry-run", "--lang", "python", "--model", "local:m:nothink", "--task", "wordcount",
                "--rounds", "1", "--out", str(out), *extra]
        with contextlib.redirect_stdout(io.StringIO()):
            old, sys.argv = sys.argv, argv
            try:
                run.main()
            finally:
                sys.argv = old
        return out, sorted(p.name for p in out.iterdir())

    def test_repeat_writes_one_numbered_file_per_run(self):
        out, names = self.files("--repeat", "2")
        base = "python-local_m_nothink-wordcount"
        self.assertEqual(names, [f"{base}-1.json", f"{base}-2.json", "table.md"])
        self.assertEqual([json.loads((out / n).read_text())["repeat"] for n in names[:2]], [1, 2])

    def test_single_run_has_no_suffix(self):
        self.assertEqual(self.files()[1], ["python-local_m_nothink-wordcount.json", "table.md"])


class Analysis(unittest.TestCase):
    DIRS = [str(run.EVAL / "results" / d) for d in ("2026-11-28-local", "2026-11-28-claude")]

    def listing(self):
        return sorted(str(p) for d in self.DIRS for p in Path(d).rglob("*"))

    def script(self, name):
        before = self.listing()
        r = subprocess.run([sys.executable, str(run.EVAL / name), *self.DIRS], capture_output=True, text=True,
                           cwd=tempfile.mkdtemp())
        self.assertEqual((r.returncode, r.stderr), (0, ""))
        self.assertEqual(before, self.listing())  # nothing written
        return json.loads(r.stdout)

    def test_analyze_runs_on_the_committed_results(self):
        models = {(s["model"], s["lang"]) for s in self.script("analyze.py")}
        self.assertIn(("haiku", "dif"), models)
        self.assertIn(("local:devstral-small-2", "python"), models)

    def test_examples_runs_on_the_committed_results(self):
        j = self.script("examples.py")
        self.assertIn("haiku", j["wordcount_ok"])
        self.assertIn("local:devstral-small-2", j["wordcount_local_first"])

    def test_examples_survive_a_failed_round(self):
        failed = {"lang": "dif", "model": "local:x", "task": "wordcount", "pass1": False,
                  "history": [{"round": 1, "ok": False, "codes": [], "error": "model call failed: OSError", "seconds": 1.0}]}
        j = examples.collect([failed])
        self.assertEqual(j["wordcount_local_first"], {"local:x": {"code": None, "feedback": ""}})

    def test_examples_only_count_difficulty_runs(self):
        diag = json.dumps({"id": "R1.x", "message": "m", "line": 1})
        py = {"lang": "python", "model": "local:x", "task": "calc", "pass1": False,
              "history": [{"round": 1, "ok": False, "codes": [], "feedback": diag, "code": "x"}]}
        self.assertEqual(examples.collect([py])["examples"], {})


class Feedback(unittest.TestCase):
    def test_expected_output_hidden(self):
        task = next(p.parent.name for p in (run.EVAL / "tasks").glob("*/task.md"))
        t = sorted((run.EVAL / "tasks" / task / "tests").glob("*.in"))[0]
        want = t.with_suffix(".out").read_text().splitlines()
        wrong = Path(tempfile.mkdtemp()) / "w.py"
        wrong.write_text("print('WRONGANSWER')")
        _, _, fb = run.run_tests([run.sys.executable, "-I", str(wrong)], task)
        self.assertIn(t.stem, fb)
        self.assertIn("WRONGANSWER", fb)
        for line in want:
            if line.strip() and line != "WRONGANSWER":
                self.assertNotIn(line, fb)


if __name__ == "__main__":
    unittest.main()
