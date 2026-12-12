"""Diagnostic only. Split the synthetic startup interval at the first board click."""
from argparse import ArgumentParser
import json
from pathlib import Path
from statistics import median
import subprocess


def diagnose(log):
    driver = Path("dist/driver.js")
    original = driver.read_text()
    if original != Path("driver.js").read_text():
        raise ValueError("Rebuild both frontends first")
    source = original.replace("await wait(board);board().click()",
                              "await wait(board);const shell=performance.now()-start;board().click()")
    source = source.replace("const startup=performance.now()-start", """const startup=performance.now()-start
 await report({name,size,startup,shell,render:startup-shell,end:1})
 return""")
    if "startup-shell" not in source or "const shell=" not in source:
        raise ValueError("Startup instrumentation missing")
    try:
        driver.write_text(source)
        subprocess.run(["sh", "pack.sh"], check=True)
        with log.open("x") as output:
            for i in range(5):
                for size in (50, 200, 500):
                    for name in (("solid", "base") if i % 2 else ("base", "solid")):
                        run = subprocess.run(
                            ["Probe.app/Contents/MacOS/probe", name, str(size)],
                            text=True, capture_output=True, timeout=30, check=True,
                        )
                        row = json.loads(next(s[7:] for s in run.stdout.splitlines() if s.startswith("RESULT ")))
                        if row.get("name") != name or row["size"] != size or row["render"] <= 0:
                            raise RuntimeError(row)
                        print(json.dumps(row), file=output, flush=True)
    finally:
        driver.write_text(original)
        subprocess.run(["sh", "pack.sh"], check=True)


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--summary", action="store_true")
    args = parser.parse_args()
    if not args.summary:
        diagnose(args.log)
    rows = [json.loads(line) for line in args.log.read_text().splitlines()]
    for size in (50, 200, 500):
        for name in ("base", "solid"):
            samples = [r for r in rows if r["name"] == name and r["size"] == size]
            if len(samples) != 5:
                raise ValueError("Expected five samples per build and size")
            print(name, size, {field: median(row[field] for row in samples)
                              for field in ("shell", "render", "startup")})
