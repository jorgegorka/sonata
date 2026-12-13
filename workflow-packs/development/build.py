#!/usr/bin/env python3
"""Build the portable Sonata config from the pack's reviewed source files (JSON is YAML)."""
import argparse
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SKILL = "dev-delivery"
DESCRIPTION = ("Judgment for the Dev routes of Sonata. How to write a spec a product manager can approve, "
               "show a defect with a test that fails first, review specs and code, plan parts, test what users "
               "see, and write honest receipts.")
# Delivery setup chooses which bots do the routes' steps; these helpers are the pack's suggestion. The installer
# gives the writer another AI company than the reviewer and the tester.
BOTS = {
    "dev-writer": ("Dev Writer", "#2563eb", "Write specs, make code changes and plan the parts of large features."),
    "dev-reviewer": ("Dev Reviewer", "#7c3aed", "Independently review specs, implementation plans and code changes; leave fixes to the writer, "
                     "since your verdict is on the writer's work as they left it."),
    "dev-qa": ("Dev QA", "#15803d", "Check finished work against the approved requirements, with evidence you observed."),
}
# The skill's receipt format is the receipt contract of the docs without the sections bots don't act on: the one for
# the engine's implementer and the one for batches of the retired coordinator.
CONTRACT = ROOT.parents[1] / "docs" / "development" / "receipt-contract.md"
RECEIPTS = ROOT / "skills" / SKILL / "references" / "receipts.md"
LEFT_OUT = ("## Snapshot and storage", "## Earlier Deliver batches")


def receipts_reference():
    """The contract cut before each `## ` heading, without the left-out sections; every other byte as it is."""
    sections = re.split(r"(?m)^(?=## )", CONTRACT.read_text())
    headings = [section.partition("\n")[0] for section in sections]
    missing = [heading for heading in LEFT_OUT if heading not in headings]
    if missing:
        raise SystemExit(f"{CONTRACT} has no section {', '.join(missing)}")
    return "".join(section for section, heading in zip(sections, headings) if heading not in LEFT_OUT)


def skill_files():
    skill = ROOT / "skills" / SKILL
    files = [{"path": p.relative_to(skill).as_posix(), "text": p.read_text(),
              "executable": bool(p.stat().st_mode & 0o111)}
             for p in sorted(skill.rglob("*")) if p.is_file() and not p.is_symlink()
             and "__pycache__" not in p.parts and p.suffix != ".pyc"]
    for name in ("NOTICE", "FLOW-NEXT-LICENSE"):
        files.append({"path": name, "text": (ROOT / name).read_text()})
    return files


def step(source):
    """A step of routes.json as the config file holds it: no bot of its own, and its instructions' text."""
    built = {}
    for key, value in source.items():
        if key == "plan_review":
            review = value.copy()
            review["instructions"] = (ROOT / review.pop("instructions_file")).read_text().strip()
            built[key] = review
        elif key == "instructions_file":
            built["instructions"] = (ROOT / value).read_text().strip()
        else:
            built[key] = value
        if key == "name":
            built["bot"] = None
    return built


def build():
    routes = json.loads((ROOT / "routes.json").read_text())
    return {
        "format": "sonata-config", "version": 4, "exported_at": "2026-11-30T00:00:00Z",
        "app_version": "1.0.13",
        "bots": [{"handle": handle, "name": name, "color": color,
                  "checkout": True, "master": False, "skills": [SKILL], "instructions": instructions}
                 for handle, (name, color, instructions) in BOTS.items()],
        "skills": [{"slug": SKILL, "name": "Development delivery", "description": DESCRIPTION,
                    "files": skill_files()}],
        "workflows": [{"name": route["name"], "when_to_use": route["when_to_use"],
                       "definition": {"version": 2, "start": route["start"],
                                      "steps": [step(s) for s in route["steps"]]}}
                      for route in routes],
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    reference = receipts_reference()
    # Only a change is written, so a test that runs the build leaves the file as it is.
    if not RECEIPTS.is_file() or RECEIPTS.read_text() != reference:
        RECEIPTS.write_text(reference)
    args.output.write_text(json.dumps(build(), ensure_ascii=False, indent=2) + "\n")
