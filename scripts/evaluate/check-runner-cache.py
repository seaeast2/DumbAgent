"""Probe prefix-cache isolation on a private, bounded CPU runner."""
import argparse
import http.client
import importlib.util
import json
from pathlib import Path
import socket
import struct
import tempfile
import time

# Reuse the same pinned loopback server start, stop and file-hash checks.
spec = importlib.util.spec_from_file_location("measure", Path(__file__).with_name("measure-runner.py"))
measure = importlib.util.module_from_spec(spec)
spec.loader.exec_module(measure)

CAP = 128 * 1024 * 1024
CHAT = "/v1/chat/completions"
STREAM = "/dr/v1/chat/stream"
SHORT = "한국의 수도는?"
COUNT = "Write every number from 1 through 1000, separated by commas. Begin now."


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def abort_after_first_delta(port, body):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=90)
    try:
        conn.request("POST", STREAM, measure.encode(body), {"Content-Type": "application/json"})
        sock = conn.sock
        r = conn.getresponse()
        require(r.status == 200, "stream did not start")
        first = json.loads(r.readline(65536))
        require(first.get("delta") and first.get("seq") == 0, "first frame is not a text delta")
        # Act like an interrupted HTTP client. Only reset this process's socket.
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("HH", 1, 0))
        r.close()
    finally:
        conn.close()


def rejected(port, body):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=90)
    try:
        conn.request("POST", CHAT, measure.encode(body), {"Content-Type": "application/json"})
        r = conn.getresponse()
        require(400 <= r.status < 600, "expected error response")
        return r.status, json.loads(r.read(65536))["error"]["code"]
    finally:
        conn.close()


def probe(args, model, cfg, log):
    def record(test, **values):
        log.write(json.dumps({"test": test, **values}) + "\n")
        log.flush()
        print(test, values, flush=True)

    def body(prompt=SHORT, scope="A", limit=2):
        q = {"model": model["id"], "temperature": 0, "seed": 42, "max_tokens": limit,
             "messages": [{"role": "user", "content": prompt}]}
        if scope is not None:
            q["dr_session"] = scope
        return q

    def check(test, request, hit=False, enabled=True):
        result = measure.invoke(port, CHAT, request)
        m = result["dr_metrics"]
        tokens = result["usage"]["prompt_tokens"]
        prefix = m["prefix_bytes"]
        reused = m["reused_tokens"]
        record(test, tokens=tokens, prefix=prefix, reused=reused, load_ms=m["text_load_ms"],
               peak_ram=m["process_peak_ram_bytes"], finish=result["choices"][0]["finish_reason"])
        require(m["gpu_layers"] == 0 and 0 <= prefix <= CAP, "invalid cache size or GPU used")
        require((prefix > 0) == enabled, f"unexpected storage at {test}")
        require(0 <= reused < tokens and (reused > 0) == hit, f"unexpected cache reuse at {test}")
        return result

    def resident():
        entries = measure.invoke(port, "/v1/models")["data"]
        return next(m["resident"] for m in entries if m["id"] == model["id"])

    def start(bad_digest):
        # Distinct role aliases use the same small file, one resident at a time.
        alternate = {**model, "id": "cache-alternate"}
        if bad_digest:
            alternate["sha256"] = "0" * 64
        setup = {"text": model, "radio": alternate, "threads": args.threads,
                 "analysis_timeout_seconds": 120}
        cfg.write_bytes(measure.encode(setup))
        record("configuration", bad_digest=bad_digest, config_sha256=measure.sha(cfg))
        return measure.private_server(args.exe, cfg)

    record("environment", exe_sha256=measure.sha(args.exe), model_sha256=model["sha256"],
           threads=args.threads, backend="cpu", context=model["context"], cap=CAP)
    with start(False) as (port, _):
        models = measure.invoke(port, "/dr/v1/capabilities")["models"]
        require(any(m["id"] == model["id"] and m["prefix_cache"] for m in models), "no CPU cache")
        first = check("first", body())
        repeat = check("repeat", body(), hit=True)
        require(first["dr_ids"] == repeat["dr_ids"], "cache changed output tokens")
        changed = body("서울과 부산 사이의 거리는?")
        miss = check("changed", changed)
        plain = check("disabled", body("서울과 부산 사이의 거리는?", None), enabled=False)
        require(miss["dr_ids"] == plain["dr_ids"], "changed prompt returned stale tokens")
        check("reenabled", changed)
        check("different_scope", body(scope="B"))
        check("evicted_scope", body())
        shared = " a" * 128
        p = check("long_prefix", body(shared + " one"))
        q = check("same_prefix_new_suffix", body(shared + " two"), hit=True)
        reused = q["dr_metrics"]["reused_tokens"]
        require(reused == 128, "128-token prefix was not restored")
        # The model stores fixed recurrent state plus a linear per-token KV
        # snapshot. Estimate the first rejected span without a huge prefill.
        n = first["usage"]["prompt_tokens"] - 1
        a = first["dr_metrics"]["prefix_bytes"]
        b = p["dr_metrics"]["prefix_bytes"]
        step, remainder = divmod(b - a, reused - n)
        require(not remainder and step > 0, "unexpected snapshot geometry")
        overhead = a - n * step
        threshold = ((CAP - overhead) // (step * 128) + 1) * 128
        record("estimated_limit", fixed_bytes=overhead, per_token_bytes=step,
               first_oversized_block=threshold)
        bad = body(limit=model["context"])
        status, code = rejected(port, bad)
        record("over_context", status=status, code=code)
        require(status == 400 and code == "context_length_exceeded", "unexpected context failure")
        action = {**body(limit=1), "response_format": {"type": "agent_action_v1", "names": ["read_file"]}}
        for i in (1, 2):
            cut = check(f"truncated_action_{i}", action, enabled=False)
            require(cut["choices"][0]["finish_reason"] == "length", "short action completed")
        check("before_disconnect", body(COUNT))
        abort_after_first_delta(port, body(COUNT, limit=256))
        start_wait = time.monotonic()
        while resident() and time.monotonic() - start_wait < 12:
            time.sleep(0.15)
        unloaded = not resident()
        record("disconnected", unloaded=unloaded, wait_ms=round(1000 * (time.monotonic() - start_wait)))
        require(unloaded, "worker did not retire cancelled state")
        after = check("after_disconnect", body(COUNT))
        require(after["dr_metrics"]["text_load_ms"] > 0, "cancelled state survived reload")
        alternate = {**body(scope=None, limit=1), "model": "cache-alternate"}
        check("switch_role", alternate, enabled=False)
        require(not resident(), "previous model still resident")
        check("switch_back", body(COUNT))

    with start(True) as (port, _):
        check("new_process", body(COUNT))
        status, code = rejected(port, alternate)
        record("bad_model_digest", status=status, code=code)
        require(status == 503 and code == "hash_mismatch" and not resident(),
                "failed model load kept stale state")
        check("after_failed_load", body(COUNT))
    record("verified")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--threads", type=int, choices=(1, 2), default=2)
    args = parser.parse_args()
    args.exe = args.exe.resolve(strict=True)
    model = json.loads(args.config.read_text(encoding="utf-8-sig"))["text"]
    path = (args.config.parent / model["path"]).resolve(strict=True)
    require(measure.sha(path) == model["sha256"].lower(), "model hash mismatch")
    model.update(path=str(path), backend="cpu", context=8192)
    args.out.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(prefix="cache-probe-", dir=args.out.parent) as temp:
        with args.out.open("x", encoding="utf-8") as log:
            probe(args, model, Path(temp).resolve() / "probe.json", log)


if __name__ == "__main__":
    main()
