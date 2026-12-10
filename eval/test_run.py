import argparse, contextlib, io, json, os, stat, sys, tempfile, unittest
from pathlib import Path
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
        for reply in ["not json", '{"choices":[]}', "[1]", '{"choices":[{"message":{"content":"hi"}}],"usage":null}',
                      '{"choices":[{"message":"hi"}]}']:
            self.assertIsNotNone(run.ask("local:m", "x", ".", self.serve(reply))[2], reply)
        self.assertIsNotNone(run.ask("local:m", "x", ".", "http://127.0.0.1:9")[2])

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


if __name__ == "__main__":
    unittest.main()
