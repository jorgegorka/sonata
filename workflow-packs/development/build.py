#!/usr/bin/env python3
"""Build the portable Sonata config from reviewed source prompts (JSON is YAML)."""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent
ROLES = {
    "dev-writer": ("Dev Writer", "#2563eb", "Write specs and implement accepted development tasks."),
    "dev-reviewer": ("Dev Reviewer", "#7c3aed", "Independently review specs and exact code candidates; do not implement fixes during review."),
    "dev-qa": ("Dev QA", "#15803d", "Probe actual tool capability and verify final requirements with observed evidence."),
    "dev-coordinator": ("Dev Coordinator", "#b45309", "Coordinate development batches, review evidence and preserve the user's authorized scope."),
}


def build():
    skill = ROOT / "skills/dev-delivery"
    description = "Run Sonata development stages with specs, independent review and recorded evidence."
    files = [{"path": p.relative_to(skill).as_posix(), "text": p.read_text(),
              "executable": bool(p.stat().st_mode & 0o111)}
             for p in sorted(skill.rglob("*")) if p.is_file() and not p.is_symlink()
             and "__pycache__" not in p.parts and p.suffix != ".pyc"]
    for name in ("NOTICE", "FLOW-NEXT-LICENSE"):
        files.append({"path": name, "text": (ROOT / name).read_text()})
    stages = json.loads((ROOT / "stages.json").read_text())
    common = "Read the dev-delivery skill in .agents/skills/dev-delivery/SKILL.md (also available under .claude/skills). Use its receipt and worktree rules. "
    return {
        "format": "sonata-config", "version": 2, "exported_at": "2026-11-30T00:00:00Z",
        "app_version": "1.0.13",
        "bots": [{"handle": handle, "name": name, "color": color,
                  "checkout": True, "master": False, "skills": ["dev-delivery"],
                  "instructions": common + instructions}
                 for handle, (name, color, instructions) in ROLES.items()],
        "skills": [{"slug": "dev-delivery", "name": "Development delivery",
                    "description": description, "files": files}],
        "workflows": [{"name": stage["name"], "when_to_use": stage["when_to_use"],
                       "definition": {"version": 1, "start": stage["stage"], "steps": [
                           {"id": stage["stage"], "name": stage["name"], "bot": stage["bot"],
                            "automatic_child_review": False,
                            "instructions": common + "\n\n" + (ROOT / "stages" / (stage["stage"] + ".md")).read_text(),
                            "arrows": [{"to": "done"}]}]}}
                      for stage in stages],
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    args.output.write_text(json.dumps(build(), ensure_ascii=False, indent=2) + "\n")
