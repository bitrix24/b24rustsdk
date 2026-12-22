"""Replay pinned Go SDK builds against the same fixtures used by Rust unit tests."""
import argparse
import json
import os
import shutil
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
REFS = {
    "main": "cc2c420407d04f74fe52b681c6d5db9346d3dd32",
    "pr": "235c4a7eee983b3f07813e97262612475a997839",
}


def build(repo, label, location):
    # Never build an arbitrary working tree. Both reference snapshots use the standard library.
    def run(*args):
        subprocess.run(args, cwd=location, check=True, timeout=180)

    run("git", "-C", repo, "archive", "-o", location / "go.tar", REFS[label])
    run("tar", "-xf", "go.tar")
    (location / "cmd/compare").mkdir(parents=True)
    shutil.copy(HERE / label / "main.go", location / "cmd/compare/main.go")
    binary = location / "compare"
    run("go", "build", "-o", binary, "./cmd/compare")
    return binary


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        n = len(self.server.calls)
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.server.calls.append((self.path, json.loads(body)))
        if n >= len(self.server.cases):
            self.send_error(400)
            return
        case = self.server.cases[n]
        status, data = {"ok": (200, {"result": case["result"]}),
                        "error": (400, case["error"]),
                        "gateway": (502, None)}[self.server.mode]
        raw = json.dumps(data).encode() if data else b""
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)


def verify(server, binary, mode):
    server.mode, server.calls = mode, []
    output = subprocess.check_output([binary, str(server.server_port)], text=True, timeout=60)
    values = output.splitlines()
    if len(server.cases) != len(server.calls) or len(values) != len(server.cases):
        raise ValueError("Expected one HTTP request and one result per Go operation")
    for case, (path, params), value in zip(server.cases, server.calls, values):
        expected = {"ok": case["value"], "error": "FAIL_TEST", "gateway": "other_error"}[mode]
        # JSON object order is meaningful for the order parameter only.
        same = json.dumps(params, sort_keys=True) == json.dumps(case["params"], sort_keys=True)
        order = list(params.get("order", {}).items())
        if (not same or order != list(case["params"].get("order", {}).items())
                or path != case["path"] or value != expected):
            raise ValueError(f"{mode}: unexpected contract for {case['path']}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("go_repo", type=Path)
    args = parser.parse_args()
    target = ROOT / "target"
    target.mkdir(exist_ok=True)
    os.environ.update(GOCACHE=str(target / "parity-go-cache"), GOPROXY="off",
                      GOTOOLCHAIN="local", GOWORK="off", NO_PROXY="127.0.0.1")
    cases = json.loads((HERE / "contracts.json").read_text())
    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for label, sha in REFS.items():
                server.cases = [case for case in cases if label == "pr" or case["main"]]
                with TemporaryDirectory(dir=target) as tmp:
                    binary = build(args.go_repo.resolve(), label, Path(tmp))
                    for mode in ("ok", "error", "gateway"):
                        verify(server, binary, mode)
                        print(label, sha, mode, len(server.cases), "passed")
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()
