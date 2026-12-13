"""Measure a private DumbRunner server. Never touch a user's running server."""
import argparse
from contextlib import contextmanager
import hashlib
import http.client
import json
from pathlib import Path
import socket
import statistics
import subprocess
import tempfile
import time


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def encode(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode()


def invoke(port, route, body=None):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=1800)
    try:
        conn.request("GET" if body is None else "POST", route, None if body is None else encode(body),
                     {"Content-Type": "application/json"})
        response = conn.getresponse()
        data = response.read(8 * 1024 * 1024 + 1)
        if response.status != 200:
            raise RuntimeError(f"{route}: HTTP {response.status} {data[:160]!r}")
        if len(data) > 8 * 1024 * 1024:
            raise ValueError("oversized response")
        return json.loads(data)
    finally:
        conn.close()


@contextmanager
def private_server(exe, cfg):
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    started = time.monotonic()
    process = subprocess.Popen([str(exe), "serve", "--config", str(cfg), "--host", "127.0.0.1",
                                "--port", str(port)], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                               stderr=subprocess.DEVNULL, creationflags=flags)
    try:
        # Only use a port confirmed by the newly created process.
        if process.stdout.readline(4096).strip() != f"DumbRunner listening on 127.0.0.1:{port}".encode():
            raise RuntimeError("private server failed to start")
        if not invoke(port, "/health").get("ready"):
            raise RuntimeError("private server not ready")
        yield port, round((time.monotonic() - started) * 1000, 2)
    finally:
        process.terminate()
        process.wait(timeout=15)
        process.stdout.close()


def gpu_snapshot(executable):
    if executable is None:
        return None
    text = subprocess.check_output([str(executable), "--id=0",
        "--query-gpu=memory.total,memory.free,memory.used", "--format=csv,noheader,nounits"],
        timeout=12, text=True, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    total, free, used = (int(n) for n in text.strip().split(","))
    return dict(device=0, total_mib=total, free_mib=free, used_mib=used)


def benchmark(args, setup, cfg, log):
    body = {"model": setup["text"]["id"], "temperature": 0, "seed": 42, "max_tokens": args.tokens,
            "messages": [{"role": "user", "content": args.prompt}]}
    if args.cache:
        body["dr_session"] = "measure-a"
    shared = {"exe_sha256": sha(args.exe), "config_sha256": sha(cfg),
              "model_sha256": setup["text"]["sha256"],
              "prompt_sha256": hashlib.sha256(args.prompt.encode()).hexdigest(),
              "request_sha256": hashlib.sha256(encode(body)).hexdigest(),
              "threads": setup["threads"], "context": setup["text"]["context"],
              "cache": args.cache, "seed": 42, "max_tokens": args.tokens, "backend": setup["text"]["backend"]}
    print(json.dumps(shared, ensure_ascii=False), flush=True)
    rows = []
    baseline = None
    for run in range(args.cold):
        gpu_before = gpu_snapshot(args.nvidia_smi)
        with private_server(args.exe, cfg) as (port, startup):
            if args.cache:
                caps = invoke(port, "/dr/v1/capabilities")
                if caps["version"] != 1 or not any(model["id"] == body["model"] and model["prefix_cache"]
                                                    for model in caps["models"]):
                    raise RuntimeError("prefix cache unavailable")
            # Keep cold and warm samples distinct. Interleaving multiple cold
            # runs with reused requests can bias the cold-start median.
            count = 1 + (args.warm if run + 1 == args.cold else 0)
            for attempt in range(count):
                start = time.monotonic()
                data = invoke(port, "/v1/chat/completions", body)
                wall = round((time.monotonic() - start) * 1000, 2)
                # Outside timed requests. This is a device-wide snapshot, not
                # the server's per-process peak or its allocator counters.
                if not attempt:
                    gpu_loaded = gpu_snapshot(args.nvidia_smi)
                action = data["choices"]
                if baseline is None:
                    baseline = action
                row = {**shared, "run": run, "attempt": attempt, "startup_ms": startup if not attempt else None,
                       "gpu_before":gpu_before, "gpu_after_first_request":gpu_loaded,
                       "wall_ms": wall, "usage": data["usage"], "dr_metrics": data.get("dr_metrics"),
                       "identical": action == baseline, "output_sha256": hashlib.sha256(encode(action)).hexdigest()}
                log.write(json.dumps(row) + "\n")
                log.flush()
                print(run, attempt, wall, row["dr_metrics"], flush=True)
                rows.append(row)
    for cold in (True,False):
        samples = [r["wall_ms"] for r in rows if (r["attempt"] == 0) == cold]
        if samples:
            print("cold" if cold else "warm", len(samples), "median ms", statistics.median(samples))
    if not all(r["identical"] for r in rows):
        raise RuntimeError("different model outputs, inspect log")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--exe", type=Path, required=True)
    p.add_argument("--config", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--cold", type=int, default=3)
    p.add_argument("--warm", type=int, default=5)
    p.add_argument("--threads", type=int, default=2)
    p.add_argument("--tokens",type=int,default=3)
    p.add_argument("--context",type=int,default=8192)
    p.add_argument("--cache",action="store_true")
    p.add_argument("--backend", choices=["cpu","auto","cuda"], default="cpu")
    p.add_argument("--nvidia-smi", type=Path, help="absolute path to NVIDIA telemetry utility for GPU 0")
    p.add_argument("--prompt", default="한국의 수도는?")
    args = p.parse_args()
    if args.cold < 1 or args.warm < 0 or args.threads < 1 or not 1 <= args.tokens <= 32768:
        p.error("invalid sample size, thread count or output budget")
    args.exe = args.exe.resolve(strict=True)
    entry = json.loads(args.config.read_text(encoding="utf-8-sig"))["text"]
    path = (args.config.parent / entry["path"]).resolve(strict=True)
    if sha(path) != entry["sha256"].lower():
        raise ValueError("text model digest mismatch")
    if args.nvidia_smi and (not args.nvidia_smi.is_absolute() or not args.nvidia_smi.is_file()):
        p.error("supply an absolute path to nvidia-smi")
    if args.backend != "cpu" and args.cache:
        p.error("this cache protocol requires CPU")
    entry.update(path=str(path), backend=args.backend, context=args.context)
    setup = {"text":entry, "threads":args.threads, "analysis_timeout_seconds":1800}
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="runner-study-",dir=args.out.parent) as tmp:
        cfg = Path(tmp).resolve() / "local.json"
        cfg.write_bytes(encode(setup))
        with args.out.open("x",encoding="utf-8") as log:
            benchmark(args, setup, cfg, log)


if __name__ == "__main__":
    main()

