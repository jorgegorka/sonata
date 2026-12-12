"""Measure resident WebContent memory over repeated activity in one long-lived process per UI."""
import argparse
import json
from pathlib import Path
from statistics import median
import subprocess


def summarize(rows):
    if [r["name"] for r in rows] != ["base", "solid"]:
        raise ValueError("Both builds are required")
    values = []
    for row in rows:
        samples = row["samples"]
        if samples[0]["pid"] <= 0 or len({s["pid"] for s in samples}) != 1:
            raise ValueError("WebContent process changed")
        rss = [s["rss"] / 1e6 for s in samples]
        values.append(median(rss[len(rss)//2:]))
        print(row["name"], len(rss), "samples,", round(samples[-1]["elapsed"]/1000, 1),
              "s, second half median", round(values[-1], 1), "MB, peak", round(max(rss), 1), "MB")
    if values[1] > 1.1 * values[0]:
        raise SystemExit("Sustained memory regression")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--seconds", type=int, default=300)
    parser.add_argument("--summary", action="store_true")
    args = parser.parse_args()
    if not args.summary:
        with args.log.open("x") as output:
            for name in ("base", "solid"):
                process = subprocess.run(
                    ["Probe.app/Contents/MacOS/probe", name, "200", str(args.seconds)],
                    text=True, capture_output=True, timeout=args.seconds+60, check=True,
                )
                record = json.loads(next(s[7:] for s in process.stdout.splitlines() if s.startswith("RESULT ")))
                if record.get("name") != name or record["samples"][-1]["elapsed"] < args.seconds * 1000:
                    raise RuntimeError(record)
                print(json.dumps(record), file=output, flush=True)
    summarize([json.loads(s) for s in args.log.read_text().splitlines()])
