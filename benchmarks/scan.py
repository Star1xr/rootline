"""Reproducible synthetic scan benchmark; no external dependencies."""
import argparse
import json
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("binary", type=Path)
parser.add_argument("--files", type=int, default=10000)
parser.add_argument("--rounds", type=int, default=5)
args = parser.parse_args()
if not 1 <= args.files <= 1000000 or not 1 <= args.rounds <= 100:
    parser.error("files must be 1..1000000 and rounds 1..100")
binary = args.binary.resolve()
with tempfile.TemporaryDirectory(prefix="rootline-bench-") as directory:
    root = Path(directory)
    for i in range(args.files):
        parent = root / f"module_{i // 100:05d}"
        parent.mkdir(exist_ok=True)
        (parent / f"file_{i:06d}.rs").write_text("fn example() {}\n", encoding="utf-8")
    for threads in (1, 2, 4, 8):
        samples = []
        for _ in range(args.rounds):
            start = time.perf_counter()
            result = subprocess.run(
                [str(binary), "scan", "--json", "--path", directory, "--threads", str(threads)],
                capture_output=True, check=True, text=True
            )
            if json.loads(result.stdout)["files"] != args.files:
                raise RuntimeError("unexpected scan result")
            samples.append((time.perf_counter() - start) * 1000)
        print(f"{args.files} files | {threads} threads | median {statistics.median(samples):.2f} ms | min {min(samples):.2f} ms")
