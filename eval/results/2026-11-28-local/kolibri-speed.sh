#!/bin/sh
# After devstral and the download: unload llama-swap, start Kolibri-1 on its own port, one speed test, stop.
S=${SCRATCH:?set SCRATCH to a working directory}; export S
while ps -eo comm,args | awk '$1=="python3" && /eval\/run.py/' | grep -q .; do sleep 30; done
echo "devstral done $(date +%T)"
while ps -eo comm,args | awk '/Kolibri-1-IQ4_XS/ && $1!="awk" && $1!="sh"' | grep -q .; do sleep 30; done
F=$(ls ~/.cache/huggingface/hub/models--bartowski--Kolibri-1-GGUF/snapshots/*/Kolibri-1-IQ4_XS.gguf 2>/dev/null | head -1)
[ -n "$F" ] || { echo "no complete Kolibri file"; exit 1; }
echo "download done $(date +%T) $(du -L -h "$F" | cut -f1)"
curl -s localhost:8090/unload > /dev/null; sleep 5
L=llama-server
$L --host 127.0.0.1 --port 8091 -fa on --jinja -m "$F" -c 65536 -ctk q8_0 -ctv q8_0 --temp 1.0 --top-p 0.99 --top-k 128 > $S/kolibri-server.log 2>&1 &
SP=$!
t0=$(date +%s)
until curl -s localhost:8091/health | grep -q ok; do sleep 5; kill -0 $SP 2>/dev/null || { echo "server died"; tail -20 $S/kolibri-server.log; exit 1; }; done
echo "loaded after $(( $(date +%s) - t0 )) s"
curl -s localhost:8091/props > $S/kolibri-props.json
cd "$(dirname "$0")/../../.."
nix shell nixpkgs#python3 -c python3 - <<'PY'
import json, os, sys, time, urllib.request
sys.path.insert(0, "eval"); import run
S = os.environ["S"]
out = []
for label, extra in (("default", {}), ("reasoning low", {"chat_template_kwargs": {"reasoning_effort": "low"}})):
    req = {"model": "kolibri", "max_tokens": 16384, "messages": [
        {"role": "system", "content": run.SYSTEM_PROMPT}, {"role": "user", "content": run.prompt_for("dif", "wordcount")}]}
    req.update(extra)
    t0 = time.monotonic()
    r = urllib.request.urlopen(urllib.request.Request("http://localhost:8091/v1/chat/completions",
        data=json.dumps(req).encode(), headers={"Content-Type": "application/json"}), timeout=3600)
    j = json.loads(r.read()); secs = time.monotonic() - t0
    m = j["choices"][0]["message"]; t = j.get("timings", {})
    code = run.extract(m.get("content") or "")
    res = {"label": label, "seconds": round(secs, 1), "usage": j.get("usage"),
           "prompt_tok_s": round(t.get("prompt_per_second", 0), 1), "gen_tok_s": round(t.get("predicted_per_second", 0), 1),
           "reasoning_chars": len(m.get("reasoning_content") or ""), "has_code": code is not None, "code": code,
           "finish": j["choices"][0].get("finish_reason")}
    out.append(res)
    print(label, {k: v for k, v in res.items() if k != "code"}, flush=True)
json.dump(out, open(S + "/kolibri-speed.json", "w"), indent=1)
PY
kill $SP; wait $SP 2>/dev/null
echo "speed test done $(date +%T)"
