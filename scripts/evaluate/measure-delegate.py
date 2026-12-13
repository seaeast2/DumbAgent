"""Compare 3 serial vs 3 concurrent read-only children in a real Windows CLI.

Only the model is scripted. No user project, installed runner or network service
is required. Report the measured client queue separately from overlapping
requests. The scripted server has no internal runner timing counters.
"""
import argparse
import ctypes as ct
import datetime as dt
import hashlib
import http.server
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import threading
import time


MODEL = "delegate-loopback"
JOBS = {f"Inspect record {i}": (f"record{i}.txt", f"sample-{i}") for i in range(3)}
DELAY_MS = 40


def check(value, message):
    if not value:
        raise RuntimeError(message)


def peak_working_set(proc):
    # PeakWorkingSetSize is the third field of PROCESS_MEMORY_COUNTERS.
    class Counters(ct.Structure):
        _fields_ = [("cb", ct.c_uint32), ("faults", ct.c_uint32),
                    ("peak", ct.c_size_t), ("rest", ct.c_size_t * 7)]

    counters = Counters()
    size = counters.cb = ct.sizeof(counters)
    handle = ct.c_void_p(int(proc._handle))
    if not ct.windll.psapi.GetProcessMemoryInfo(handle, ct.byref(counters), size):
        raise ct.WinError()
    return counters.peak


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send_json(self, obj, code=200):
        data = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/health":
            self.send_json({"status": "ok", "ready": True})
        elif self.path == "/v1/models":
            self.send_json({"data": [{"id": MODEL, "context": 32768, "role": "text",
                                      "backend": "test", "ready": True, "resident": True}]})
        else:
            self.send_json({}, 404)

    def do_POST(self):
        try:
            length = int(self.headers["Content-Length"])
            check(self.path == "/v1/chat/completions" and 0 < length < 1024**2, "bad request")
            payload = json.loads(self.rfile.read(length))
            check(payload["model"] == MODEL, "unexpected model")
            prompt = json.dumps(payload["messages"])
            task, = [t for t in JOBS if t in prompt]
            path, marker = JOBS[task]
            if marker in prompt:
                action = {"kind": "final", "text": f"{path}:1: {marker}"}
            else:
                action = {"kind": "tool", "name": "read_file", "args": {"path": path}}
            start = time.time_ns()
            time.sleep(DELAY_MS / 1000)
            self.server.trace.append((task, action["kind"], start, time.time_ns()))
            self.send_json({"model": MODEL, "usage": {"prompt_tokens": 100, "completion_tokens": 20},
                            "choices": [{"finish_reason": "stop", "message": {
                                "role": "assistant", "content": json.dumps(action)}}]})
        except Exception as error:
            self.server.error = repr(error)
            self.send_json({"error": {"message": "Unexpected request"}}, 400)


def measure_children(trace, reports):
    check(len(trace) == 6 and len(reports) == 3, "expected six calls and three children")
    check(all(a[3] <= b[2] for a, b in zip(trace, trace[1:])), "model requests overlapped")
    check(len({r["child_task_id"] for r in reports}) == 3, "reused child task")
    starts, waits, overlaps, queues = [], [], [], []
    for (task, (path, marker)), child in zip(JOBS.items(), reports):
        check(child["task"] == task and child["ok"] and child["accounted"]
              and child["tokens"] == 240 and child["calls"] == 1
              and child["role"] == "research" and child["mode"] == "read_only"
              and child["evidence"] == [f"{path}:1: {marker}\n"]
              and marker in child["answer"], "invalid child result")
        requests = [entry for entry in trace if entry[0] == task]
        check(child["model_responses"] == 2 and child["server_queue_ms"] is None and
              0 <= child["client_queue_ms"] <= child["model_elapsed_ms"], "invalid child timings")
        queues.append(child["client_queue_ms"])
        check([r[1] for r in requests] == ["tool", "final"], "unexpected child request order")
        ready = int(dt.datetime.fromisoformat(child["started"]).timestamp() * 1e9)
        starts.append(ready)
        for _, _, arrival, end in requests:
            # Includes prompt preparation, the local read and loopback transport.
            check(ready <= arrival < end, "clock changed during measurement")
            waits.append((arrival - ready) / 1e6)
            overlaps.append(sum(max(0, min(arrival, b) - max(ready, a))
                                for other, _, a, b in trace if task != other) / 1e6)
            ready = end
    return {"child_client_queue_ms": queues, "sum_client_queue_ms": sum(queues),
            "child_start_spread_ms": (max(starts) - min(starts)) / 1e6,
            "arrival_intervals_ms": waits, "other_service_overlap_ms": overlaps,
            "service_ms": sum(b - a for _, _, a, b in trace) / 1e6,
            "http_order": [task for task, *_ in trace]}


def trial(cli, server, mode):
    groups = [list(JOBS)] if mode == "parallel" else [[task] for task in JOBS]
    server.trace, server.error = [], None
    with tempfile.TemporaryDirectory(prefix="delegate-") as temp:
        root = Path(temp) / "project"
        root.mkdir()
        for path, marker in JOBS.values():
            (root / path).write_bytes((marker + "\n").encode())
        args = [cli, "--workspace", root, "--endpoint", f"http://127.0.0.1:{server.server_port}",
                "--model", MODEL, "--read-only", "--json", "chat"]
        env = dict(os.environ, DUMBAGENT_HOME=str(Path(temp) / "home"))
        with subprocess.Popen(args, cwd=temp, env=env, creationflags=subprocess.CREATE_NO_WINDOW,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8") as proc:
            timer = threading.Timer(30, proc.kill)
            timer.start()
            reports, elapsed = [], 0
            start = time.perf_counter_ns()
            try:
                for tasks in groups:
                    call = {"tasks": tasks}
                    print("/tool delegate", json.dumps(call), file=proc.stdin, flush=True)
                    started = None
                    for line in proc.stdout:
                        event = json.loads(line)
                        kind = event["type"]
                        check(kind not in ("approval_requested", "question_asked"), kind)
                        if kind == "tool_started":
                            check(event["call"] == {"name": "delegate", "args": call}, "unexpected tool")
                            started = event["timestamp_ms"]
                        elif kind == "tool_finished":
                            check(event["result"]["success"], server.error or event["result"]["output"])
                            elapsed += event["timestamp_ms"] - started
                            children = json.loads(event["result"]["output"])
                            check([r["task"] for r in children] == tasks and all(
                                r["parent_task_id"] == event["turn_id"] for r in children), "wrong parent")
                            reports.extend(children)
                        elif kind == "turn_ended":
                            check(event["status"] == "success", server.error or event["message"])
                            break
                    else:
                        raise RuntimeError(server.error or "CLI closed before turn_ended")
                wall = (time.perf_counter_ns() - start) / 1e6
                peak = peak_working_set(proc)
                print("/exit", file=proc.stdin, flush=True)
                check(proc.wait(timeout=5) == 0 and not server.error, server.error or "CLI failed")
            finally:
                timer.cancel()
                if proc.poll() is None:
                    proc.kill()
        check({p.name: p.read_text() for p in root.iterdir()} ==
              {path: marker + "\n" for path, marker in JOBS.values()}, "workspace changed")
        return {"mode": mode, "wall_ms": wall, "delegate_ms": elapsed,
                "peak_working_set_bytes": peak, **measure_children(server.trace, reports)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--pairs", type=int, choices=range(1, 21), default=6)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    check(os.name == "nt" and not args.out.exists(), "Windows and a new report path required")
    digest = hashlib.sha256(cli.read_bytes()).hexdigest()
    records = []
    modes = ["serial", "parallel"]
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for pair in range(args.pairs + 1):
                for mode in modes[::1 if pair % 2 else -1]:
                    records.append({"pair": pair, **trial(cli, server, mode)})
        finally:
            server.shutdown()
    summary = {}
    for mode in modes:
        measured = [r for r in records if r["pair"] and r["mode"] == mode]
        summary[mode] = {k: statistics.median(r[k] for r in measured)
                         for k in ("wall_ms", "delegate_ms", "peak_working_set_bytes",
                                   "child_start_spread_ms", "service_ms", "sum_client_queue_ms")}
        for key in ("arrival_intervals_ms", "other_service_overlap_ms"):
            summary[mode][key] = statistics.median(sum(r[key]) for r in measured)
    check(hashlib.sha256(cli.read_bytes()).hexdigest() == digest, "CLI changed during measurement")
    report = {"cli_sha256": digest, "model": MODEL,
              "delay_ms": DELAY_MS, "warmup_pair": 0, "medians": summary, "runs": records}
    with args.out.open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2)
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
