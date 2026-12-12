"""Verify that every reference behavior still has a passing Vitest case."""
import json
from collections import Counter
from pathlib import Path
import sys

reference = Path(__file__).resolve().parents[2] / "docs/solid/tests.json"
report = json.loads(Path(sys.argv[1]).read_text())
cases = {}
for suite in report["testResults"]:
    file = suite["name"].rsplit("/app/src/", 1)[1]
    if file == "solid/updates.test.ts":
        file = "updates.test.tsx"
    elif file.startswith("solid/") and file.split("/")[-1] in {
        "TaskCard.test.tsx", "MessageItem.test.tsx", "Chat.test.tsx", "WorkflowPause.test.tsx", "Composer.test.tsx", "SessionName.test.tsx", "Chat.proposal.test.tsx",
    }:
        file = file.replace("solid/", "components/")
    cases[file] = sorted(t["fullName"] for t in suite["assertionResults"] if t["status"] == "passed")

if "--record" in sys.argv:
    if len(cases) != 70 or sum(map(len, cases.values())) != 1037:
        raise SystemExit("Expected the complete de25fbf suite")
    with reference.open("x") as f:
        print(json.dumps(cases, sort_keys=True, indent=2, ensure_ascii=False), file=f)

missing = 0
for file, names in json.loads(reference.read_text()).items():
    for name in (Counter(names) - Counter(cases.get(file, []))).elements():
        print("Missing or failing", file, name)
        missing += 1
print(missing, "unmatched reference tests")
sys.exit(bool(missing) or not report["success"])
