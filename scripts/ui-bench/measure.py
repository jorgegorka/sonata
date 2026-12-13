"""Run full-app macOS WebKit workloads and report medians across launches."""
import argparse
import json
import math
from pathlib import Path
from statistics import median
import subprocess


def run(candidate, size):
    process = subprocess.run(
        ["Probe.app/Contents/MacOS/probe", candidate, str(size)],
        text=True, capture_output=True, timeout=30, check=True,
    )
    line = next((s for s in process.stdout.splitlines() if s.startswith("RESULT ")), None)
    if not line:
        raise RuntimeError(process.stderr)
    record = json.loads(line[7:])
    if record.get("name") != candidate or record.get("size") != size or not record.get("project"):
        raise RuntimeError(record)
    for stage in record["stages"].values():
        first, last = stage["first"], stage["last"]
        if first["pid"] <= 0 or first["pid"] != last["pid"] or last["cpu_ms"] <= first["cpu_ms"]:
            raise RuntimeError(stage)
    return record


def summarize(records):
    for size in sorted({r["size"] for r in records}):
        for name in sorted({r["name"] for r in records}):
            runs = [r for r in records if r["size"] == size and r["name"] == name]
            if not runs:
                continue
            print(name, size, len(runs), "passes, startup ms", median(r["startup"] for r in runs))
            for key in ["type", "mixed", "background", "drawer"]:
                stages = [r["stages"][key] for r in runs]
                cpu = median(s["last"]["cpu_ms"] - s["first"]["cpu_ms"] for s in stages)
                rss = median(s["last"]["rss"] for s in stages) / 1e6
                frames = sorted(t for s in stages for t in s["frames"])
                p95 = frames[math.ceil(.95 * len(frames)) - 1]
                print(key, f"CPU {cpu:.1f} ms, RSS {rss:.1f} MB, frame p95 {p95:.1f} ms",
                      "cards", median(s["cards"] for s in stages),
                      "executions", median(s["execs"] for s in stages))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("log", type=Path)
    parser.add_argument("--baseline", action="store_true")
    parser.add_argument("--summary", action="store_true")
    args = parser.parse_args()
    if not args.summary:
        names = ["base"] if args.baseline else ["base", "solid"]
        with args.log.open("x") as output:
            for index in range(1 if args.baseline else 5):
                for size in [50, 200, 500]:
                    for name in names[::1 if index % 2 == 0 else -1]:
                        print(json.dumps(run(name, size)), file=output, flush=True)
    summarize([json.loads(line) for line in args.log.read_text().splitlines()])
