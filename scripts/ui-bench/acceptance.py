"""Audit the archived full-frontend workload without launching a desktop app."""
from argparse import ArgumentParser
import json
from math import ceil
from pathlib import Path
from statistics import median


def load(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def soak(samples):
    if not samples or samples[-1]["elapsed"] < 1800:
        raise ValueError("The workload must run for at least 30 minutes")
    for cycle, sample in enumerate(samples, 1):
        if (sample["cycle"] != cycle or sample["project"] != ("default" if cycle % 2 else "second")
                or sample["terminals"] != cycle or sample["disposed"] != cycle or sample["attached"]
                or sample["subscriptions"] != 1 or sample["registered"] != samples[0]["registered"]
                or sample["intervals"] != samples[0]["intervals"]
                or sample["timeouts"] > samples[0]["timeouts"] + 2):
            raise ValueError(f"Resource or navigation failure in cycle {cycle}")
    print(f'{len(samples)} cycles in {samples[-1]["elapsed"]:.1f} s')
    for key in ["subscriptions", "registered", "intervals", "timeouts", "attached"]:
        values = [sample[key] for sample in samples]
        print(f"{key} min {min(values)} max {max(values)}")


def stats(runs, phase):
    stages = [run["stages"][phase] for run in runs]
    cpu = median(s["last"]["cpu_ms"] - s["first"]["cpu_ms"] for s in stages)
    rss = median(s["last"]["rss"] for s in stages) / 1e6
    frames = sorted(t for s in stages for t in s["frames"])
    return cpu, rss, frames[ceil(.95 * len(frames)) - 1]


def comparisons(records):
    order = [(name, size) for i in range(5) for size in (50, 200, 500)
             for name in (("solid", "base") if i % 2 else ("base", "solid"))]
    if [(r["name"], r["size"]) for r in records] != order or not all(r["project"] for r in records):
        raise ValueError("Expected five alternating rounds including project navigation")
    issues = []
    for size in (50, 200, 500):
        pair = [[r for r in records if r["size"] == size and r["name"] == name]
                for name in ("base", "solid")]
        start, end = [median(r["startup"] for r in runs) for runs in pair]
        print(f"\n{size} tasks per project. Startup {start} → {end} ms ({end-start:+.1f} ms)")
        print("| Stage | CPU ms | CPU change | RSS MB | Frame p95 ms |")
        print("|---|---:|---:|---:|---:|")
        for stage, count in (("type", 30), ("mixed", 20), ("background", 10), ("drawer", 10)):
            for run in pair[0] + pair[1]:
                sample = run["stages"][stage]
                if (len(sample["frames"]) != count or sample["first"]["pid"] != sample["last"]["pid"]
                        or sample["last"]["cpu_ms"] <= sample["first"]["cpu_ms"]):
                    raise ValueError(f"Invalid WebContent sample at {size} {stage}")
            (cpu, rss, frame), (new, memory, p95) = [stats(runs, stage) for runs in pair]
            pct = (new / cpu - 1) * 100
            print(f"| {stage} | {cpu:.1f} → {new:.1f} | {pct:+.1f}% | {rss:.1f} → {memory:.1f} "
                  f"| {frame:.1f} → {p95:.1f} |")
            if size >= 200 and ((stage == "type" and pct > -30) or (stage == "mixed" and pct > -15)):
                issues.append(f"{size} {stage} CPU")
            if p95 - frame > max(frame / 10, 2):
                issues.append(f"{size} {stage} frame p95")
            if memory > 1.1 * rss:
                issues.append(f"{size} {stage} sample RSS")
            if stage in ("type", "background") and any(
                run["stages"][stage][key] for run in pair[1] for key in ("cards", "execs")
            ):
                issues.append(f"{size} {stage} unrelated work")
    print("\nReview startup and drawer changes separately. Sample RSS does not prove sustained memory use.")
    if issues:
        raise SystemExit("Outside numerical targets: " + ", ".join(issues))


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("comparison", type=Path)
    parser.add_argument("--soak", type=Path)
    args = parser.parse_args()
    if args.soak:
        soak(load(args.soak))
    comparisons(load(args.comparison))
