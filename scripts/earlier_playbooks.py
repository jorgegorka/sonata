#!/usr/bin/env python3
"""List the SHA-256 of every Master playbook body Sonata ever bundled.

Run from the Sonata repository: python3 -I scripts/earlier_playbooks.py [repo]

For each commit (all refs) that changed crates/sonata-core/bundled/master/ or crates/sonata-core/src/bundled.rs,
it rebuilds the body exactly as that commit's `master_skill_body()` returned it (it reads the function's source to
pick the form, and stops on a form it does not know), trims trailing whitespace the way Rust's `str::trim_end`
does, and hashes it. It prints the distinct hashes oldest first with the first commit that built each, then the
hash of HEAD's body, which is the current one and not an earlier one.
"""
import hashlib
import re
import subprocess
import sys

REPO = sys.argv[1] if len(sys.argv) > 1 else "."
PLAYBOOK = "crates/sonata-core/bundled/master/playbook.md"
ORCHESTRATION = "crates/sonata-core/bundled/master/orchestration.md"
BUNDLED = "crates/sonata-core/src/bundled.rs"

# char::is_whitespace in Rust: the Unicode White_Space property.
RUST_WHITESPACE = (
    "\u0009\u000a\u000b\u000c\u000d \u0085  "
    "           "
    "    　"
)

PLAYBOOK_CONST = 'const MASTER_PLAYBOOK: &str = include_str!("../bundled/master/playbook.md");'
FORMS = {
    "MASTER_PLAYBOOK.to_string()": "playbook",
    'format!("{MASTER_PLAYBOOK}\\n\\n{}", include_str!("../bundled/master/orchestration.md"))': "playbook+orchestration",
}


def git(*args):
    return subprocess.run(["git", "-C", REPO, *args], check=True, capture_output=True).stdout


def show(commit, path):
    return git("show", f"{commit}:{path}").decode("utf-8")


def body_at(commit):
    source = show(commit, BUNDLED)
    if PLAYBOOK_CONST not in source:
        sys.exit(f"{commit}: MASTER_PLAYBOOK is not the include this script knows")
    found = re.search(r"pub fn master_skill_body\(\) -> String \{\s*(.*?)\s*\n\}", source, re.S)
    if not found:
        sys.exit(f"{commit}: no master_skill_body()")
    form = FORMS.get(found.group(1).strip())
    if form is None:
        sys.exit(f"{commit}: master_skill_body() has a form this script does not know:\n{found.group(1)}")
    if form == "playbook":
        return show(commit, PLAYBOOK)
    return f"{show(commit, PLAYBOOK)}\n\n{show(commit, ORCHESTRATION)}"


def digest(body):
    return hashlib.sha256(body.rstrip(RUST_WHITESPACE).encode("utf-8")).hexdigest()


commits = git(
    "rev-list", "--all", "--topo-order", "--reverse", "--",
    "crates/sonata-core/bundled/master", BUNDLED,
).decode().split()
head = git("rev-parse", "HEAD").decode().strip()
current = digest(body_at(head))

seen = {}
for commit in commits:
    hash_ = digest(body_at(commit))
    if hash_ not in seen:
        seen[hash_] = commit

earlier = [(h, c) for h, c in seen.items() if h != current]
print(f"current {current} (HEAD {head[:7]}, first built by {seen.get(current, head)[:7]})")
print(f"{len(earlier)} earlier bodies:")
for hash_, commit in earlier:
    subject = git("log", "-1", "--format=%h %s", commit).decode().strip()
    print(f'    "{hash_}", // {subject}')
