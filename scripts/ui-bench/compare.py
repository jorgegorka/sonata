"""Measure changed pixels between matching reference and candidate screenshots."""
from pathlib import Path
import subprocess
from collections import defaultdict

groups = defaultdict(list)
files = sorted(Path("results/base").glob("*.png"))
if len(files) != 144:
    raise SystemExit("Expected 144 baseline captures")
for path in files:
    candidate = path.parents[1] / "solid" / path.name
    result = subprocess.run(["magick", "compare", "-metric", "AE", str(path), str(candidate), "null:"],
                            text=True, capture_output=True)
    if result.returncode not in (0, 1):
        raise SystemExit(result.stderr)
    count = float(result.stderr.split()[0])
    groups[path.stem.split("-")[-1]].append(count)
    if count:
        print(path.name, count)
for view, values in groups.items():
    print(view, len(values), "identical", values.count(0), "max", max(values))
